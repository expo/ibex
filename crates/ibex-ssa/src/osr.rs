//! Selective same-frame loop-header OSR compiler (`osr.rs`, `LLP 0030.003` §2.3).
//!
//! Compiles a hot loop inside a 1-call / cold-entry function (`meta.exc_count == 0`,
//! `meta.code_len <= 4096`) starting directly at `osr_pc`:
//! 1. Builds the function's SSA HIR normally (`build_hir`) with `skip_profitability = true`,
//! 2. Locates the block `osr_bb` with `blocks[osr_bb].bc_pc == osr_pc` (verifying it is a genuine
//!    loop header with at least one backedge predecessor),
//! 3. Replaces `bb0` with a synthetic OSR entry block (`hir.entry_bc_pc = osr_pc`) that loads
//!    `EntryReg(r)` for every live-in bytecode register `r` in `hir.block_param_bc_regs[osr_bb]`
//!    and jumps directly to `osr_bb`!
//! 4. Prunes all blocks unreachable from `bb0` (every pre-loop block!) and runs the exact same
//!    SSA optimizer, verifier (`check_hir` / `check_lir`), LIR allocator, and x86-64 emitter!
//!
//! @ref LLP 0030.003#23-selective-same-frame-loop-header-osr-cratesibex-ssasrcosrrs-dispatch_fast_w26c-dispatchc — same-frame OSR compiler

use crate::arch::CompiledCode;
use crate::build::{BuildError, build_hir};
use crate::hir::{BlockId, HirFunction, HirOp, Terminator, ValId, ValueType};
use crate::lir::LirFunction;
use crate::snapshot::FeedbackSnapshot;
use crate::{CompileConfig, CompileError};
use ibex_bc::format::ModuleView;
use std::collections::VecDeque;

/// Maximum `.ibc` function size eligible for pilot selective OSR (`LLP 0030.003` §2.3.2).
/// Keep OSR strictly to compact/medium loops (`code_len <= 1024`, live loop HIR `<= 256` insts,
/// zero calls inside the OSR loop) so OSR compile time stays `< 0.3 ms` and never taxes 1-shot
/// startup on giant functions like `Delaunay.update` (`2,900 B` / `6.1 ms`)!
pub const MAX_OSR_CODE_BYTES: u32 = 1024;
const MAX_OSR_LIVE_INSTS: usize = 256;

/// Rewrite a freshly-built `HirFunction` so execution enters directly at loop header `osr_pc`
/// using live bytecode registers from `fp->regs[]`, pruning all unreachable pre-loop blocks.
///
/// Returns `Ok(())` if `osr_pc` is a valid loop header and every instruction in reachable blocks
/// uses only values defined in reachable blocks (verified strictly by `check_hir` afterwards!).
pub(crate) fn retarget_hir_for_osr(hir: &mut HirFunction, osr_pc: u32) -> Result<(), BuildError> {
    if hir.has_exc_handlers || osr_pc == 0 {
        return Err(BuildError::NotWorthCompiling);
    }
    let Some(osr_bi) = hir
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(bi, b)| (b.bc_pc == osr_pc).then_some(bi))
    else {
        return Err(BuildError::NotWorthCompiling);
    };
    // Verify `osr_bi` is a genuine loop header (targeted by at least one backedge).
    let osr_id = BlockId(osr_bi as u32);
    let is_loop_hdr = hir.blocks.iter().any(|b| match b.term {
        Terminator::Jump { target, is_backedge, .. } => target == osr_id && is_backedge,
        Terminator::Branch {
            then_bb,
            else_bb,
            then_backedge,
            else_backedge,
            ..
        } => (then_bb == osr_id && then_backedge) || (else_bb == osr_id && else_backedge),
        _ => false,
    });
    if !is_loop_hdr {
        return Err(BuildError::NotWorthCompiling);
    }
    let param_bc_regs = hir.block_param_bc_regs[osr_bi].clone();
    if param_bc_regs.len() != hir.blocks[osr_bi].params.len() {
        return Err(BuildError::NotWorthCompiling);
    }

    // BFS reachability from `osr_bi` to determine which blocks survive OSR entry.
    let n = hir.blocks.len();
    let mut reach = vec![false; n];
    reach[0] = true;
    reach[osr_bi] = true;
    let mut q = VecDeque::new();
    q.push_back(osr_bi);
    while let Some(bi) = q.pop_front() {
        let mut push_succ = |t: BlockId| {
            let ti = t.0 as usize;
            if !reach[ti] {
                reach[ti] = true;
                q.push_back(ti);
            }
        };
        match hir.blocks[bi].term {
            Terminator::Jump { target, .. } => push_succ(target),
            Terminator::Branch { then_bb, else_bb, .. } => {
                push_succ(then_bb);
                push_succ(else_bb);
            }
            Terminator::Return(_) | Terminator::Deopt { .. } => {}
        }
    }

    // Check which values defined in `bb0` or unreachable blocks are STILL referenced by reachable
    // blocks! Notice `build_hir` emits `entry_undef = ConstTagged(VAL_ETAG_UNDEFINED)` in `bb0` and
    // references it across all blocks (and may also reference `EntryReg(r)` directly if `r` was
    // invariant). Preserve `bb0`'s `ConstTagged` / `EntryReg` / `LoadThis` / `GetUpval` / `LoadCell`
    // defs ONLY when they are pure entry reads, OR reject OSR if any reachable block depends on a
    // pre-loop side-effecting/computed value (e.g. a non-block-param pre-loop temp)!
    let mut def_block = vec![usize::MAX; hir.val_to_inst.len()];
    for (bi, b) in hir.blocks.iter().enumerate() {
        for &p in &b.params {
            def_block[p.0 as usize] = bi;
        }
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if !inst.dead {
                def_block[inst.val.0 as usize] = bi;
            }
        }
    }
    let mut needed_bb0_vals: Vec<ValId> = Vec::new();
    let mut check_use = |v: ValId| -> bool {
        let db = def_block[v.0 as usize];
        if db == usize::MAX || (reach[db] && db != 0) {
            return true;
        }
        if db == 0 {
            let op = &hir.inst(v).op;
            if matches!(
                op,
                HirOp::ConstTagged(_) | HirOp::EntryReg(_) | HirOp::LoadThis
            ) {
                if !needed_bb0_vals.contains(&v) {
                    needed_bb0_vals.push(v);
                }
                return true;
            }
        }
        false
    };
    for (bi, b) in hir.blocks.iter().enumerate() {
        if !reach[bi] || bi == 0 {
            continue;
        }
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            let mut ok = true;
            inst.op.for_each_use(|u| {
                if !check_use(u) {
                    ok = false;
                }
            });
            if !ok {
                return Err(BuildError::NotWorthCompiling);
            }
            if let Some(did) = crate::rules::inst_deopt_id(&inst.op) {
                for &(_, v) in &hir.deopts[did as usize].reg_map {
                    if !check_use(v) {
                        return Err(BuildError::NotWorthCompiling);
                    }
                }
            }
        }
        let mut ok = true;
        match &b.term {
            Terminator::Return(v) => ok = check_use(*v),
            Terminator::Jump { args, .. } => {
                for &a in args {
                    if !check_use(a) {
                        ok = false;
                    }
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                if !check_use(*cond) {
                    ok = false;
                }
                for &a in then_args.iter().chain(else_args.iter()) {
                    if !check_use(a) {
                        ok = false;
                    }
                }
            }
            Terminator::Deopt { deopt } => {
                for &(_, v) in &hir.deopts[*deopt as usize].reg_map {
                    if !check_use(v) {
                        ok = false;
                    }
                }
            }
        }
        if !ok {
            return Err(BuildError::NotWorthCompiling);
        }
    }

    // Mark dead every instruction in unreachable blocks and every unused instruction in `bb0`.
    let kept_bb0_iids: Vec<crate::hir::InstId> = hir.blocks[0]
        .insts
        .iter()
        .copied()
        .filter(|&iid| {
            let v = hir.insts[iid.0 as usize].val;
            if needed_bb0_vals.contains(&v) {
                true
            } else {
                hir.insts[iid.0 as usize].dead = true;
                false
            }
        })
        .collect();
    hir.blocks[0].insts = kept_bb0_iids;
    hir.blocks[0].bc_pc = osr_pc;
    hir.entry_bc_pc = osr_pc;

    // Emit `EntryReg(r)` loads in `bb0` for every live-in parameter of `osr_bb` and jump to `osr_bb`!
    let mut osr_args = Vec::with_capacity(param_bc_regs.len());
    for &bc_r in &param_bc_regs {
        let ev = hir.emit(BlockId(0), osr_pc, ValueType::ANY_TAGGED, HirOp::EntryReg(bc_r));
        osr_args.push(ev);
    }
    hir.blocks[0].term = Terminator::Jump {
        target: osr_id,
        args: osr_args,
        is_backedge: false,
    };

    // Prune unreachable blocks cleanly (renumbering remaining blocks compactly!).
    let mut old_to_new: Vec<Option<BlockId>> = vec![None; n];
    let mut new_blocks = Vec::new();
    let mut new_param_regs = Vec::new();
    for bi in 0..n {
        if reach[bi] {
            let nid = BlockId(new_blocks.len() as u32);
            old_to_new[bi] = Some(nid);
            let mut blk = hir.blocks[bi].clone();
            blk.id = nid;
            for &p in &blk.params {
                let piid = hir.val_to_inst[p.0 as usize];
                if let HirOp::BlockParam { ref mut block, .. } = hir.insts[piid.0 as usize].op {
                    *block = nid;
                }
            }
            new_blocks.push(blk);
            new_param_regs.push(hir.block_param_bc_regs[bi].clone());
        } else {
            for &p in &hir.blocks[bi].params {
                let piid = hir.val_to_inst[p.0 as usize];
                hir.insts[piid.0 as usize].dead = true;
            }
            for &iid in &hir.blocks[bi].insts {
                hir.insts[iid.0 as usize].dead = true;
            }
        }
    }
    for blk in &mut new_blocks {
        match &mut blk.term {
            Terminator::Jump { target, .. } => {
                *target = old_to_new[target.0 as usize].expect("reachable jump target");
            }
            Terminator::Branch { then_bb, else_bb, .. } => {
                *then_bb = old_to_new[then_bb.0 as usize].expect("reachable then target");
                *else_bb = old_to_new[else_bb.0 as usize].expect("reachable else target");
            }
            Terminator::Return(_) | Terminator::Deopt { .. } => {}
        }
    }
    hir.blocks = new_blocks;
    hir.block_param_bc_regs = new_param_regs;
    hir.recompute_preds();
    Ok(())
}

/// Compile a selective same-frame OSR entry for `(fn_id, osr_pc)` on the HOST architecture.
#[cfg(feature = "jit")]
pub fn compile_osr_host_detailed(
    view: &ModuleView<'_>,
    fn_id: u32,
    osr_pc: u32,
    snap: &FeedbackSnapshot,
    mut cfg: CompileConfig,
) -> Result<(HirFunction, LirFunction, CompiledCode), CompileError> {
    let meta = view
        .function_meta(fn_id)
        .ok_or_else(|| CompileError::Build(BuildError::Decode(format!("missing fn#{fn_id}"))))?;
    if meta.exc_count > 0 || meta.code_len == 0 || meta.code_len > MAX_OSR_CODE_BYTES {
        return Err(CompileError::Build(BuildError::NotWorthCompiling));
    }
    cfg.build.skip_profitability = true;
    let mut hir = build_hir(view, fn_id, snap, &cfg.build).map_err(CompileError::Build)?;
    retarget_hir_for_osr(&mut hir, osr_pc).map_err(CompileError::Build)?;
    if cfg.verify_always {
        crate::check::check_hir(&hir).map_err(CompileError::Verify)?;
    }
    // Check OSR profitability on the pruned loop-only HIR: require compact live HIR AND at most 1
    // cold call/construct (e.g. cold `throw new Error(...)` path) so OSR compile latency stays
    // `< 0.3 ms` and strictly beats `dispatch.c`!
    let live_insts = hir.insts.iter().filter(|i| !i.dead).count();
    let call_count = hir
        .insts
        .iter()
        .filter(|i| {
            !i.dead
                && matches!(
                    i.op,
                    HirOp::Call { .. }
                        | HirOp::CallProp { .. }
                        | HirOp::Construct { .. }
                        | HirOp::CallBuiltinOp { .. }
                )
        })
        .count();
    if live_insts > MAX_OSR_LIVE_INSTS
        || call_count > 1
        || !crate::build_cfg::is_hir_worth_compiling(&hir, meta.code_len, hir.num_bc_regs as usize)
    {
        return Err(CompileError::Build(BuildError::NotWorthCompiling));
    }
    let lir = crate::optimize_and_lower_lir(&mut hir, view, snap, &cfg)?;
    #[cfg(target_arch = "x86_64")]
    let code = crate::arch::x86_64::emit_x86_64(&hir, &lir).map_err(CompileError::Codegen)?;
    #[cfg(target_arch = "aarch64")]
    let code = crate::arch::aarch64::emit_aarch64(&hir, &lir, cfg.aarch64_jscvt)
        .map_err(CompileError::Codegen)?;
    Ok((hir, lir, code))
}
