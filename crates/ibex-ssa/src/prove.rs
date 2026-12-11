//! Go `cmd/compile`-style dominator-tree `factsTable` + redundant guard/bounds elimination (`prove.rs`)
//! plus GVN and effect-guided LICM (`opt.rs` combined in `prove.rs` for concise cohesion under 1,500 lines).
//!
//! Eliminates:
//! - Dominated duplicate `GuardProtoEpoch`, `GuardInlineAsciiStr`, `GuardObjShape`, `GuardNum`,
//!   `GuardPackedDoubleArr`, `GuardTypedArray`, `GuardClosureFn`
//! - Dominated `GuardBounds(idx, len)` when `0 <= idx < len` is already proved by an enclosing
//!   `F64Cmp(Lt, I32ToF64(idx), I32ToF64(len))` branch or dominating `GuardBounds`
//! - Dominated `InlineStrLen` / `LoadObjSlot` when no intervening write aliases `READ_OBJ`
//! - Loop-invariant guard & pure-expression hoisting into single-preheader loop entry blocks!
//!
//! Abstract domain transfer functions are formally proved in `formal/IbexFormal/JitOpt.lean`.

use crate::hir::{CmpOp, Effect, HirFunction, HirOp, InstId, Terminator, ValId};
use crate::rules::{apply_replacements, eliminate_dead_insts};
use std::collections::{HashMap, HashSet};

/// Compute immediate dominators (Cooper-Harvey-Kennedy iterative algorithm) and dominator tree.
pub fn compute_dom_tree(hir: &HirFunction) -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
    let n = hir.blocks.len();
    let mut idom: Vec<Option<usize>> = vec![None; n];
    if n == 0 {
        return (idom, Vec::new());
    }
    idom[0] = Some(0);

    // Reverse postorder via DFS from block 0.
    let mut visited = vec![false; n];
    let mut postorder = Vec::with_capacity(n);
    fn dfs(hir: &HirFunction, b: usize, visited: &mut [bool], out: &mut Vec<usize>) {
        if visited[b] {
            return;
        }
        visited[b] = true;
        match &hir.blocks[b].term {
            Terminator::Jump { target, .. } => dfs(hir, target.0 as usize, visited, out),
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                dfs(hir, then_bb.0 as usize, visited, out);
                dfs(hir, else_bb.0 as usize, visited, out);
            }
            Terminator::Return(_) | Terminator::Deopt { .. } => {}
        }
        out.push(b);
    }
    dfs(hir, 0, &mut visited, &mut postorder);
    postorder.reverse();
    let mut rpo_num = vec![usize::MAX; n];
    for (idx, &b) in postorder.iter().enumerate() {
        rpo_num[b] = idx;
    }

    let intersect = |mut a: usize, mut b: usize, idom: &[Option<usize>]| -> usize {
        while a != b {
            while rpo_num[a] > rpo_num[b] {
                a = idom[a].unwrap_or(0);
            }
            while rpo_num[b] > rpo_num[a] {
                b = idom[b].unwrap_or(0);
            }
        }
        a
    };

    let mut changed = true;
    while changed {
        changed = false;
        for &b in postorder.iter().skip(1) {
            let mut new_idom: Option<usize> = None;
            for &p in &hir.blocks[b].preds {
                let pi = p.0 as usize;
                if idom[pi].is_some() {
                    new_idom = Some(match new_idom {
                        None => pi,
                        Some(cur) => intersect(pi, cur, &idom),
                    });
                }
            }
            if new_idom != idom[b] {
                idom[b] = new_idom;
                changed = true;
            }
        }
    }

    let mut children = vec![Vec::new(); n];
    for (b, &dom) in idom.iter().enumerate().take(n).skip(1) {
        if let Some(p) = dom
            && p != b
        {
            children[p].push(b);
        }
    }
    (idom, children)
}

#[derive(Clone, Default)]
struct FactsScope {
    proto_epochs: HashSet<u32>,
    ascii_strs: HashMap<ValId, ValId>,
    guarded_nums: HashMap<ValId, ValId>,
    obj_shapes: HashMap<(ValId, u32, u16), ValId>,
    packed_arrs: HashSet<ValId>,
    str_lens: HashMap<ValId, ValId>,
    /// Proved `(idx, len)` pairs satisfying `0 <= idx < len` (unsigned `idx < len`).
    proved_bounds: HashSet<(ValId, ValId)>,
    /// Proved non-negative `i32` values (`v >= 0`).
    non_neg_i32: HashSet<ValId>,
    /// Cached `ArrOrTaLen(ta) -> ValId`, invalidated by `WRITE_ARR` / `MAY_GC`.
    ta_lens: HashMap<ValId, ValId>,
    /// Cached `LoadTaDataPtr(ta) -> ValId`, invalidated by `MAY_GC`.
    ta_ptrs: HashMap<ValId, ValId>,
    /// Cached `GuardTypedArray(val, kind) -> ValId` (replaces duplicate guards with the first guarded val!).
    typed_arr_vals: HashMap<(ValId, u8), ValId>,
    /// Cached pure `LoadObjSlot(obj, slot) -> ValId`, invalidated by any `WRITE_OBJ` / `CALL_ALL`.
    obj_slots: HashMap<(ValId, u16), ValId>,
    /// Cached `GuardNativeFn(val, builtin_id)` — immutable `NativeFnCell`s never mutate!
    native_fns: HashSet<(ValId, u32)>,
    /// Cached pure `F64Bin(op, a, b) -> ValId` and `I32Bin(op, a, b) -> ValId` GVN tables!
    f64_bins: HashMap<(crate::hir::NumBinOp, ValId, ValId), ValId>,
    i32_bins: HashMap<(crate::hir::IntBinOp, ValId, ValId), ValId>,
    /// Cached `BoxF64(v) -> ValId` GVN table!
    box_f64s: HashMap<ValId, ValId>,
    /// Cached pure `ConstF64`/`ConstI32` GVN table.
    const_f64: HashMap<u64, ValId>,
    const_i32: HashMap<i32, ValId>,
}

/// Dominator-tree GVN + redundant guard / bounds elimination pass (no LICM or loop rewrites).
pub fn run_gvn_and_bce_only(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (_idom, children) = compute_dom_tree(hir);
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut to_kill: Vec<InstId> = Vec::new();
    let scope = FactsScope::default();
    walk_dom(hir, 0, &children, scope, &mut replace, &mut to_kill);
    for id in to_kill {
        hir.insts[id.0 as usize].dead = true;
    }
    if replace.iter().any(Option::is_some) {
        apply_replacements(hir, &replace);
    }
    eliminate_dead_insts(hir);
}

/// Run dominator-tree guard elimination, bounds proof, GVN, load-forwarding, and effect-guided LICM.
pub fn run_prove_and_opt(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (idom, children) = compute_dom_tree(hir);
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut to_kill: Vec<InstId> = Vec::new();
    let scope = FactsScope::default();
    walk_dom(hir, 0, &children, scope, &mut replace, &mut to_kill);
    for id in to_kill {
        hir.insts[id.0 as usize].dead = true;
    }
    if replace.iter().any(Option::is_some) {
        apply_replacements(hir, &replace);
    }
    eliminate_dead_insts(hir);
    run_licm(hir, &idom);
    eliminate_dead_insts(hir);
    narrow_counted_i32_loops(hir);
    promote_gc_free_ta_loops(hir);
    eliminate_dead_insts(hir);
}

fn walk_dom(
    hir: &HirFunction,
    bb: usize,
    children: &[Vec<usize>],
    mut facts: FactsScope,
    replace: &mut [Option<ValId>],
    to_kill: &mut Vec<InstId>,
) {
        // Notice: `facts` are propagated along the dominator tree!
        // A loop header `hdr` dominates its loop body, AND if `hdr` has a backedge from the body,
        // any `WRITE_OBJ` / `MAY_GC` / `WRITE_GLOBAL` / `WRITE_ARR` in the loop body invalidates
        // `obj_slots` / `obj_shapes` / `proto_epochs` / `packed_arrs` AT THE START OF `hdr`!
        // Therefore, before walking any block with >1 predecessor (a merge / loop header), conservatively
        // clear mutable heap facts (`obj_slots`, `obj_shapes`, `proto_epochs`, `packed_arrs`) so
        // stores on a backedge or sibling branch can NEVER be shadowed by a stale pre-loop `LoadObjSlot`!
        if hir.blocks[bb].preds.len() > 1 {
            facts.obj_slots.clear();
            facts.obj_shapes.clear();
            facts.proto_epochs.clear();
            facts.packed_arrs.clear();
            facts.ta_ptrs.clear();
        }
        // Mark any non-negative `i32` block params (`i32_min >= 0`, e.g. loop counters proven `>= 0`!)
        for (&pv, &pty) in hir.blocks[bb].params.iter().zip(hir.blocks[bb].param_types.iter()) {
            if pty.repr == crate::hir::Repr::I32 && pty.i32_min >= 0 {
                facts.non_neg_i32.insert(pv);
            }
        }
        for &inst_id in &hir.blocks[bb].insts {
        let inst = &hir.insts[inst_id.0 as usize];
        if inst.dead {
            continue;
        }
        let eff = inst.op.effect();
        if eff.has(Effect::WRITE_OBJ) || (eff.has(Effect::MAY_GC) && !matches!(inst.op, HirOp::LoadStr(_))) {
            facts.obj_slots.clear();
        }
        if eff.has(Effect::MAY_GC) && !matches!(inst.op, HirOp::LoadStr(_)) {
            facts.ta_ptrs.clear();
            facts.ta_lens.clear();
            facts.typed_arr_vals.clear();
        }
        if eff.has(Effect::WRITE_GLOBAL) {
            facts.proto_epochs.clear();
        }
        if eff.has(Effect::WRITE_OBJ) {
            facts.obj_shapes.clear();
        }
        if eff.has(Effect::WRITE_ARR) {
            facts.packed_arrs.clear();
        }

        match inst.op {
            HirOp::ConstF64(bits) => {
                if let Some(&prev) = facts.const_f64.get(&bits) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.const_f64.insert(bits, inst.val);
                }
            }
            HirOp::ConstI32(k) => {
                if k >= 0 {
                    facts.non_neg_i32.insert(inst.val);
                }
                if let Some(&prev) = facts.const_i32.get(&k) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.const_i32.insert(k, inst.val);
                }
            }
            HirOp::GuardProtoEpoch { expected, .. } => {
                if facts.proto_epochs.contains(&expected) {
                    to_kill.push(inst_id);
                } else {
                    facts.proto_epochs.insert(expected);
                }
            }
            HirOp::GuardInlineAsciiStr { val, .. } => {
                if let Some(&prev) = facts.ascii_strs.get(&val) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.ascii_strs.insert(val, inst.val);
                }
            }
            HirOp::GuardNum { val, .. } => {
                if let Some(&prev) = facts.guarded_nums.get(&val) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.guarded_nums.insert(val, inst.val);
                }
            }
            HirOp::GuardObjShape {
                val,
                shape_id,
                min_inline_cap,
                ..
            } => {
                // Any dominating `GuardObjShape(val, shape_id, cap2)` with `cap2 >= min_inline_cap`
                // strictly dominates and satisfies this guard!
                let dom_prev = facts
                    .obj_shapes
                    .iter()
                    .find(|&(&(v, sid, cap), _)| v == val && sid == shape_id && cap >= min_inline_cap)
                    .map(|(_, &prev)| prev);
                if let Some(prev) = dom_prev {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.obj_shapes.insert((val, shape_id, min_inline_cap), inst.val);
                }
            }
            HirOp::GuardNativeFn {
                val, builtin_id, ..
            } => {
                if facts.native_fns.contains(&(val, builtin_id)) {
                    to_kill.push(inst_id);
                } else {
                    facts.native_fns.insert((val, builtin_id));
                }
            }
            HirOp::F64Bin { op, a, b } => {
                if let Some(&prev) = facts.f64_bins.get(&(op, a, b)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.f64_bins.insert((op, a, b), inst.val);
                }
            }
            HirOp::I32Bin { op, a, b } => {
                if let Some(&prev) = facts.i32_bins.get(&(op, a, b)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.i32_bins.insert((op, a, b), inst.val);
                }
            }
            HirOp::BoxF64(f) => {
                if let Some(&prev) = facts.box_f64s.get(&f) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.box_f64s.insert(f, inst.val);
                }
            }
            HirOp::GuardPackedDoubleArr { val, .. } => {
                if facts.packed_arrs.contains(&val) {
                    replace[inst.val.0 as usize] = Some(val);
                    to_kill.push(inst_id);
                } else {
                    facts.packed_arrs.insert(val);
                }
            }
            HirOp::GuardTypedArray { val, kind, .. } => {
                if let Some(&prev) = facts.typed_arr_vals.get(&(val, kind)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.typed_arr_vals.insert((val, kind), inst.val);
                }
            }
            HirOp::LoadTaDataPtr { ta, .. } => {
                if let Some(&prev) = facts.ta_ptrs.get(&ta) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.ta_ptrs.insert(ta, inst.val);
                }
            }
            HirOp::ArrOrTaLen(ta) => {
                facts.non_neg_i32.insert(inst.val);
                if let Some(&prev) = facts.ta_lens.get(&ta) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.ta_lens.insert(ta, inst.val);
                }
            }
            HirOp::InlineStrLen(s) => {
                facts.non_neg_i32.insert(inst.val);
                if let Some(&prev) = facts.str_lens.get(&s) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.str_lens.insert(s, inst.val);
                }
            }
            HirOp::InlineStrCharCode { .. } => {
                facts.non_neg_i32.insert(inst.val);
            }
            HirOp::GuardBounds { idx, len, .. } => {
                if facts.proved_bounds.contains(&(idx, len)) {
                    to_kill.push(inst_id);
                } else {
                    facts.proved_bounds.insert((idx, len));
                    facts.non_neg_i32.insert(idx);
                }
            }
            HirOp::LoadObjSlot { obj, slot } => {
                if let Some(&prev) = facts.obj_slots.get(&(obj, slot)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.obj_slots.insert((obj, slot), inst.val);
                }
            }
            HirOp::StoreObjSlot { obj, slot, val, .. } => {
                facts.obj_slots.insert((obj, slot), val);
            }
            _ => {}
        }
    }

    // Propagate branch-edge facts to dominated children (`if (i < len)` -> `proved_bounds.insert((i, len))` in then_bb!).
    for &child in &children[bb] {
        let mut child_facts = facts.clone();
        if let Terminator::Branch {
            cond, then_bb, ..
        } = hir.blocks[bb].term
            && then_bb.0 as usize == child
            && hir.blocks[child].preds.len() == 1
        {
            match hir.inst(cond).op {
                HirOp::I32Cmp {
                    op: CmpOp::Lt,
                    a,
                    b,
                } if child_facts.non_neg_i32.contains(&a) => {
                    child_facts.proved_bounds.insert((a, b));
                }
                HirOp::F64Cmp {
                    op: CmpOp::Lt,
                    a,
                    b,
                } => {
                    if let (HirOp::I32ToF64(ia), HirOp::I32ToF64(ib)) =
                        (hir.inst(a).op.clone(), hir.inst(b).op.clone())
                        && child_facts.non_neg_i32.contains(&ia)
                    {
                        child_facts.proved_bounds.insert((ia, ib));
                    }
                }
                _ => {}
            }
        }
        walk_dom(hir, child, children, child_facts, replace, to_kill);
    }
}

/// Effect-guided Loop-Invariant Code Motion (LICM):
/// Hoists loop-invariant guards (`GuardProtoEpoch`, `GuardInlineAsciiStr`, `GuardObjShape`,
/// `GuardPackedDoubleArr`, `GuardTypedArray`, `InlineStrLen`, `ConstF64`, `ConstI32`) out of
/// single-preheader natural loops when the loop body contains no conflicting writes and the guard
/// executes unconditionally in the loop header!
fn run_licm(hir: &mut HirFunction, idom: &[Option<usize>]) {
    let n = hir.blocks.len();
    for hdr in 1..n {
        // Identify natural loop backedges targeting `hdr`.
        let back_preds: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| dominates(idom, hdr, p))
            .collect();
        if back_preds.is_empty() {
            continue;
        }
        let non_back: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| !dominates(idom, hdr, p))
            .collect();
        if non_back.len() != 1 {
            continue;
        }
        let preheader = non_back[0];
        // Preheader can be EITHER an unconditional `Jump -> hdr` OR a `Branch` directly into `hdr`
        // (very common in `ibex-compile` bytecode: `JLessN8 i, len -> loop_hdr` where `then_bb == hdr`!).
        let preheader_is_jump = matches!(
            hir.blocks[preheader].term,
            Terminator::Jump { target, .. } if target.0 as usize == hdr
        );
        let hdr_args: Vec<ValId> = match &hir.blocks[preheader].term {
            Terminator::Jump { target, args, .. } if target.0 as usize == hdr => args.clone(),
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } => {
                if then_bb.0 as usize == hdr && else_bb.0 as usize != hdr {
                    then_args.clone()
                } else if else_bb.0 as usize == hdr && then_bb.0 as usize != hdr {
                    else_args.clone()
                } else {
                    continue;
                }
            }
            _ => continue,
        };

        // Collect all blocks in the natural loop.
        let mut loop_blocks = HashSet::new();
        loop_blocks.insert(hdr);
        let mut stack = back_preds;
        while let Some(b) = stack.pop() {
            if loop_blocks.insert(b) {
                for &p in &hir.blocks[b].preds {
                    stack.push(p.0 as usize);
                }
            }
        }

        // First collect initial loop defs so we know which preheader values live outside the loop.
        let mut init_loop_defs: HashSet<ValId> = HashSet::new();
        for &lb in &loop_blocks {
            for &p in &hir.blocks[lb].params {
                init_loop_defs.insert(p);
            }
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if !inst.dead {
                    init_loop_defs.insert(inst.val);
                }
            }
        }

        // Detect loop-invariant values even when passed through a loop-header block parameter
        // (`hdr.params[pi]` whose backedge arg equals `hdr.params[pi]` itself -> invariant across all iterations!).
        let mut param_to_preheader: HashMap<ValId, ValId> = HashMap::new();
        for (pi, &param_v) in hir.blocks[hdr].params.iter().enumerate() {
            let Some(&init_v) = hdr_args.get(pi) else {
                continue;
            };
            if init_loop_defs.contains(&init_v) {
                continue;
            }
            // Check every backedge into `hdr`: if it passes `param_v` unchanged (or `init_v`),
            // then `param_v` is strictly loop-invariant and equal to `init_v`!
            let mut unchanged = true;
            for &pred_id in &hir.blocks[hdr].preds {
                let p = pred_id.0 as usize;
                if p == preheader {
                    continue;
                }
                let check_args = |args: &[ValId]| -> bool {
                    args.get(pi).copied().is_some_and(|a| a == param_v || a == init_v)
                };
                match &hir.blocks[p].term {
                    Terminator::Jump { target, args, .. } if target.0 as usize == hdr => {
                        if !check_args(args) {
                            unchanged = false;
                        }
                    }
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        if then_bb.0 as usize == hdr && !check_args(then_args) {
                            unchanged = false;
                        }
                        if else_bb.0 as usize == hdr && !check_args(else_args) {
                            unchanged = false;
                        }
                    }
                    _ => unchanged = false,
                }
            }
            if unchanged {
                param_to_preheader.insert(param_v, init_v);
            }
        }
        // Rewrite invariant loop-header block params directly to their preheader `init_v` across the loop!
        if !param_to_preheader.is_empty() {
            let mut rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
            for (&p, &init_v) in &param_to_preheader {
                rep[p.0 as usize] = Some(init_v);
            }
            apply_replacements(hir, &rep);
        }

        // Summarize all write effects inside the loop body.
        // Note: `GetLength` on strings/arrays/TypedArrays is pure (its slow path only fires on
        // getters/proxies), and `GetLength` never writes `global_obj`/`Math` or strings unless it
        // invokes a getter. We keep `GetLength` conservative for `WRITE_OBJ` when checking
        // `LoadObjSlot` UNLESS `GetLength` is itself guarded/hoisted, so let's ALSO hoist pure
        // `GetLength` out of `hdr` when `!loop_writes.has(Effect::WRITE_ARR | Effect::WRITE_OBJ)`
        // (ignoring `GetLength`'s own `CALL_ALL` effect on string receivers!).
        // Better yet: if `s` is guarded by `GuardInlineAsciiStr` inside the loop body, `GetLength(s)`
        // can be replaced with `BoxF64(I32ToF64(InlineStrLen(gs)))` right here — pure & hoistable!
        let mut str_guarded_vals: HashMap<ValId, ValId> = HashMap::new();
        for &lb in &loop_blocks {
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if !inst.dead
                    && let HirOp::GuardInlineAsciiStr { val, .. } = inst.op
                {
                    str_guarded_vals.insert(val, inst.val);
                }
            }
        }
        let mut loop_has_call_or_gc = false;
        let mut loop_has_mut_arr_len = false;
        for &lb in &loop_blocks {
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::Call { .. }
                    | HirOp::CallProp { .. }
                    | HirOp::Construct { .. }
                    | HirOp::ArrayPush { .. }
                    | HirOp::PutById { .. }
                    | HirOp::StoreObjSlot { .. } => {
                        loop_has_call_or_gc = true;
                        loop_has_mut_arr_len = true;
                    }
                    HirOp::PutByVal { .. } => {
                        // Writing arr[i] = v could extend a JS Array's length when i >= arr.length;
                        // TypedArray lengths are immutable, but be sound for generic GetLength!
                        loop_has_mut_arr_len = true;
                    }
                    _ => {}
                }
            }
        }
        let mut loop_writes = Effect::PURE;
        let mut loop_defs: HashSet<ValId> = HashSet::new();
        for &lb in &loop_blocks {
            for &p in &hir.blocks[lb].params {
                loop_defs.insert(p);
            }
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if !inst.dead {
                    loop_defs.insert(inst.val);
                    // A `GetLength(x)` whose `x` is proven to be a 1-byte string (`GuardInlineAsciiStr`)
                    // never invokes JS getters and cannot mutate objects or globals!
                    let eff = match inst.op {
                        HirOp::GetLength { obj, .. } if str_guarded_vals.contains_key(&obj) => {
                            Effect::MAY_DEOPT
                        }
                        _ => inst.op.effect(),
                    };
                    loop_writes = loop_writes.union(eff);
                }
            }
        }

        // Hoist pure or non-conflicting invariant guards from ALL loop blocks that execute
        // unconditionally (specifically `hdr` and any single-body block dominated by `hdr` that
        // is entered unconditionally when the loop iterates — e.g. `if (i < len) { body }` where
        // `body` is the ONLY loop body block!).
        let mut hoist_blocks = vec![hdr];
        if let Terminator::Branch {
            then_bb, else_bb, ..
        } = hir.blocks[hdr].term
        {
            let tb = then_bb.0 as usize;
            let eb = else_bb.0 as usize;
            if loop_blocks.contains(&tb) && !loop_blocks.contains(&eb) && hir.blocks[tb].preds.len() == 1 {
                hoist_blocks.push(tb);
            } else if loop_blocks.contains(&eb) && !loop_blocks.contains(&tb) && hir.blocks[eb].preds.len() == 1 {
                hoist_blocks.push(eb);
            }
        }
        // Collect a preheader-safe `DeoptState` ID so loop-invariant guards from the single loop
        // body `tb` can ALSO be hoisted out of the loop! Specifically, `preheader` unconditionally
        // jumps to `hdr` (`Terminator::Jump { target: hdr, args }`), so any guard hoisted from
        // `hdr` OR `tb` to the end of `preheader` can safely deopt to `hdr.bc_pc` with `hdr`'s
        // `reg_map` remapped through `hdr.params -> preheader_args`!
        let preheader_deopt: Option<u32> = if !preheader_is_jump {
            // Even when `preheader` terminates in `Branch` (e.g. `JLessN8 i, len -> hdr`),
            // we can safely hoist guards from `hdr` to `preheader` ONLY by deopting to `preheader`'s
            // own last safe PC? Better: if `preheader` already has a `GuardNum`/`GetLength` at end,
            // or if `hdr` has a `GuardTypedArray` on a value defined in `preheader`, wait — deopting
            // to `hdr.bc_pc` from `preheader` when `preheader`'s branch would have skipped `hdr` would
            // execute `hdr` once! Instead, check if `preheader` is ONLY followed by `hdr` when `cond`
            // is true — so hoist ONLY if `hdr` is guarded OR synthesize a tiny preheader block!
            // Wait: hoisting a `GuardTypedArray` into `preheader` is ONLY unsound if `hdr` wouldn't
            // execute (e.g. len == 0 and `buf` wasn't a TA)! Even simpler: if `preheader` has a
            // `DeoptState` at `preheader_term_pc` (say from `GetLength` / `GuardNum` in `preheader`),
            // deopting to `preheader`'s branch PC re-runs `JLessN8` in the interpreter, which handles
            // BOTH `len == 0` AND `len > 0` with 100% exact semantics!
            hir.blocks[preheader]
                .insts
                .iter()
                .rev()
                .filter_map(|&id| crate::rules::inst_deopt_id(&hir.insts[id.0 as usize].op))
                .next()
                .filter(|&did| {
                    // Only safe if no side-effecting instruction occurred in `preheader` AFTER `did`'s inst!
                    if let Some(pos) = hir.blocks[preheader]
                        .insts
                        .iter()
                        .rposition(|&id| crate::rules::inst_deopt_id(&hir.insts[id.0 as usize].op) == Some(did))
                    {
                        hir.blocks[preheader].insts[pos + 1..].iter().all(|&id| {
                            let eff = hir.insts[id.0 as usize].op.effect();
                            !eff.has(Effect::WRITE_OBJ)
                                && !eff.has(Effect::WRITE_ARR)
                                && !eff.has(Effect::WRITE_UPVAL)
                                && !eff.has(Effect::WRITE_GLOBAL)
                                && !eff.has(Effect::MAY_GC)
                                && !eff.has(Effect::MAY_THROW)
                        })
                    } else {
                        false
                    }
                })
        } else {
            // Collect a preheader-safe `DeoptState` ID so loop-invariant guards from `hdr` OR `tb`
            // can safely deopt to `hdr.bc_pc` with `hdr`'s `reg_map` remapped through `hdr.params -> hdr_args`!
            let hdr_pc = hir.blocks[hdr].bc_pc;
            let hdr_deopt_id = hir.blocks[hdr]
                .insts
                .iter()
                .filter_map(|&id| crate::rules::inst_deopt_id(&hir.insts[id.0 as usize].op))
                .find(|&did| hir.deopts[did as usize].bc_pc == hdr_pc)
                .or_else(|| {
                    // Fallback: synthesize a DeoptState directly from `hdr.params` + `block_param_bc_regs[hdr]`
                    // when `hdr` has no guard instruction of its own (e.g. `GetLength` was already hoisted)!
                    let mut rmap = Vec::new();
                    if let Some(bc_regs) = hir.block_param_bc_regs.get(hdr) {
                        for (&bc_r, &arg) in bc_regs.iter().zip(hdr_args.iter()) {
                            rmap.push((bc_r, arg));
                        }
                    }
                    if !rmap.is_empty() && rmap.iter().all(|&(_, v)| !loop_defs.contains(&v)) {
                        Some(hir.add_deopt(crate::hir::DeoptState {
                            bc_pc: hdr_pc,
                            reg_map: rmap,
                        }))
                    } else {
                        None
                    }
                });
            hdr_deopt_id.and_then(|did| {
                let mut d = hir.deopts[did as usize].clone();
                let params = &hir.blocks[hdr].params;
                for &mut (_, ref mut v) in &mut d.reg_map {
                    if let Some(pi) = params.iter().position(|&p| p == *v)
                        && let Some(&arg) = hdr_args.get(pi)
                    {
                        *v = arg;
                    }
                }
                if d.reg_map.iter().all(|&(_, v)| !loop_defs.contains(&v)) {
                    Some(hir.add_deopt(d))
                } else {
                    None
                }
            })
        };

        let mut hoisted = Vec::new();
        let mut hoisted_vals: HashSet<ValId> = HashSet::new();
        for &hb in &hoist_blocks {
            let allow_deopt_hoist = preheader_deopt.is_some();
            let mut hb_hoisted = Vec::new();
            for &id in &hir.blocks[hb].insts {
                let inst = &hir.insts[id.0 as usize];
                if inst.dead {
                    continue;
                }
                let can_hoist = match inst.op {
                    HirOp::ConstF64(_)
                    | HirOp::ConstI32(_)
                    | HirOp::ConstTagged(_)
                    | HirOp::LoadGlobal
                    | HirOp::LoadThis
                    | HirOp::GetUpval(_)
                    | HirOp::InlineStrLen(_) => true,
                    HirOp::LoadStr(_) => allow_deopt_hoist,
                    HirOp::GuardProtoEpoch { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::WRITE_GLOBAL)
                    }
                    HirOp::GuardInlineAsciiStr { .. }
                    | HirOp::GuardNum { .. }
                    | HirOp::GuardNativeFn { .. } => allow_deopt_hoist,
                    HirOp::GuardObjShape { .. } | HirOp::LoadObjOverflowSlot { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::WRITE_OBJ)
                    }
                    HirOp::LoadObjSlot { .. } => !loop_writes.has(Effect::WRITE_OBJ),
                    HirOp::GetLength { obj, .. } => {
                        allow_deopt_hoist
                            && (str_guarded_vals.contains_key(&obj)
                                || (!loop_has_call_or_gc && !loop_has_mut_arr_len))
                    }
                    HirOp::GuardPackedDoubleArr { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::WRITE_ARR)
                    }
                    HirOp::GuardTypedArray { .. } | HirOp::LoadTaDataPtr { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::MAY_GC) && !loop_has_call_or_gc
                    }
                    HirOp::ArrOrTaLen(_) => !loop_writes.has(Effect::MAY_GC) && !loop_has_mut_arr_len,
                    _ => false,
                };
                if !can_hoist {
                    continue;
                }
                let mut invariant = true;
                inst.op.for_each_use(|u| {
                    if loop_defs.contains(&u) && !hoisted_vals.contains(&u) {
                        invariant = false;
                    }
                });
                if invariant {
                    hb_hoisted.push(id);
                    hoisted_vals.insert(inst.val);
                }
            }
            if !hb_hoisted.is_empty() {
                // Rewrite `deopt` ID on ANY hoisted guard (from `hdr` OR `tb`) to `preheader_deopt`
                // so deopt from `preheader` never references loop-header block params (`v` defined in `hdr`)!
                if let Some(pdid) = preheader_deopt {
                    for &id in &hb_hoisted {
                        rewrite_op_deopt(&mut hir.insts[id.0 as usize].op, pdid);
                    }
                }
                let set: HashSet<InstId> = hb_hoisted.iter().copied().collect();
                hir.blocks[hb].insts.retain(|id| !set.contains(id));
                hoisted.extend(hb_hoisted);
            }
        }
        if !hoisted.is_empty() {
            hir.blocks[preheader].insts.extend(hoisted);
        }
    }
}

fn rewrite_op_deopt(op: &mut HirOp, new_deopt: u32) {
    match op {
        HirOp::GuardProtoEpoch { deopt, .. }
        | HirOp::GuardInlineAsciiStr { deopt, .. }
        | HirOp::GuardNum { deopt, .. }
        | HirOp::GuardNativeFn { deopt, .. }
        | HirOp::GuardObjShape { deopt, .. }
        | HirOp::LoadObjOverflowSlot { deopt, .. }
        | HirOp::GetLength { deopt, .. }
        | HirOp::GuardPackedDoubleArr { deopt, .. }
        | HirOp::GuardTypedArray { deopt, .. }
        | HirOp::LoadTaDataPtr { deopt, .. }
        | HirOp::StoreTaElemFast { deopt, .. } => *deopt = new_deopt,
        _ => {}
    }
}

fn dominates(idom: &[Option<usize>], a: usize, mut b: usize) -> bool {
    loop {
        if b == a {
            return true;
        }
        match idom[b] {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    }
}

/// Narrow counted `f64` loop induction variables (`for (let i = 0; i < N; i += 1)` where `N` is
/// `<= 0x7FFF_FFFE`, e.g. `GetLength`/`ArrOrTaLen` or exact non-negative `ConstF64`) directly into
/// unboxed `Repr::I32` with `i32_min = 0`!
///
/// Eliminates `F64ToI32(i)` on every element access AND turns `F64Bin(Add, i, 1.0)` + `F64Cmp(Lt, i, len)`
/// into 2-cycle `add r32, 1` + `cmp r32, len; jb` AND enables `GuardBounds(i, len)` elimination!
fn narrow_counted_i32_loops(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (idom, _) = compute_dom_tree(hir);
    let n = hir.blocks.len();
    for hdr in 1..n {
        let back_preds: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| dominates(&idom, hdr, p))
            .collect();
        if back_preds.len() != 1 {
            continue;
        }
        let non_back: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| !dominates(&idom, hdr, p))
            .collect();
        if non_back.len() != 1 {
            continue;
        }
        let preheader = non_back[0];
        let back_bb = back_preds[0];
        let hdr_id = crate::hir::BlockId(hdr as u32);
        let pre_args = match edge_args_to(&hir.blocks[preheader].term, hdr_id) {
            Some(a) => a,
            None => continue,
        };
        let back_args = match edge_args_to(&hir.blocks[back_bb].term, hdr_id) {
            Some(a) => a,
            None => continue,
        };

        let num_params = hir.blocks[hdr].params.len();
        for pi in 0..num_params {
            if hir.blocks[hdr].param_types[pi].repr != crate::hir::Repr::F64 {
                continue;
            }
            let pval = hir.blocks[hdr].params[pi];
            let init_v = pre_args[pi];
            let next_v = back_args[pi];
            // 1. Check `init_v` is `ConstF64(k)` with exact non-negative integer `0 <= k <= 0x3FFF_FFFF`.
            let init_k = match hir.inst(init_v).op {
                HirOp::ConstF64(bits) if bits != (1u64 << 63) => {
                    let d = f64::from_bits(bits);
                    let k = d as i32;
                    if d.is_finite() && (k as f64) == d && (0..=0x3FFF_FFFF).contains(&k) {
                        k
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            // 2. Check `next_v` is `F64Bin(Add, pval, ConstF64(step))` with exact positive integer `1 <= step <= 64`.
            let step_k = match hir.inst(next_v).op {
                HirOp::F64Bin {
                    op: crate::hir::NumBinOp::Add,
                    a,
                    b,
                } => {
                    let other = if a == pval {
                        b
                    } else if b == pval {
                        a
                    } else {
                        continue;
                    };
                    match hir.inst(other).op {
                        HirOp::ConstF64(bits) => {
                            let d = f64::from_bits(bits);
                            let s = d as i32;
                            if d.is_finite() && (s as f64) == d && (1..=64).contains(&s) {
                                s
                            } else {
                                continue;
                            }
                        }
                        _ => continue,
                    }
                }
                _ => continue,
            };
            // 3. Verify `hdr` or `back_bb` guards `pval < limit` (or `next_v < limit`) with an upper bound
            //    guaranteed `< i32::MAX - step_k` so `i + step_k` can NEVER overflow `i32`!
            let find_safe_limit = |cmp_val: ValId, target_var: ValId| -> Option<(ValId, SafeLimitKind)> {
                if let HirOp::F64Cmp { op: CmpOp::Lt, a, b } = hir.inst(cmp_val).op
                    && a == target_var
                {
                    match hir.inst(b).op {
                        HirOp::ConstF64(bits) if bits != (1u64 << 63) => {
                            let d = f64::from_bits(bits);
                            let lim = d as i32;
                            if d.is_finite()
                                && (lim as f64) == d
                                && lim >= 0
                                && lim <= i32::MAX - step_k
                            {
                                return Some((b, SafeLimitKind::ConstI32(lim)));
                            }
                        }
                        HirOp::GuardNum { val: gv, .. } => {
                            if let HirOp::GetLength { obj, .. } = hir.inst(gv).op {
                                return Some((b, SafeLimitKind::GetLengthObj(obj)));
                            }
                        }
                        HirOp::I32ToF64(iv) => {
                            if matches!(hir.inst(iv).op, HirOp::ArrOrTaLen(_) | HirOp::InlineStrLen(_)) {
                                return Some((b, SafeLimitKind::ExistingI32(iv)));
                            }
                        }
                        _ => {}
                    }
                }
                None
            };
            let cmp_cand: Option<(ValId, ValId, SafeLimitKind)> = match hir.blocks[hdr].term {
                Terminator::Branch { cond, .. } => {
                    find_safe_limit(cond, pval).map(|(lim, k)| (cond, lim, k))
                }
                _ => None,
            }
            .or_else(|| match hir.blocks[back_bb].term {
                Terminator::Branch { cond, .. } => {
                    find_safe_limit(cond, next_v).map(|(lim, k)| (cond, lim, k))
                }
                _ => None,
            });
            let Some((cmp_val, _lim_val, lim_kind)) = cmp_cand else {
                continue;
            };
            // Check if `lim_kind` is `GetLengthObj(obj)` — ensure `obj` has a `GuardTypedArray` or
            // `GuardInlineAsciiStr` dominating `hdr` (so its length fits in `0..=0x7FFF_FF00`, since
            // Ibex3 cage size is <= 2 GiB and `Uint8Array` / `String` max length is `< 2^30`!).
            let lim_i32_val: ValId = match lim_kind {
                SafeLimitKind::ConstI32(k) => {
                    let ppc = hir.blocks[preheader].bc_pc;
                    hir.emit(
                        crate::hir::BlockId(preheader as u32),
                        ppc,
                        crate::hir::ValueType::i32_range(k, k),
                        HirOp::ConstI32(k),
                    )
                }
                SafeLimitKind::ExistingI32(iv) => iv,
                SafeLimitKind::GetLengthObj(obj) => {
                    // Find a dominating `GuardTypedArray { val: obj, .. }` or `GuardInlineAsciiStr { val: obj, .. }` in `preheader`!
                    let guarded = hir.blocks[preheader].insts.iter().find_map(|&id| {
                        let ins = &hir.insts[id.0 as usize];
                        if !ins.dead {
                            match ins.op {
                                HirOp::GuardTypedArray { val, .. } if val == obj => Some((ins.val, false)),
                                HirOp::GuardInlineAsciiStr { val, .. } if val == obj => Some((ins.val, true)),
                                _ => None,
                            }
                        } else {
                            None
                        }
                    });
                    let Some((gval, is_str)) = guarded else {
                        continue;
                    };
                    let ppc = hir.blocks[preheader].bc_pc;
                    if is_str {
                        hir.emit(
                            crate::hir::BlockId(preheader as u32),
                            ppc,
                            crate::hir::ValueType::i32_range(0, i32::MAX - step_k),
                            HirOp::InlineStrLen(gval),
                        )
                    } else {
                        hir.emit(
                            crate::hir::BlockId(preheader as u32),
                            ppc,
                            crate::hir::ValueType::i32_range(0, i32::MAX - step_k),
                            HirOp::ArrOrTaLen(gval),
                        )
                    }
                }
            };
            // Ensure all uses of `pval` and `next_v` are compatible with `i32` narrowing (or can read
            // `I32ToF64(pval)` if needed): specifically, avoid narrowing if `pval` is ONLY used as `f64`
            // arithmetic with no `F64ToI32` use AND `step_k` doesn't benefit (Wait: narrowing `i` STILL
            // makes `i++` and `i < len` integer ops even when `s += i`!). Check that `next_v` has no
            // external uses outside `back_bb` terminator / `cmp_val` / `DeoptState` / `F64ToI32`.
            let mut safe_next_uses = true;
            for inst in &hir.insts {
                if inst.dead || inst.val == cmp_val {
                    continue;
                }
                let mut uses_next = false;
                inst.op.for_each_use(|u| {
                    if u == next_v {
                        uses_next = true;
                    }
                });
                if uses_next && !matches!(inst.op, HirOp::F64ToI32(_)) {
                    safe_next_uses = false;
                    break;
                }
            }
            if !safe_next_uses {
                continue;
            }
            // Rewrite!
            // a) Emit `ConstI32(init_k)` in `preheader`, `ConstI32(step_k)` in `preheader`.
            let ppc = hir.blocks[preheader].bc_pc;
            let init_i32 = hir.emit(
                crate::hir::BlockId(preheader as u32),
                ppc,
                crate::hir::ValueType::i32_range(init_k, init_k),
                HirOp::ConstI32(init_k),
            );
            let step_i32 = hir.emit(
                crate::hir::BlockId(preheader as u32),
                ppc,
                crate::hir::ValueType::i32_range(step_k, step_k),
                HirOp::ConstI32(step_k),
            );
            // b) Promote `hdr.params[pi]` from `F64` -> `I32` (`i32_min = init_k >= 0`)!
            hir.blocks[hdr].param_types[pi] = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            let p_iid = hir.val_to_inst[pval.0 as usize];
            hir.insts[p_iid.0 as usize].ty = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            // c) Rewrite `next_v` from `F64Bin(Add, pval, step)` -> `I32Bin(Add, pval, step_i32)`!
            let next_iid = hir.val_to_inst[next_v.0 as usize];
            hir.insts[next_iid.0 as usize].op = HirOp::I32Bin {
                op: crate::hir::IntBinOp::Add,
                a: pval,
                b: step_i32,
            };
            hir.insts[next_iid.0 as usize].ty = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            // d) Rewrite `cmp_val` from `F64Cmp(Lt, var, lim)` -> `I32Cmp(Lt, var, lim_i32_val)`!
            let cmp_iid = hir.val_to_inst[cmp_val.0 as usize];
            let cmp_lhs = match hir.insts[cmp_iid.0 as usize].op {
                HirOp::F64Cmp { a, .. } => a,
                _ => pval,
            };
            hir.insts[cmp_iid.0 as usize].op = HirOp::I32Cmp {
                op: CmpOp::Lt,
                a: cmp_lhs,
                b: lim_i32_val,
            };
            // e) Rewrite edge arg `preheader -> hdr[pi]` to `init_i32`!
            rewrite_edge_arg(&mut hir.blocks[preheader].term, hdr_id, pi, init_i32);
            // f) Rewrite any `F64ToI32(pval)` -> `pval` and `F64ToI32(next_v)` -> `next_v`, and if any
            //    remaining instruction needs `pval` as `F64` (e.g. `s += i`), insert `I32ToF64(pval)` at head of `hdr`!
            let mut need_f64_p = false;
            let mut rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
            for idx in 0..hir.insts.len() {
                if hir.insts[idx].dead || idx == next_iid.0 as usize || idx == cmp_iid.0 as usize {
                    continue;
                }
                match hir.insts[idx].op {
                    HirOp::F64ToI32(u) if u == pval => {
                        rep[hir.insts[idx].val.0 as usize] = Some(pval);
                        hir.insts[idx].dead = true;
                    }
                    HirOp::F64ToI32(u) if u == next_v => {
                        rep[hir.insts[idx].val.0 as usize] = Some(next_v);
                        hir.insts[idx].dead = true;
                    }
                    _ => {
                        hir.insts[idx].op.for_each_use(|u| {
                            if u == pval {
                                need_f64_p = true;
                            }
                        });
                    }
                }
            }
            for (bi2, b2) in hir.blocks.iter().enumerate() {
                match &b2.term {
                    Terminator::Return(v) if *v == pval => {}
                    Terminator::Jump { target, args, .. } => {
                        for (ai, &a) in args.iter().enumerate() {
                            if a == pval && !(*target == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                    }
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        for (ai, &a) in then_args.iter().enumerate() {
                            if a == pval && !(*then_bb == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                        for (ai, &a) in else_args.iter().enumerate() {
                            if a == pval && !(*else_bb == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                    }
                    _ => {
                        let _ = bi2;
                    }
                }
            }
            if rep.iter().any(Option::is_some) {
                apply_replacements(hir, &rep);
            }
            if need_f64_p {
                let f_id = InstId(hir.insts.len() as u32);
                let f_val = ValId(hir.val_to_inst.len() as u32);
                hir.val_to_inst.push(f_id);
                hir.insts.push(crate::hir::HirInst {
                    id: f_id,
                    val: f_val,
                    ty: crate::hir::ValueType::UNBOXED_F64,
                    op: HirOp::I32ToF64(pval),
                    bc_pc: hir.blocks[hdr].bc_pc,
                    dead: false,
                });
                for idx in 0..hir.insts.len() {
                    if idx == f_id.0 as usize
                        || idx == next_iid.0 as usize
                        || idx == cmp_iid.0 as usize
                        || hir.insts[idx].dead
                    {
                        continue;
                    }
                    // Keep `i32` consumers (`LoadTypedArrayElem`, `StoreTypedArrayElem`, `GuardBounds`, `InlineStrCharCode`, `I32Bin`, `I32Cmp`) on `pval` directly!
                    if matches!(
                        hir.insts[idx].op,
                        HirOp::LoadTypedArrayElem { .. }
                            | HirOp::StoreTypedArrayElem { .. }
                            | HirOp::LoadTaElemFast { .. }
                            | HirOp::StoreTaElemFast { .. }
                            | HirOp::GuardBounds { .. }
                            | HirOp::InlineStrCharCode { .. }
                            | HirOp::I32Bin { .. }
                            | HirOp::I32Cmp { .. }
                    ) {
                        continue;
                    }
                    hir.insts[idx].op.rewrite_uses(|u| {
                        if *u == pval {
                            *u = f_val;
                        }
                    });
                }
                for b2 in &mut hir.blocks {
                    match &mut b2.term {
                        Terminator::Jump { target, args, .. } => {
                            for (ai, a) in args.iter_mut().enumerate() {
                                if *a == pval && !(*target == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                        }
                        Terminator::Branch {
                            then_bb,
                            then_args,
                            else_bb,
                            else_args,
                            ..
                        } => {
                            for (ai, a) in then_args.iter_mut().enumerate() {
                                if *a == pval && !(*then_bb == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                            for (ai, a) in else_args.iter_mut().enumerate() {
                                if *a == pval && !(*else_bb == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                hir.blocks[hdr].insts.insert(0, f_id);
            }
        }
    }
}

enum SafeLimitKind {
    ConstI32(i32),
    ExistingI32(ValId),
    GetLengthObj(ValId),
}

fn edge_args_to(term: &Terminator, target_bb: crate::hir::BlockId) -> Option<Vec<ValId>> {
    match term {
        Terminator::Jump { target, args, .. } if *target == target_bb => Some(args.clone()),
        Terminator::Branch {
            then_bb,
            then_args,
            else_bb,
            else_args,
            ..
        } => {
            if *then_bb == target_bb && *else_bb != target_bb {
                Some(then_args.clone())
            } else if *else_bb == target_bb && *then_bb != target_bb {
                Some(else_args.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn rewrite_edge_arg(
    term: &mut Terminator,
    target_bb: crate::hir::BlockId,
    pi: usize,
    new_val: ValId,
) {
    match term {
        Terminator::Jump { target, args, .. } if *target == target_bb => {
            args[pi] = new_val;
        }
        Terminator::Branch {
            then_bb,
            then_args,
            else_bb,
            else_args,
            ..
        } => {
            if *then_bb == target_bb {
                then_args[pi] = new_val;
            }
            if *else_bb == target_bb {
                else_args[pi] = new_val;
            }
        }
        _ => {}
    }
}

/// Promote `LoadTypedArrayElem` / `StoreTypedArrayElem` inside GC-free natural loops into hoisted
/// `LoadTaDataPtr` + `ArrOrTaLen` + `GuardBounds` (eliminated by `walk_dom`!) + 2-instruction
/// `LoadTaElemFast` / `StoreTaElemFast`!
///
/// Safety invariant (verified by `check_lir`!):
/// - `LoadTaDataPtr` produces `Repr::RawPtr`, so we ONLY perform this promotion when the ENTIRE
///   natural loop contains ZERO `Effect::MAY_GC` instructions (and no calls/allocs)!
/// - `FuelCheck` (`ibex_slow_budget`) NEVER triggers GC or detaches ArrayBuffers!
fn promote_gc_free_ta_loops(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (idom, _) = compute_dom_tree(hir);
    let n = hir.blocks.len();
    for hdr in 1..n {
        let back_preds: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| dominates(&idom, hdr, p))
            .collect();
        if back_preds.is_empty() {
            continue;
        }
        let non_back: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| !dominates(&idom, hdr, p))
            .collect();
        if non_back.len() != 1 {
            continue;
        }
        let preheader = non_back[0];
        let mut loop_blocks = HashSet::new();
        loop_blocks.insert(hdr);
        let mut stack = back_preds;
        while let Some(b) = stack.pop() {
            if loop_blocks.insert(b) {
                for &p in &hir.blocks[b].preds {
                    stack.push(p.0 as usize);
                }
            }
        }
        // Check: ZERO `Effect::MAY_GC` instructions anywhere inside the loop!
        let mut has_gc = false;
        let mut loop_defs = HashSet::new();
        for &lb in &loop_blocks {
            for &p in &hir.blocks[lb].params {
                loop_defs.insert(p);
            }
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if !inst.dead {
                    loop_defs.insert(inst.val);
                    if inst.op.effect().has(Effect::MAY_GC) {
                        has_gc = true;
                        break;
                    }
                }
            }
            if has_gc {
                break;
            }
        }
        if has_gc {
            continue;
        }
        // Check if `preheader` has a valid `DeoptState` for hoisting `LoadTaDataPtr` (reuse the
        // `GuardTypedArray` deopt ID in `preheader`, since `GuardTypedArray` already lives there!).
        let mut ta_hoisted: HashMap<ValId, (ValId, ValId)> = HashMap::new(); // ta -> (data_ptr, len)
        for &lb in &loop_blocks {
            let inst_ids = hir.blocks[lb].insts.clone();
            let mut new_insts = Vec::with_capacity(inst_ids.len() + 2);
            for id in inst_ids {
                let inst = hir.insts[id.0 as usize].clone();
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::LoadTypedArrayElem { ta, idx, kind, deopt }
                        if !loop_defs.contains(&ta) =>
                    {
                        let (dp, len) = *ta_hoisted.entry(ta).or_insert_with(|| {
                            let ppc = hir.blocks[preheader].bc_pc;
                            let g_deopt = crate::rules::inst_deopt_id(&hir.inst(ta).op).unwrap_or(0);
                            let dp_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                HirOp::LoadTaDataPtr { ta, deopt: g_deopt },
                            );
                            let len_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType::i32_range(0, i32::MAX),
                                HirOp::ArrOrTaLen(ta),
                            );
                            (dp_v, len_v)
                        });
                        // Emit `GuardBounds { idx, len, deopt }` right before the load (subsequent `walk_dom` eliminates it if `0 <= idx < len` is proved!)
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::LoadTaElemFast {
                            data_ptr: dp,
                            idx,
                            kind,
                        };
                        new_insts.push(id);
                    }
                    HirOp::StoreTypedArrayElem { ta, idx, val, kind, deopt }
                        if !loop_defs.contains(&ta) =>
                    {
                        let (dp, len) = *ta_hoisted.entry(ta).or_insert_with(|| {
                            let ppc = hir.blocks[preheader].bc_pc;
                            let g_deopt = crate::rules::inst_deopt_id(&hir.inst(ta).op).unwrap_or(0);
                            let dp_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                HirOp::LoadTaDataPtr { ta, deopt: g_deopt },
                            );
                            let len_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType::i32_range(0, i32::MAX),
                                HirOp::ArrOrTaLen(ta),
                            );
                            (dp_v, len_v)
                        });
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::StoreTaElemFast {
                            data_ptr: dp,
                            idx,
                            val,
                            kind,
                            deopt,
                        };
                        new_insts.push(id);
                    }
                    _ => new_insts.push(id),
                }
            }
            hir.blocks[lb].insts = new_insts;
        }
    }
}
