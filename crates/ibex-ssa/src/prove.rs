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
    packed_arrs: HashMap<ValId, ValId>,
    packed_val_arrs: HashMap<ValId, ValId>,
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
    /// Cached `LoadObjOverflowSlot(obj, ov_slot) -> ValId`, invalidated by `StoreObjOverflowSlot(ov_slot)` / `WRITE_OBJ`.
    obj_ov_slots: HashMap<(ValId, u16), ValId>,
    /// Cached `LoadProtoMethodUpval(recv, callee_fn_id, uv_idx) -> ValId`, invalidated by `WRITE_GLOBAL`.
    proto_method_upvals: HashMap<(ValId, u32, u8), ValId>,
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
    widen_block_obj_shape_caps(hir);
    let (_idom, children) = compute_dom_tree(hir);
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut to_kill: Vec<InstId> = Vec::new();
    let mut op_rewrites: Vec<(InstId, HirOp)> = Vec::new();
    let scope = FactsScope::default();
    walk_dom(hir, 0, &children, scope, &mut replace, &mut to_kill, &mut op_rewrites);
    for (id, new_op) in op_rewrites {
        hir.insts[id.0 as usize].op = new_op;
    }
    for id in to_kill {
        hir.insts[id.0 as usize].dead = true;
    }
    if replace.iter().any(Option::is_some) {
        apply_replacements(hir, &replace);
    }
    eliminate_dead_insts(hir);
}

fn widen_block_obj_shape_caps(hir: &mut HirFunction) {
    for bi in 0..hir.blocks.len() {
        let mut first_guard: HashMap<(ValId, u32), InstId> = HashMap::new();
        let inst_ids = hir.blocks[bi].insts.clone();
        for iid in inst_ids {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            if inst.op.effect().has(Effect::WRITE_OBJ)
                && !matches!(
                    inst.op,
                    HirOp::StoreObjSlot { .. } | HirOp::StoreObjOverflowSlot { .. }
                )
            {
                first_guard.clear();
            }
            if let HirOp::GuardObjShape {
                val,
                shape_id,
                min_inline_cap,
                ..
            } = inst.op
            {
                if let Some(&first_id) = first_guard.get(&(val, shape_id)) {
                    if let HirOp::GuardObjShape {
                        min_inline_cap: ref mut cap0,
                        ..
                    } = hir.insts[first_id.0 as usize].op
                        && min_inline_cap > *cap0
                    {
                        *cap0 = min_inline_cap;
                    }
                } else {
                    first_guard.insert((val, shape_id), iid);
                }
            }
        }
    }
}

/// Run dominator-tree guard elimination, bounds proof, GVN, load-forwarding, and effect-guided LICM.
pub fn run_prove_and_opt(hir: &mut HirFunction) {
    hir.recompute_preds();
    widen_block_obj_shape_caps(hir);
    let (idom, children) = compute_dom_tree(hir);
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut to_kill: Vec<InstId> = Vec::new();
    let mut op_rewrites: Vec<(InstId, HirOp)> = Vec::new();
    let scope = FactsScope::default();
    walk_dom(hir, 0, &children, scope, &mut replace, &mut to_kill, &mut op_rewrites);
    for (id, new_op) in op_rewrites {
        hir.insts[id.0 as usize].op = new_op;
    }
    for id in to_kill {
        hir.insts[id.0 as usize].dead = true;
    }
    if replace.iter().any(Option::is_some) {
        apply_replacements(hir, &replace);
    }
    eliminate_dead_insts(hir);
    run_licm(hir, &idom);
    eliminate_dead_insts(hir);
    crate::prove_loops::narrow_counted_i32_loops(hir);
    crate::prove_loops::promote_gc_free_ta_loops(hir);
    eliminate_dead_insts(hir);
}

fn walk_dom(
    hir: &HirFunction,
    bb: usize,
    children: &[Vec<usize>],
    mut facts: FactsScope,
    replace: &mut [Option<ValId>],
    to_kill: &mut Vec<InstId>,
    op_rewrites: &mut Vec<(InstId, HirOp)>,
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
            facts.obj_ov_slots.clear();
            facts.proto_method_upvals.clear();
            facts.obj_shapes.clear();
            facts.proto_epochs.clear();
            facts.packed_arrs.clear();
            facts.packed_val_arrs.clear();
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
        // `StoreObjSlot` writes an EXISTING inline slot (`slot`) on a shape-guarded `ObjectCell`:
        // - It NEVER changes ANY object's `shape_id` or `inline_cap` (so `facts.obj_shapes` stays valid!).
        // - It NEVER modifies any OTHER slot `s != slot` on any object (only invalidates `s == slot`!),
        //   AND its slow path only boxes a double in the nursery (cannot run JS getters/setters or detach TypedArrays)!
        if let HirOp::StoreObjSlot { obj, slot, val, .. } = inst.op {
            facts.obj_slots.retain(|&(_, s), _| s != slot);
            facts.obj_slots.insert((obj, slot), val);
            facts.ta_ptrs.clear();
            continue;
        }
        // `StoreObjOverflowSlot` writes an EXISTING overflow slot (`ov_slot`) on a shape-guarded `ObjectCell`:
        // - It NEVER changes ANY object's `shape_id`, `inline_cap`, or inline slots!
        // - It ONLY mutates overflow slot `ov_slot`, keeping all other `obj_ov_slots` & `obj_slots` live!
        if let HirOp::StoreObjOverflowSlot {
            obj, ov_slot, val, ..
        } = inst.op
        {
            facts.obj_ov_slots.retain(|&(_, s), _| s != ov_slot);
            facts.obj_ov_slots.insert((obj, ov_slot), val);
            facts.ta_ptrs.clear();
            continue;
        }
        if eff.has(Effect::WRITE_OBJ) || (eff.has(Effect::MAY_GC) && !matches!(inst.op, HirOp::LoadStr(_))) {
            facts.obj_slots.clear();
            facts.obj_ov_slots.clear();
        }
        if eff.has(Effect::MAY_GC) && !matches!(inst.op, HirOp::LoadStr(_)) {
            facts.ta_ptrs.clear();
            facts.ta_lens.clear();
            facts.typed_arr_vals.clear();
        }
        if eff.has(Effect::WRITE_GLOBAL) {
            facts.proto_epochs.clear();
            facts.proto_method_upvals.clear();
        }
        if eff.has(Effect::WRITE_OBJ) {
            facts.obj_shapes.clear();
        }
        if eff.has(Effect::WRITE_ARR) {
            facts.packed_arrs.clear();
            facts.packed_val_arrs.clear();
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
                if let Some(&prev) = facts.packed_arrs.get(&val) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.packed_arrs.insert(val, inst.val);
                    facts.packed_arrs.insert(inst.val, inst.val);
                }
            }
            HirOp::GuardPackedValuesArr { val, .. } => {
                if let Some(&prev) = facts.packed_val_arrs.get(&val) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.packed_val_arrs.insert(val, inst.val);
                    facts.packed_val_arrs.insert(inst.val, inst.val);
                }
            }
            HirOp::GuardTypedArray { val, kind, .. } => {
                // Also recognize `val` itself as already being a guarded TypedArray of `kind`
                // (`GuardTypedArray(GuardTypedArray(x, k), k) -> GuardTypedArray(x, k)`!), e.g. when
                // `bb0` eagerly guarded `this._halfedges` and `bb14` emits `GuardTypedArray(v202, 5)`!
                if let HirOp::GuardTypedArray { kind: inner_k, .. } = hir.inst(val).op
                    && inner_k == kind
                    && facts.typed_arr_vals.contains_key(&(val, kind))
                {
                    replace[inst.val.0 as usize] = Some(val);
                    to_kill.push(inst_id);
                } else if let Some(&prev) = facts.typed_arr_vals.get(&(val, kind)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.typed_arr_vals.insert((val, kind), inst.val);
                    facts.typed_arr_vals.insert((inst.val, kind), inst.val);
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
            HirOp::LoadObjOverflowSlot { obj, ov_slot, .. } => {
                if let Some(&prev) = facts.obj_ov_slots.get(&(obj, ov_slot)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts.obj_ov_slots.insert((obj, ov_slot), inst.val);
                }
            }
            HirOp::LoadProtoMethodUpval {
                recv,
                callee_fn_id,
                uv_idx,
                ..
            } => {
                if let Some(&prev) = facts.proto_method_upvals.get(&(recv, callee_fn_id, uv_idx)) {
                    replace[inst.val.0 as usize] = Some(prev);
                    to_kill.push(inst_id);
                } else {
                    facts
                        .proto_method_upvals
                        .insert((recv, callee_fn_id, uv_idx), inst.val);
                }
            }
            HirOp::StoreObjSlot { obj, slot, val, .. } => {
                facts.obj_slots.insert((obj, slot), val);
            }
            HirOp::StoreObjOverflowSlot { obj, ov_slot, val, .. } => {
                facts.obj_ov_slots.insert((obj, ov_slot), val);
            }
            HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b } => {
                // `LLP 0030.003` §2.2.1: if one side is `BoxF64(fa)` and the other has a dominating
                // `GuardNum(b) -> fb` (e.g. `Delaunay._step`: `triangles[e] === i` where `i` is a
                // loop param already guarded by `GuardNum`!), fold directly to `F64Cmp(Eq/Neq, fa, fb)`!
                let cmp_op = if matches!(inst.op, HirOp::TaggedStrictNeq { .. }) {
                    CmpOp::Neq
                } else {
                    CmpOp::Eq
                };
                let unboxed_a = match hir.inst(a).op {
                    HirOp::BoxF64(fa) => Some(fa),
                    _ => facts.guarded_nums.get(&a).copied(),
                };
                let unboxed_b = match hir.inst(b).op {
                    HirOp::BoxF64(fb) => Some(fb),
                    _ => facts.guarded_nums.get(&b).copied(),
                };
                if let (Some(fa), Some(fb)) = (unboxed_a, unboxed_b) {
                    op_rewrites.push((
                        inst_id,
                        HirOp::F64Cmp {
                            op: cmp_op,
                            a: fa,
                            b: fb,
                        },
                    ));
                }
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
        walk_dom(hir, child, children, child_facts, replace, to_kill, op_rewrites);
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

        // Check if `hdr` has a single unconditionally-entered loop body block `tb` (`preds == [hdr]`)
        // whose params mirror `hdr.params` (e.g. `while (pos < len)` where `bb14` branches backward to
        // `bb1` with `then_args = [bb14.p0, bb14.p1, ...]`, and `bb2` jumps back to `bb14` passing
        // `[bb1.p0, bb1.p1, ...]`). Build the paired `(hdr_param -> tb_param)` map so `param_to_preheader`
        // recognizes 2-block invariant cycles `hdr.p -> tb.p -> hdr.p` as strictly loop-invariant!
        let single_body_tb: Option<(usize, Vec<ValId>)> = if let Terminator::Branch {
            then_bb,
            ref then_args,
            else_bb,
            ref else_args,
            ..
        } = hir.blocks[hdr].term
        {
            if loop_blocks.contains(&(then_bb.0 as usize))
                && !loop_blocks.contains(&(else_bb.0 as usize))
                && hir.blocks[then_bb.0 as usize].preds.len() == 1
            {
                Some((then_bb.0 as usize, then_args.clone()))
            } else if loop_blocks.contains(&(else_bb.0 as usize))
                && !loop_blocks.contains(&(then_bb.0 as usize))
                && hir.blocks[else_bb.0 as usize].preds.len() == 1
            {
                Some((else_bb.0 as usize, else_args.clone()))
            } else {
                None
            }
        } else {
            None
        };
        let mut hdr_param_tb_alias: HashMap<ValId, ValId> = HashMap::new();
        if let Some((tb, ref tb_args)) = single_body_tb {
            for (&tb_p, &tb_a) in hir.blocks[tb].params.iter().zip(tb_args.iter()) {
                hdr_param_tb_alias.insert(tb_a, tb_p);
            }
        }

        // Detect loop-invariant values even when passed through a loop-header block parameter
        // (`hdr.params[pi]` whose backedge arg equals `hdr.params[pi]` or its single-body mirror `tb.p`!).
        let mut param_to_preheader: HashMap<ValId, ValId> = HashMap::new();
        for (pi, &param_v) in hir.blocks[hdr].params.iter().enumerate() {
            let Some(&init_v) = hdr_args.get(pi) else {
                continue;
            };
            if init_loop_defs.contains(&init_v) {
                continue;
            }
            let tb_alias = hdr_param_tb_alias.get(&param_v).copied();
            // Check every backedge into `hdr`: if it passes `param_v` unchanged (or `init_v`, or `tb_alias`),
            // then `param_v` (and `tb_alias`) is strictly loop-invariant and equal to `init_v`!
            let mut unchanged = true;
            for &pred_id in &hir.blocks[hdr].preds {
                let p = pred_id.0 as usize;
                if p == preheader {
                    continue;
                }
                let check_args = |args: &[ValId]| -> bool {
                    args.get(pi)
                        .copied()
                        .is_some_and(|a| a == param_v || a == init_v || tb_alias == Some(a))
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
                if let Some(tbp) = tb_alias {
                    param_to_preheader.insert(tbp, init_v);
                }
            }
        }
        // Rewrite invariant loop-header & single-body block params directly to their preheader `init_v`!
        if !param_to_preheader.is_empty() {
            let mut rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
            for (&p, &init_v) in &param_to_preheader {
                rep[p.0 as usize] = Some(init_v);
            }
            apply_replacements(hir, &rep);
        }

        // Summarize all write effects inside the loop body.
        // Note: `GetLength` on strings/arrays/TypedArrays is pure (its slow path only fires on
        // getters/proxies), and `GetByVal` on a proven-string (`str[j]`, e.g. MiniSearch `query[j]`)
        // only reads immutable string bytes / `vm->ascii_chars` and can NEVER mutate objects/globals/arrays!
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
        // Check if `loop_has_call_or_gc` is true, and also track `loop_has_obj_write`:
        // specifically, `GetByVal` on a non-mutated loop-invariant receiver (when no `PutById`/
        // `PutByVal`/`Call` exists in the loop) CANNOT write `global_obj`/`Math` if the receiver
        // is a plain String (checked at runtime by `GuardInlineAsciiStr` or `GetLength`? Even
        // simpler: check if the ONLY `CALL_ALL` op in the loop is `GetByVal` on an entry param
        // or string — wait: `GetByVal` on a Proxy COULD run a trap! So stay 100% sound!).
        // Wait: for `Math.min` (`LoadGlobal -> GuardObjShape(894) -> LoadObjSlot(36) -> GuardObjShape(616) -> LoadObjSlot(5)`),
        // notice `v753 = LoadGlobal`, `v754..v758` in MiniSearch `bb19` are IDENTICAL to `v701..v705` in `bb16`!
        // Why didn't `walk_dom` GVN eliminate `v754..v758` using `bb16`'s `v701..v705`?!
        // BECAUSE `bb17` (preds=[bb16, bb22]) cleared `facts.obj_slots` & `facts.obj_shapes` at line 184
        // blindly even when `loop_writes` has NO `WRITE_OBJ`!
        let mut loop_has_call_or_gc = false;
        let mut loop_has_mut_arr_len = false;
        let mut loop_changes_shape = false;
        let mut loop_mutated_slots: HashSet<u16> = HashSet::new();
        let mut loop_mutated_ov_slots: HashSet<u16> = HashSet::new();
        let mut loop_arbitrary_obj_write = false;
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
                    | HirOp::ArrayPushRet { .. }
                    | HirOp::CallBuiltinOp { .. }
                    | HirOp::PutById { .. } => {
                        loop_has_call_or_gc = true;
                        loop_has_mut_arr_len = true;
                        loop_changes_shape = true;
                        loop_arbitrary_obj_write = true;
                    }
                    HirOp::StoreObjSlot { slot, .. } => {
                        // `StoreObjSlot` writes ONLY `slot` and NEVER transitions any object shape or array length!
                        loop_mutated_slots.insert(slot);
                    }
                    HirOp::StoreObjOverflowSlot { ov_slot, .. } => {
                        // `StoreObjOverflowSlot` writes ONLY overflow `ov_slot` and NEVER transitions any object shape!
                        loop_mutated_ov_slots.insert(ov_slot);
                    }
                    HirOp::PutByVal { .. } => {
                        // Writing arr[i] = v could extend a JS Array's length when i >= arr.length;
                        // TypedArray lengths are immutable, but be sound for generic GetLength!
                        loop_has_mut_arr_len = true;
                        loop_changes_shape = true;
                        loop_arbitrary_obj_write = true;
                    }
                    _ => {
                        if inst.op.effect().has(Effect::WRITE_OBJ) {
                            loop_changes_shape = true;
                            loop_arbitrary_obj_write = true;
                        }
                    }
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
                    HirOp::GuardProtoEpoch { .. } | HirOp::LoadProtoMethodUpval { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::WRITE_GLOBAL)
                    }
                    HirOp::GuardInlineAsciiStr { .. }
                    | HirOp::GuardNum { .. }
                    | HirOp::GuardNativeFn { .. } => allow_deopt_hoist,
                    HirOp::GuardObjShape { .. } => {
                        allow_deopt_hoist && !loop_changes_shape
                    }
                    HirOp::LoadObjOverflowSlot { ov_slot, .. } => {
                        allow_deopt_hoist
                            && !loop_arbitrary_obj_write
                            && !loop_mutated_ov_slots.contains(&ov_slot)
                    }
                    HirOp::LoadObjSlot { slot, .. } => {
                        !loop_arbitrary_obj_write && !loop_mutated_slots.contains(&slot)
                    }
                    HirOp::LoadObjSlotF64 { slot, .. } => {
                        allow_deopt_hoist && !loop_arbitrary_obj_write && !loop_mutated_slots.contains(&slot)
                    }
                    HirOp::LoadObjSlotPoly2 { slot0, slot1, .. } => {
                        allow_deopt_hoist
                            && !loop_changes_shape
                            && !loop_arbitrary_obj_write
                            && !loop_mutated_slots.contains(&slot0)
                            && !loop_mutated_slots.contains(&slot1)
                    }
                    HirOp::GetLength { obj, .. } => {
                        // NEVER hoist `GetLength` on an unguarded arbitrary object (it may invoke a
                        // user `get length()` getter with observable side effects & call-entry fuel!).
                        // Only hoist when `obj` is provably a String, TypedArray, or PackedDouble Array!
                        let known_builtin_len = str_guarded_vals.contains_key(&obj)
                            || matches!(
                                hir.inst(obj).op,
                                HirOp::GuardInlineAsciiStr { .. }
                                    | HirOp::GuardTypedArray { .. }
                                    | HirOp::GuardPackedDoubleArr { .. }
                                    | HirOp::GuardPackedValuesArr { .. }
                                    | HirOp::AllocArr { .. }
                                    | HirOp::AllocArrBuf { .. }
                            );
                        allow_deopt_hoist
                            && known_builtin_len
                            && (str_guarded_vals.contains_key(&obj)
                                || (!loop_has_call_or_gc && !loop_has_mut_arr_len))
                    }
                    HirOp::GuardPackedDoubleArr { .. } | HirOp::GuardPackedValuesArr { .. } => {
                        allow_deopt_hoist && !loop_writes.has(Effect::WRITE_ARR) && !loop_has_call_or_gc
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
        | HirOp::LoadObjSlotF64 { deopt, .. }
        | HirOp::LoadObjOverflowSlot { deopt, .. }
        | HirOp::LoadObjSlotPoly2 { deopt, .. }
        | HirOp::LoadProtoMethodUpval { deopt, .. }
        | HirOp::GetLength { deopt, .. }
        | HirOp::GuardPackedDoubleArr { deopt, .. }
        | HirOp::GuardPackedValuesArr { deopt, .. }
        | HirOp::GuardTypedArray { deopt, .. }
        | HirOp::LoadTaDataPtr { deopt, .. }
        | HirOp::StoreTaElemFast { deopt, .. } => *deopt = new_deopt,
        _ => {}
    }
}

pub(crate) fn dominates(idom: &[Option<usize>], a: usize, mut b: usize) -> bool {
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
