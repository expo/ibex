//! Low-Level IR (LIR) & linear/forward register allocator with dedicated `jit_root_stack`
//! GC rooting (`LLP 0029` §3.1/§4).
//!
//! Key invariant (verified on every function by `check.rs`):
//! - Any `Repr::Tagged` value with `may_be_gc_ptr()` that is live across a GC-capable instruction
//!   (or across a basic block boundary when the function contains any GC-capable instruction) is
//!   allocated a dedicated `Loc::RootSlot(s)` inside VM-owned `jit_root_stack` (never in OS stack
//!   spills and never extending `fp->regs[bc_num_regs..]`).
//! - Pure unboxed `Repr::F64` values live in FP hardware registers (`FpReg(0..N)`) or OS FP stack
//!   slots (`FpStack(k)`).
//! - Pure unboxed `Repr::I32` / `Repr::Bool` values live in GP hardware registers (`GpReg(0..M)`)
//!   or OS integer stack slots (`IntStack(k)`).
//! - Parallel-copy edge resolution (`resolve_parcopy`) handles cyclic block-parameter swaps cleanly
//!   using a single reserved scratch register (`SCRATCH_GP` / `SCRATCH_FP`).

use crate::hir::{Effect, HirFunction, HirOp, Repr, Terminator, ValId};
use crate::rules::inst_deopt_id;

/// Physical storage location assigned to an SSA `ValId`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum Loc {
    None,
    /// Callee-saved / allocatable GP register index (`0..NUM_ALLOC_GP`).
    GpReg(u8),
    /// Allocatable FP/SIMD register index (`0..NUM_ALLOC_FP`).
    FpReg(u8),
    /// GC-traced slot index inside VM-owned `jit_root_stack[prev_sp + slot]`.
    RootSlot(u16),
    /// Native OS stack 8-byte unboxed integer/non-GC spill slot (`[rbp - off]` / `[sp + off]`).
    IntStack(u16),
    /// Native OS stack 8-byte unboxed `f64` spill slot.
    FpStack(u16),
    /// Rematerialized on demand from immutable GC-traced `fp->closure->upvals[idx]` (`HirOp::GetUpval(idx)`).
    /// Eliminates `RootSlot` allocation, prologue zeroing, and prologue eager loads for closures with
    /// many captured upvalues (e.g. PostCSS `nextToken` 42 `RootSlot`s -> ~3 `RootSlot`s!).
    RematUpval(u8),
}

/// Number of general-purpose allocatable registers (`5`) and FP registers (up to `14` on x86_64, `6` on aarch64).
pub const NUM_ALLOC_GP: u8 = 5;
pub const NUM_ALLOC_FP_X64: u8 = 14;
pub const NUM_ALLOC_FP_ARM64: u8 = 6;
pub const NUM_ALLOC_FP: u8 = NUM_ALLOC_FP_X64;

/// Complete register-allocated LIR metadata accompanying an `HirFunction`.
#[derive(Clone, Debug)]
pub struct LirFunction {
    pub val_loc: Vec<Loc>,
    pub num_root_slots: u16,
    pub num_int_stack: u16,
    pub num_fp_stack: u16,
    /// Bitmask of `FpReg(0..14)` actually allocated in this function.
    pub used_fp_mask: u16,
    /// Bitmask of caller-saved `GpReg(1..5)` (`r8, r9, r10, rcx`) live across ANY `MAY_GC` / call op (`LLP 0030.002` §2.2.1).
    pub call_live_gp_mask: u8,
    /// Bitmask of `FpReg(0..14)` live across ANY `MAY_GC` / call op (`LLP 0030.002` §2.2.1).
    pub call_live_fp_mask: u16,
    pub block_live_in: Vec<Vec<ValId>>,
    pub block_live_out: Vec<Vec<ValId>>,
    /// True if any instruction in the function may trigger GC.
    pub has_gc_safepoint: bool,
    /// Enable Go-style `-d=clobberdead`: poison `jit_root_stack` slots before calls/returns.
    pub clobber_dead: bool,
}

impl LirFunction {
    /// Returns true if any SSA value in this function is allocated to an FP hardware register.
    pub fn uses_fp_regs(&self) -> bool {
        self.used_fp_mask != 0
    }
}

/// Compute exact backward liveness (`live_in` / `live_out`) and allocate `Loc` for every live `ValId`.
pub fn allocate_registers(hir: &HirFunction, clobber_dead: bool) -> LirFunction {
    allocate_registers_for_target(hir, clobber_dead, NUM_ALLOC_FP_X64)
}

pub fn allocate_registers_for_target(
    hir: &HirFunction,
    clobber_dead: bool,
    max_fp_regs: u8,
) -> LirFunction {
    let nblocks = hir.blocks.len();
    let nvals = hir.val_to_inst.len();

    // 1. Fast flat-bitset backward dataflow liveness over SSA blocks (`LLP 0030.001` §2.1):
    //    Zero per-block/per-edge `HashSet` allocations; cuts liveness time 20-50× on large functions!
    let words = nvals.div_ceil(64).max(1);
    let mut live_in = vec![0u64; nblocks * words];
    let mut live_out = vec![0u64; nblocks * words];
    let mut bb_use = vec![0u64; nblocks * words];
    let mut bb_def = vec![0u64; nblocks * words];
    let mut bb_param_mask = vec![0u64; nblocks * words];
    let mut has_gc_safepoint = false;
    for inst in &hir.insts {
        if !inst.dead && inst.op.effect().has(Effect::MAY_GC) {
            has_gc_safepoint = true;
            break;
        }
    }

    #[inline(always)]
    fn bs_set(buf: &mut [u64], base: usize, v: ValId) {
        let idx = v.0 as usize;
        buf[base + (idx >> 6)] |= 1u64 << (idx & 63);
    }
    #[inline(always)]
    fn bs_get(buf: &[u64], base: usize, v: ValId) -> bool {
        let idx = v.0 as usize;
        (buf[base + (idx >> 6)] & (1u64 << (idx & 63))) != 0
    }
    #[inline(always)]
    fn bs_clear(buf: &mut [u64], base: usize, v: ValId) {
        let idx = v.0 as usize;
        buf[base + (idx >> 6)] &= !(1u64 << (idx & 63));
    }

    for (bi, b) in hir.blocks.iter().enumerate() {
        let base = bi * words;
        for &p in &b.params {
            bs_set(&mut bb_def, base, p);
            bs_set(&mut bb_param_mask, base, p);
        }
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            inst.op.for_each_use(|u| {
                if !bs_get(&bb_def, base, u) {
                    bs_set(&mut bb_use, base, u);
                }
            });
            if let Some(did) = inst_deopt_id(&inst.op) {
                for &(_, v) in &hir.deopts[did as usize].reg_map {
                    if !bs_get(&bb_def, base, v) {
                        bs_set(&mut bb_use, base, v);
                    }
                }
            }
            bs_set(&mut bb_def, base, inst.val);
        }
        let mut add_term_use = |v: ValId| {
            if !bs_get(&bb_def, base, v) {
                bs_set(&mut bb_use, base, v);
            }
        };
        match &b.term {
            Terminator::Return(v) => add_term_use(*v),
            Terminator::Jump { args, .. } => {
                for &a in args {
                    add_term_use(a);
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                add_term_use(*cond);
                for &a in then_args.iter().chain(else_args.iter()) {
                    add_term_use(a);
                }
            }
            Terminator::Deopt { deopt } => {
                for &(_, v) in &hir.deopts[*deopt as usize].reg_map {
                    add_term_use(v);
                }
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for bi in (0..nblocks).rev() {
            let base = bi * words;
            let (s0, s1) = match &hir.blocks[bi].term {
                Terminator::Jump { target, .. } => (Some(target.0 as usize), None),
                Terminator::Branch { then_bb, else_bb, .. } => {
                    (Some(then_bb.0 as usize), Some(else_bb.0 as usize))
                }
                Terminator::Return(_) | Terminator::Deopt { .. } => (None, None),
            };
            for w in 0..words {
                let mut out_w = 0u64;
                if let Some(s) = s0 {
                    out_w |= live_in[s * words + w] & !bb_param_mask[s * words + w];
                }
                if let Some(s) = s1 {
                    out_w |= live_in[s * words + w] & !bb_param_mask[s * words + w];
                }
                let in_w = bb_use[base + w] | (out_w & !bb_def[base + w]);
                if out_w != live_out[base + w] || in_w != live_in[base + w] {
                    live_out[base + w] = out_w;
                    live_in[base + w] = in_w;
                    changed = true;
                }
            }
        }
    }

    // 2. Identify every `ValId` that is live *across* any `Effect::MAY_GC` safepoint (for RootSlots)
    //    AND every `ValId` live across ANY C helper call (incl. `FuelCheck`, `F64Floor`, `F64Bin(Mod)`,
    //    `TaggedStrictEq`, `ToTruthy`, `TaggedTypeOf`, `TaggedToNum`, backedge `SlowBudget`, etc.!).
    let mut crosses_gc = vec![false; nvals];
    let mut crosses_helper = vec![false; nvals];
    let mut live_cur = vec![0u64; words];
    for (bi, b) in hir.blocks.iter().enumerate() {
        let base = bi * words;
        live_cur.copy_from_slice(&live_out[base..base + words]);
        let has_backedge = matches!(
            b.term,
            Terminator::Jump { is_backedge: true, .. }
                | Terminator::Branch { then_backedge: true, .. }
                | Terminator::Branch { else_backedge: true, .. }
        );
        if has_backedge {
            for (w, &bits) in live_cur.iter().enumerate() {
                let mut m = bits;
                while m != 0 {
                    let tz = m.trailing_zeros() as usize;
                    let vi = (w << 6) + tz;
                    if vi < nvals {
                        crosses_helper[vi] = true;
                    }
                    m &= m - 1;
                }
            }
        }
        match &b.term {
            Terminator::Return(v) => bs_set(&mut live_cur, 0, *v),
            Terminator::Jump { args, .. } => {
                for &a in args {
                    bs_set(&mut live_cur, 0, a);
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                bs_set(&mut live_cur, 0, *cond);
                for &a in then_args.iter().chain(else_args.iter()) {
                    bs_set(&mut live_cur, 0, a);
                }
            }
            Terminator::Deopt { deopt } => {
                for &(_, v) in &hir.deopts[*deopt as usize].reg_map {
                    bs_set(&mut live_cur, 0, v);
                }
            }
        }
        for &iid in b.insts.iter().rev() {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            bs_clear(&mut live_cur, 0, inst.val);
            let eff = inst.op.effect();
            let may_gc = eff.has(Effect::MAY_GC);
            let may_helper = may_gc
                || matches!(
                    inst.op,
                    HirOp::FuelCheck { .. }
                        | HirOp::F64Floor(_)
                        | HirOp::F64Bin { op: crate::hir::NumBinOp::Mod, .. }
                        | HirOp::TaggedStrictEq { .. }
                        | HirOp::TaggedStrictNeq { .. }
                        | HirOp::ToTruthy(_)
                        | HirOp::TaggedTypeOf(_)
                        | HirOp::TaggedToNum { .. }
                );
            if may_helper {
                // Any value LIVE-IN to this instruction's own inputs, its `deopt` state, OR live across
                // it may be reloaded AFTER a retryable fast-path helper (e.g. `GetByVal` calls
                // `CompactGetByVal`, then reloads `obj`/`key` for `SlowGetByVal`, or a failing slow
                // helper jumps to `Throw`/`CalleeBudgetPause` reading `deopt.reg_map`!). Mark ALL three
                // in `crosses_helper` so `call_live_gp_mask`/`call_live_fp_mask` NEVER clobber them!
                inst.op.for_each_use(|u| {
                    crosses_helper[u.0 as usize] = true;
                });
                if let Some(did) = inst_deopt_id(&inst.op) {
                    for &(_, v) in &hir.deopts[did as usize].reg_map {
                        crosses_helper[v.0 as usize] = true;
                    }
                }
                for (w, &bits) in live_cur.iter().enumerate() {
                    let mut m = bits;
                    while m != 0 {
                        let tz = m.trailing_zeros() as usize;
                        let vi = (w << 6) + tz;
                        if vi < nvals {
                            if may_gc {
                                crosses_gc[vi] = true;
                            }
                            crosses_helper[vi] = true;
                        }
                        m &= m - 1;
                    }
                }
            }
            inst.op.for_each_use(|u| bs_set(&mut live_cur, 0, u));
            if let Some(did) = inst_deopt_id(&inst.op) {
                for &(_, v) in &hir.deopts[did as usize].reg_map {
                    bs_set(&mut live_cur, 0, v);
                }
            }
        }
    }
    let crosses_call = vec![false; nvals];

    // 3. Compute linear instruction order & live intervals `[start, end]` for greedy register coloring.
    // Identify blocks inside natural loops (`target_bb <= bi`) so loop-used values get register priority
    // over cold preheader-only values (`v20`, `v22`, etc. used only in preheader or deopt)!
    let mut in_loop_bb = vec![false; nblocks];
    for (bi, b) in hir.blocks.iter().enumerate() {
        let mut mark_range = |t: usize| {
            if t <= bi {
                for flag in in_loop_bb.iter_mut().take(bi + 1).skip(t) {
                    *flag = true;
                }
            }
        };
        match b.term {
            Terminator::Jump { target, is_backedge: true, .. } => mark_range(target.0 as usize),
            Terminator::Branch { then_bb, then_backedge, else_bb, else_backedge, .. } => {
                if then_backedge {
                    mark_range(then_bb.0 as usize);
                }
                if else_backedge {
                    mark_range(else_bb.0 as usize);
                }
            }
            _ => {}
        }
    }
    let mut used_in_loop = vec![false; nvals];
    for (bi, b) in hir.blocks.iter().enumerate() {
        if !in_loop_bb[bi] {
            continue;
        }
        for &p in &b.params {
            used_in_loop[p.0 as usize] = true;
        }
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            used_in_loop[inst.val.0 as usize] = true;
            inst.op.for_each_use(|u| used_in_loop[u.0 as usize] = true);
        }
        match &b.term {
            Terminator::Jump { args, .. } => {
                for &a in args {
                    used_in_loop[a.0 as usize] = true;
                }
            }
            Terminator::Branch { cond, then_args, else_args, .. } => {
                used_in_loop[cond.0 as usize] = true;
                for &a in then_args.iter().chain(else_args.iter()) {
                    used_in_loop[a.0 as usize] = true;
                }
            }
            _ => {}
        }
    }
    let mut inst_pos = vec![0usize; nvals];
    let mut interval_end = vec![0usize; nvals];
    let mut cur_pos = 1usize;
    let mut bb_start = vec![0usize; nblocks];
    let mut bb_end = vec![0usize; nblocks];
    for (bi, b) in hir.blocks.iter().enumerate() {
        bb_start[bi] = cur_pos;
        for &p in &b.params {
            inst_pos[p.0 as usize] = cur_pos;
            interval_end[p.0 as usize] = cur_pos;
        }
        cur_pos += 1;
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            inst_pos[inst.val.0 as usize] = cur_pos;
            interval_end[inst.val.0 as usize] = cur_pos;
            inst.op.for_each_use(|u| {
                interval_end[u.0 as usize] = interval_end[u.0 as usize].max(cur_pos);
            });
            if let Some(did) = inst_deopt_id(&inst.op) {
                for &(_, v) in &hir.deopts[did as usize].reg_map {
                    interval_end[v.0 as usize] = interval_end[v.0 as usize].max(cur_pos);
                }
            }
            cur_pos += 1;
        }
        let term_pos = cur_pos;
        match &b.term {
            Terminator::Return(v) => {
                interval_end[v.0 as usize] = interval_end[v.0 as usize].max(term_pos);
            }
            Terminator::Jump { args, .. } => {
                for &a in args {
                    interval_end[a.0 as usize] = interval_end[a.0 as usize].max(term_pos);
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                interval_end[cond.0 as usize] = interval_end[cond.0 as usize].max(term_pos);
                for &a in then_args.iter().chain(else_args.iter()) {
                    interval_end[a.0 as usize] = interval_end[a.0 as usize].max(term_pos);
                }
            }
            Terminator::Deopt { deopt } => {
                for &(_, v) in &hir.deopts[*deopt as usize].reg_map {
                    interval_end[v.0 as usize] = interval_end[v.0 as usize].max(term_pos);
                }
            }
        }
        bb_end[bi] = term_pos;
        cur_pos += 1;
    }
    // Extend intervals for values live-in/live-out across loops (including backedges where `target_bb < src_bb`!).
    // CRITICAL: If a value `v` is defined in block `def_b` (e.g. `bb5`) and used in block `use_b < def_b`
    // (a backward-positioned loop body like `bb1` dominated by `bb5`!), linear-scan `start` MUST be
    // `min(inst_pos[v], bb_start[use_b])` and `end` MUST be `max(interval_end[v], bb_end[def_b])`!
    let mut interval_start = inst_pos.clone();
    for bi in 0..nblocks {
        let base = bi * words;
        for w in 0..words {
            let mut m = live_in[base + w] | live_out[base + w];
            while m != 0 {
                let tz = m.trailing_zeros() as usize;
                let vi = (w << 6) + tz;
                if vi < nvals {
                    interval_start[vi] = interval_start[vi].min(bb_start[bi]);
                    interval_end[vi] = interval_end[vi].max(bb_end[bi]);
                }
                m &= m - 1;
            }
        }
    }

    // 4. Linear-scan allocation:
    //    - GC-traced values crossing any GC safepoint -> dedicated `Loc::RootSlot` (100% sound!).
    //    - Unboxed `F64` values -> `Loc::FpReg(0..NUM_ALLOC_FP)` when not crossing calls (or callee-saved),
    //      else `Loc::FpStack`. Note: on x86_64 SysV ABI all XMM regs are caller-saved, so values
    //      crossing calls spill to `FpStack`, while hot inner loop accumulators (zero calls inside loop!)
    //      stay 100% pinned in `xmm0..xmm5`!
    //    - Unboxed `I32`/`Bool` and non-GC-crossing `Tagged` -> `Loc::GpReg(0..NUM_ALLOC_GP)` (mapped to
    //      callee-saved / preserved GP registers on both x86_64 and aarch64 so even across FuelCheck they stay in regs!),
    //      else `Loc::IntStack` (or `Loc::RootSlot` if `may_be_gc_ptr()`).
    let mut val_loc = vec![Loc::None; nvals];
    let mut num_root_slots: u16 = 0;
    let mut num_int_stack: u16 = 0;
    let mut num_fp_stack: u16 = 0;

    // Sort active SSA values: prioritize hot loop values (non-constant, non-dead-param) first!
    // Giving `ConstI32` / unused loop params lower priority prevents them from stealing the 5 GP regs
    // from loop induction counters (`i`), `data_ptr`, and `len`!
    // Also count TOTAL uses (`total_use_count`) across all blocks (including straight-line hot helpers
    // like `inCircle` and `_addTriangle`) so short-lived hot values get `FpReg(0..14)` before
    // long-lived single-use constants or dead-except-deopt values!
    let mut loop_use_count = vec![0usize; nvals];
    let mut total_use_count = vec![0usize; nvals];
    for (bi, b) in hir.blocks.iter().enumerate() {
        let in_l = in_loop_bb[bi];
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            total_use_count[inst.val.0 as usize] += 1;
            inst.op.for_each_use(|u| total_use_count[u.0 as usize] += 2);
            if in_l {
                loop_use_count[inst.val.0 as usize] += 1;
                inst.op.for_each_use(|u| loop_use_count[u.0 as usize] += 2);
            }
        }
    }
    let mut order: Vec<usize> = (0..nvals)
        .filter(|&vi| {
            let inst = hir.inst(ValId(vi as u32));
            !inst.dead
                && inst.ty.repr != Repr::Void
                && !matches!(inst.op, HirOp::VirtualObj { .. })
                && inst_pos[vi] > 0
        })
        .collect();
    order.sort_by_key(|&vi| {
        let op = &hir.inst(ValId(vi as u32)).op;
        let is_const = matches!(op, HirOp::ConstI32(_) | HirOp::ConstTagged(_));
        let is_unused_param =
            loop_use_count[vi] == 0 && matches!(op, HirOp::BlockParam { .. });
        let span = interval_end[vi].saturating_sub(interval_start[vi]);
        // Deprioritize long-lived low-use values (`span > 60 && uses <= 3`, e.g. `ConstF64(0.0)`
        // spanning 200 insts for 1 comparison) so tight inner-block compute trees (`inCircle`!)
        // stay 100% in `xmm0..xmm13`!
        let long_cold = span > 60 && total_use_count[vi] <= 3;
        (
            !used_in_loop[vi],
            is_unused_param,
            is_const,
            long_cold,
            core::cmp::Reverse(loop_use_count[vi]),
            core::cmp::Reverse(total_use_count[vi]),
            span,
            interval_start[vi],
            vi,
        )
    });

    // Track occupied intervals per physical register `(start, end)` so out-of-order priority
    // allocation checks exact interval overlap instead of assuming monotonic `start`!
    let fp_cap = (max_fp_regs as usize).min(NUM_ALLOC_FP as usize);
    let mut gp_intervals: [Vec<(usize, usize)>; NUM_ALLOC_GP as usize] =
        core::array::from_fn(|_| Vec::new());
    let mut fp_intervals: Vec<Vec<(usize, usize)>> = (0..fp_cap).map(|_| Vec::new()).collect();
    let mut root_intervals: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut istack_intervals: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut fstack_intervals: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut used_fp_mask: u16 = 0;

    let overlaps = |ivs: &[(usize, usize)], s: usize, e: usize| -> bool {
        // Strict interior overlap (`a < e && s < b`) allows a dead operand whose last use is at
        // position `p` (`b == p`) to share the same physical register as the result defined at
        // position `p` (`s == p`), unless both are zero-length intervals (`a == b == s == e`).
        // Wait: in `F64Bin { dst, a, b }`, codegen already checks `dst != b` and loads `a` first,
        // and in all other ops we read operands into scratch/src BEFORE `store_fp`/`store_gp`!
        // Only check `a == b && s == e` for simultaneous block-param definitions at `bb_start`!
        ivs.iter().any(|&(a, b)| (a < e && s < b) || (a == s && (a == b || s == e)))
    };

    for vi in order {
        let inst = hir.inst(ValId(vi as u32));
        let start = interval_start[vi];
        let end = interval_end[vi];
        // `GetUpval(idx)` reads an immutable slot of `fp->closure` (already GC-traced via `CallFrame::closure`!).
        // On x86-64 (`max_fp_regs == NUM_ALLOC_FP_X64`), rematerialize whenever it crosses a GC safepoint
        // instead of allocating a dedicated `RootSlot` + prologue zero-store + prologue eager load!
        if max_fp_regs == NUM_ALLOC_FP_X64
            && let HirOp::GetUpval(uv_idx) = inst.op
            && crosses_gc[vi]
        {
            val_loc[vi] = Loc::RematUpval(uv_idx);
            continue;
        }
        match inst.ty.repr {
            Repr::F64 => {
                let mut assigned = None;
                if !crosses_call[vi] {
                    for (r, ivs) in fp_intervals.iter_mut().enumerate() {
                        if !overlaps(ivs, start, end) {
                            ivs.push((start, end));
                            used_fp_mask |= 1u16 << r;
                            assigned = Some(Loc::FpReg(r as u8));
                            break;
                        }
                    }
                }
                val_loc[vi] = assigned.unwrap_or_else(|| {
                    for (s, ivs) in fstack_intervals.iter_mut().enumerate() {
                        if !overlaps(ivs, start, end) {
                            ivs.push((start, end));
                            return Loc::FpStack(s as u16);
                        }
                    }
                    let s = num_fp_stack;
                    num_fp_stack += 1;
                    fstack_intervals.push(vec![(start, end)]);
                    Loc::FpStack(s)
                });
            }
            Repr::Tagged if inst.ty.may_be_gc_ptr() && crosses_gc[vi] => {
                let mut assigned = None;
                for (s, ivs) in root_intervals.iter_mut().enumerate() {
                    if !overlaps(ivs, start, end) {
                        ivs.push((start, end));
                        assigned = Some(Loc::RootSlot(s as u16));
                        break;
                    }
                }
                val_loc[vi] = assigned.unwrap_or_else(|| {
                    let s = num_root_slots;
                    num_root_slots += 1;
                    root_intervals.push(vec![(start, end)]);
                    Loc::RootSlot(s)
                });
            }
            Repr::Tagged | Repr::I32 | Repr::Bool | Repr::RawPtr => {
                let mut assigned = None;
                if !(inst.ty.may_be_gc_ptr() && crosses_gc[vi]) {
                    for (r, ivs) in gp_intervals.iter_mut().enumerate() {
                        if !overlaps(ivs, start, end) {
                            ivs.push((start, end));
                            assigned = Some(Loc::GpReg(r as u8));
                            break;
                        }
                    }
                }
                val_loc[vi] = assigned.unwrap_or_else(|| {
                    // Only values that ACTUALLY cross a `MAY_GC` safepoint need a GC-traced `RootSlot`
                    // (which is already handled by the `crosses_gc[vi]` arm above)! Non-GC-crossing
                    // `Tagged` values that overflow the 5 GP regs can safely spill to `IntStack`
                    // (zero prologue root-stack initialization overhead & zero GC root scanning!).
                    for (s, ivs) in istack_intervals.iter_mut().enumerate() {
                        if !overlaps(ivs, start, end) {
                            ivs.push((start, end));
                            return Loc::IntStack(s as u16);
                        }
                    }
                    let s = num_int_stack;
                    num_int_stack += 1;
                    istack_intervals.push(vec![(start, end)]);
                    Loc::IntStack(s)
                });
            }
            Repr::Void => {}
        }
    }

    let mut call_live_gp_mask: u8 = 0;
    let mut call_live_fp_mask: u16 = 0;
    for (vi, &loc) in val_loc.iter().enumerate() {
        if crosses_helper[vi] {
            match loc {
                Loc::GpReg(r) if r >= 1 => call_live_gp_mask |= 1u8 << r,
                Loc::FpReg(r) => call_live_fp_mask |= 1u16 << r,
                _ => {}
            }
        }
    }

    let bs_to_vec = |slice: &[u64]| -> Vec<ValId> {
        let mut v = Vec::new();
        for (w, &bits) in slice.iter().enumerate() {
            let mut m = bits;
            while m != 0 {
                let tz = m.trailing_zeros() as usize;
                let vi = (w << 6) + tz;
                if vi < nvals {
                    v.push(ValId(vi as u32));
                }
                m &= m - 1;
            }
        }
        v
    };
    let block_live_in: Vec<Vec<ValId>> = (0..nblocks)
        .map(|bi| bs_to_vec(&live_in[bi * words..(bi + 1) * words]))
        .collect();
    let block_live_out: Vec<Vec<ValId>> = (0..nblocks)
        .map(|bi| bs_to_vec(&live_out[bi * words..(bi + 1) * words]))
        .collect();

    LirFunction {
        val_loc,
        num_root_slots,
        num_int_stack,
        num_fp_stack,
        used_fp_mask,
        call_live_gp_mask,
        call_live_fp_mask,
        block_live_in,
        block_live_out,
        has_gc_safepoint,
        clobber_dead,
    }
}

#[inline]
#[allow(dead_code)]
fn gp_or_fp_available(free_at: usize, start: usize) -> bool {
    free_at < start
}

/// Ordered move emitted by parallel-copy resolution (`dst <- src`, or `Scratch` break for cycles).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ParMove {
    Copy { dst: Loc, src: Loc },
    SaveToScratch { src: Loc, is_fp: bool },
    RestoreFromScratch { dst: Loc, is_fp: bool },
}

/// Sequentialize a set of simultaneous `(dst, src)` edge moves (block-parameter phi assignments)
/// without clobbering live sources, breaking cycles cleanly via the single reserved scratch reg.
pub fn resolve_parcopy(pairs: &[(Loc, Loc)]) -> Vec<ParMove> {
    let mut pending: Vec<(Loc, Loc)> = pairs
        .iter()
        .copied()
        .filter(|&(d, s)| d != s && d != Loc::None && s != Loc::None)
        .collect();
    let mut out = Vec::with_capacity(pending.len() + 2);

    while !pending.is_empty() {
        // Find a move whose `dst` is not read by any remaining move's `src`.
        if let Some(pos) = pending
            .iter()
            .position(|&(d, _)| !pending.iter().any(|&(_, s)| s == d))
        {
            let (dst, src) = pending.swap_remove(pos);
            out.push(ParMove::Copy { dst, src });
        } else {
            // Pure cycle: save `pending[0].dst` to scratch, break cycle.
            let (cycle_dst, _) = pending[0];
            let is_fp = matches!(cycle_dst, Loc::FpReg(_) | Loc::FpStack(_));
            out.push(ParMove::SaveToScratch {
                src: cycle_dst,
                is_fp,
            });
            // Now any move reading `cycle_dst` is satisfied after we finish the rest of the cycle.
            let mut cur_dst = cycle_dst;
            loop {
                let idx = pending
                    .iter()
                    .position(|&(d, _)| d == cur_dst)
                    .expect("cycle must close");
                let (d, s) = pending.swap_remove(idx);
                if s == cycle_dst {
                    out.push(ParMove::RestoreFromScratch { dst: d, is_fp });
                    break;
                } else {
                    out.push(ParMove::Copy { dst: d, src: s });
                    cur_dst = s;
                }
            }
        }
    }
    out
}
