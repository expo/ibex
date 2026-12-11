//! Declarative algebraic, NaN-box cancellation, constant-folding, and `i32` narrowing rules
//! (`LLP 0029` §4/§5 — every rule below corresponds 1-to-1 with a theorem in
//! `formal/IbexFormal/JitOpt.lean` and an SMT-LIB2 obligation in `formal/z3/jit_rules.smt2`).
//!
//! @ref LLP 0029#5-verification-along-the-way-honest-tcb--continuous-formalsymbolic-checks — declarative rewrite rules

use crate::hir::{BlockId, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId, ValueType};

/// Eliminate single-predecessor pass-through `BlockParam`s ONLY when `pred_i` strictly dominates
/// `bi` (guaranteed when `preds.len() == 1` and `pred_i != bi`), AND never clear a self-loop block!
fn simplify_single_pred_params(hir: &mut HirFunction) -> bool {
    hir.recompute_preds();
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut changed = false;
    for bi in 1..hir.blocks.len() {
        if hir.blocks[bi].preds.len() != 1 || hir.blocks[bi].params.is_empty() {
            continue;
        }
        let pred_i = hir.blocks[bi].preds[0].0 as usize;
        // `bb5` in `appendDelta` has `then_bb = bb1` with `then_backedge = true`, where `bb1` has
        // `preds = [bb5]` (a single predecessor, `bb5`!) — so `bb1` is the loop body dominated by `bb5`!
        // Clearing `bb1`'s params works ONLY if `bb1` is NOT a `then_backedge`/`else_backedge` target
        // (because `emit_backedge_fuel_check` spills `target_bb`'s params AND `bb1` has `bi < pred_i`,
        // meaning `bb1`'s instruction positions in linear-scan LIR are SMALLER than `bb5`'s `v16`/`v17`,
        // causing linear-scan `interval_end` for `v16`/`v17` to NOT cover `bb1` if `v16`/`v17` are not
        // in `bb1`'s params or if `bb1` is emitted before `bb5`!).
        // CRITICAL: Never eliminate params of `bi` if `pred_i > bi` (a backward edge)!
        if pred_i >= bi {
            continue;
        }
        let target_bb = BlockId(bi as u32);
        let args_opt: Option<Vec<ValId>> = match &hir.blocks[pred_i].term {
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
        };
        let Some(args) = args_opt else { continue };
        // Also never substitute a `BlockParam` that appears in `args` of a later block in the SAME pass!
        // Apply replacements immediately per-block so chained single-pred blocks see updated `args`!
        let mut local_rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
        for (&pv, &av) in hir.blocks[bi].params.iter().zip(args.iter()) {
            if av != pv {
                local_rep[pv.0 as usize] = Some(av);
                let p_inst = hir.val_to_inst[pv.0 as usize];
                hir.insts[p_inst.0 as usize].dead = true;
            }
        }
        hir.blocks[bi].params.clear();
        hir.blocks[bi].param_types.clear();
        if bi < hir.block_param_bc_regs.len() {
            hir.block_param_bc_regs[bi].clear();
        }
        match &mut hir.blocks[pred_i].term {
            Terminator::Jump { target, args, .. } if *target == target_bb => args.clear(),
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } => {
                if *then_bb == target_bb {
                    then_args.clear();
                }
                if *else_bb == target_bb {
                    else_args.clear();
                }
            }
            _ => {}
        }
        apply_replacements(hir, &local_rep);
        let _ = &mut replace;
        changed = true;
    }
    changed
}

/// Apply declarative SSA rewrite rules until fixpoint (bounded at 6 iterations).
///
/// Proved sound in `formal/IbexFormal/JitOpt.lean` & `formal/z3/jit_rules.smt2`:
/// 1. `GuardNum(BoxF64(x)) -> x` (IEEE-754 canonical NaN / `-0.0` preserving: `BoxF64` produces `< FIRST_TAG_BITS`)
/// 2. `F64ToI32(I32ToF64(x)) -> x` (every `i32` embeds losslessly in `f64` and round-trips through `ToInt32`)
/// 3. `I32Bin(BitOr, x, ConstI32(0)) -> x` (`x | 0 == x` on `i32`)
/// 4. `I32Bin(BitXor, x, ConstI32(0)) -> x` (`x ^ 0 == x` on `i32`)
/// 5. `I32Bin(BitAnd, x, ConstI32(-1)) -> x` (`x & -1 == x` on `i32`)
/// 6. `I32Bin(Add, x, ConstI32(0)) -> x` (`x + 0 == x` on `i32`)
/// 7. `I32Bin(Mul, x, ConstI32(1)) -> x` (`Math.imul(x, 1) == x` on `i32`)
/// 8. `I32Bin(Mul, _, ConstI32(0)) -> ConstI32(0)` (`Math.imul(x, 0) == 0` on `i32`)
/// 9. `I32Bin(op, ConstI32(a), ConstI32(b)) -> ConstI32(eval_i32(op, a, b))`
/// 10. `F64Bin(op, ConstF64(a), ConstF64(b)) -> ConstF64(eval_f64(op, a, b))`
/// 11. `F64ToI32(ConstF64(a)) -> ConstI32(js_to_i32_exact(a))`
/// 12. `I32ToF64(ConstI32(a)) -> ConstF64((a as f64).to_bits())`
/// 13. `F64Neg(F64Neg(x)) -> x` (IEEE-754 bit-exact involution, including `-0.0` and NaN)
/// 14. `ToTruthy(BoxBool(b)) -> b` (`ETAG_BOOL | b` truthiness equals `b`)
/// 15. Cross-block phi unboxing: if all incoming arguments to a `BlockParam` are `BoxF64(v_k)` (or `BoxF64`/`BlockParam` self-loop),
///     promote the `BlockParam` directly to `Repr::F64` (eliminating per-iteration box/unbox across loops!).
// Eliminate ANY `BlockParam` across ANY merge block (not just single-predecessor!) whose incoming
// arguments on all predecessor edges are identical to a single dominating value `v` (ignoring
// self-references `arg == param_v` on loop backedges!).
//
// This is the classic Braun-et-al. trivial-phi elimination: collapses invariant pass-through phis
// across nested `if/else` diamonds inside loops (e.g. Delaunator `_step` and `_legalize`, where
// `triangles`, `halfedges`, `points`, `pow` previously copied through 14 block params per merge,
// preventing LICM & `promote_gc_free_ta_loops` from seeing they were loop-invariant!).
fn simplify_trivial_block_params(hir: &mut HirFunction) -> bool {
    hir.recompute_preds();
    let (idom, _) = crate::prove::compute_dom_tree(hir);
    let nvals = hir.val_to_inst.len();
    // Map each ValId -> defining block index.
    let mut def_bb: Vec<Option<usize>> = vec![None; nvals];
    for (bi, b) in hir.blocks.iter().enumerate() {
        for &p in &b.params {
            def_bb[p.0 as usize] = Some(bi);
        }
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if !inst.dead {
                def_bb[inst.val.0 as usize] = Some(bi);
            }
        }
    }
    let strictly_dom = |a: usize, mut b: usize| -> bool {
        if a == b {
            return false;
        }
        loop {
            match idom[b] {
                Some(p) if p == a => return true,
                Some(p) if p != b => b = p,
                _ => return false,
            }
        }
    };
    let mut changed = false;
    // Track which blocks are branch-backedge targets (we still rewrite uses of trivial params to `v`,
    // just don't delete the param slot on branch-backedge targets unless `eliminate_dead_insts` allows it).
    let mut is_branch_backedge_target = vec![false; hir.blocks.len()];
    for b in &hir.blocks {
        if let Terminator::Branch {
            then_bb,
            else_bb,
            then_backedge,
            else_backedge,
            ..
        } = b.term
        {
            if then_backedge {
                is_branch_backedge_target[then_bb.0 as usize] = true;
            }
            if else_backedge {
                is_branch_backedge_target[else_bb.0 as usize] = true;
            }
        }
    }
    for bi in 1..hir.blocks.len() {
        if hir.blocks[bi].params.is_empty() || idom[bi].is_none() {
            continue;
        }
        let target_bb = BlockId(bi as u32);
        let nparams = hir.blocks[bi].params.len();
        let mut unique: Vec<Option<ValId>> = vec![None; nparams];
        let mut valid: Vec<bool> = vec![true; nparams];
        let mut saw_edge = false;
        for b in &hir.blocks {
            let mut visit_args = |args: &[ValId]| {
                saw_edge = true;
                for (pi, &a) in args.iter().enumerate() {
                    if !valid[pi] {
                        continue;
                    }
                    let pv = hir.blocks[bi].params[pi];
                    if a == pv {
                        continue; // self-loop!
                    }
                    match unique[pi] {
                        None => unique[pi] = Some(a),
                        Some(prev) if prev == a => {}
                        Some(_) => valid[pi] = false,
                    }
                }
            };
            match &b.term {
                Terminator::Jump { target, args, .. } if *target == target_bb => visit_args(args),
                Terminator::Branch {
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                    ..
                } => {
                    if *then_bb == target_bb {
                        visit_args(then_args);
                    }
                    if *else_bb == target_bb {
                        visit_args(else_args);
                    }
                }
                _ => {}
            }
        }
        if !saw_edge {
            continue;
        }
        let mut local_rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
        let mut any_rep = false;
        for pi in 0..nparams {
            if valid[pi]
                && let Some(u) = unique[pi]
                && let Some(db) = def_bb[u.0 as usize]
                && strictly_dom(db, bi)
            {
                let pv = hir.blocks[bi].params[pi];
                // Never eliminate if `db > bi` on a backward-positioned loop body (LIR linear-scan order safety).
                if db < bi && !is_branch_backedge_target[bi] {
                    local_rep[pv.0 as usize] = Some(u);
                    any_rep = true;
                }
            }
        }
        if any_rep {
            apply_replacements(hir, &local_rep);
            changed = true;
        }
    }
    changed
}

pub fn run_rules(hir: &mut HirFunction) {
    for _pass in 0..6 {
        let mut changed = false;
        changed |= simplify_single_pred_params(hir);
        changed |= simplify_trivial_block_params(hir);
        changed |= unbox_f64_block_params(hir);
        changed |= unbox_f64_phi_cycles(hir);
        changed |= unbox_i32_block_params(hir);
        let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];

        for idx in 0..hir.insts.len() {
            if hir.insts[idx].dead {
                continue;
            }
            let op = hir.insts[idx].op.clone();
            let val = hir.insts[idx].val;
            match op {
                HirOp::TaggedAdd { a, b, deopt } => {
                    // When BOTH operands are `BoxF64(fa)` / `BoxF64(fb)`, `TaggedAdd` is provably
                    // pure IEEE-754 f64 addition (`BoxF64(F64Bin(Add, fa, fb))`) — zero GC, zero
                    // slow path, unlocks loop-accumulator unboxing & LICM!
                    if let (HirOp::BoxF64(fa), HirOp::BoxF64(fb)) =
                        (hir.inst(a).op.clone(), hir.inst(b).op.clone())
                    {
                        let bc_pc = hir.insts[idx].bc_pc;
                        let sum_id = crate::hir::InstId(hir.insts.len() as u32);
                        let sum_v = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(sum_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: sum_id,
                            val: sum_v,
                            ty: ValueType::UNBOXED_F64,
                            op: HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb },
                            bc_pc,
                            dead: false,
                        });
                        let target_iid = crate::hir::InstId(idx as u32);
                        for bl in &mut hir.blocks {
                            if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                bl.insts.insert(pos, sum_id);
                                break;
                            }
                        }
                        hir.insts[idx].op = HirOp::BoxF64(sum_v);
                        hir.insts[idx].ty = ValueType::TAGGED_NUMBER;
                        changed = true;
                    } else if let HirOp::BoxF64(fb) = hir.inst(b).op
                        && !hir.val_ty(a).is_known_string()
                    {
                        // One operand is ALREADY a known `BoxF64(fb)` (e.g. `s += c.step()` after
                        // inlining `c.step()` which returns `BoxF64(...)`!): speculate numeric `a`
                        // via `GuardNum(a) + F64Bin(Add)` so `s` unboxes across the entire loop!
                        let bc_pc = hir.insts[idx].bc_pc;
                        let ga_id = crate::hir::InstId(hir.insts.len() as u32);
                        let ga_v = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(ga_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: ga_id,
                            val: ga_v,
                            ty: ValueType::UNBOXED_F64,
                            op: HirOp::GuardNum { val: a, deopt },
                            bc_pc,
                            dead: false,
                        });
                        let sum_id = crate::hir::InstId(hir.insts.len() as u32);
                        let sum_v = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(sum_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: sum_id,
                            val: sum_v,
                            ty: ValueType::UNBOXED_F64,
                            op: HirOp::F64Bin { op: NumBinOp::Add, a: ga_v, b: fb },
                            bc_pc,
                            dead: false,
                        });
                        let target_iid = crate::hir::InstId(idx as u32);
                        for bl in &mut hir.blocks {
                            if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                bl.insts.insert(pos, sum_id);
                                bl.insts.insert(pos, ga_id);
                                break;
                            }
                        }
                        hir.insts[idx].op = HirOp::BoxF64(sum_v);
                        hir.insts[idx].ty = ValueType::TAGGED_NUMBER;
                        changed = true;
                    } else if let HirOp::BlockParam { block: pbb, idx: ppi } = hir.inst(b).op
                        && hir.blocks[pbb.0 as usize].preds.len() == 1
                        && !hir.val_ty(a).is_known_string()
                    {
                        // Also catch single-predecessor `post_bb` return param (`bb9 params=[(57)]`
                        // fed by `bb10: Jump bb9 [BoxF64(v65)]`!) so `s += c.inc(1)` unboxes!
                        let pred = hir.blocks[pbb.0 as usize].preds[0].0 as usize;
                        let incoming = match &hir.blocks[pred].term {
                            Terminator::Jump { target, args, .. } if *target == pbb => {
                                args.get(ppi as usize).copied()
                            }
                            Terminator::Branch { then_bb, then_args, else_bb, else_args, .. } => {
                                if *then_bb == pbb && *else_bb != pbb {
                                    then_args.get(ppi as usize).copied()
                                } else if *else_bb == pbb && *then_bb != pbb {
                                    else_args.get(ppi as usize).copied()
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(inc_v) = incoming
                            && matches!(hir.inst(inc_v).op, HirOp::BoxF64(_))
                        {
                            let bc_pc = hir.insts[idx].bc_pc;
                            let ga_id = crate::hir::InstId(hir.insts.len() as u32);
                            let ga_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(ga_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: ga_id,
                                val: ga_v,
                                ty: ValueType::UNBOXED_F64,
                                op: HirOp::GuardNum { val: a, deopt },
                                bc_pc,
                                dead: false,
                            });
                            let gb_id = crate::hir::InstId(hir.insts.len() as u32);
                            let gb_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(gb_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: gb_id,
                                val: gb_v,
                                ty: ValueType::UNBOXED_F64,
                                op: HirOp::GuardNum { val: b, deopt },
                                bc_pc,
                                dead: false,
                            });
                            let sum_id = crate::hir::InstId(hir.insts.len() as u32);
                            let sum_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(sum_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: sum_id,
                                val: sum_v,
                                ty: ValueType::UNBOXED_F64,
                                op: HirOp::F64Bin { op: NumBinOp::Add, a: ga_v, b: gb_v },
                                bc_pc,
                                dead: false,
                            });
                            let target_iid = crate::hir::InstId(idx as u32);
                            for bl in &mut hir.blocks {
                                if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                    bl.insts.insert(pos, sum_id);
                                    bl.insts.insert(pos, gb_id);
                                    bl.insts.insert(pos, ga_id);
                                    break;
                                }
                            }
                            hir.insts[idx].op = HirOp::BoxF64(sum_v);
                            hir.insts[idx].ty = ValueType::TAGGED_NUMBER;
                            changed = true;
                        }
                    }
                }
                HirOp::GuardNum { val: inner, deopt } => {
                    match hir.inst(inner).op {
                        HirOp::BoxF64(x) => {
                            replace[val.0 as usize] = Some(x);
                            hir.insts[idx].dead = true;
                            changed = true;
                        }
                        HirOp::LoadObjSlot { obj, slot } => {
                            // Fuse `GuardNum(LoadObjSlot(obj, slot))` -> `LoadObjSlotF64(obj, slot, deopt)`
                            // ONLY when both are in the same block with no intervening `WRITE_OBJ`!
                            let src_iid = hir.val_to_inst[inner.0 as usize];
                            let cur_iid = crate::hir::InstId(idx as u32);
                            let safe_fuse = hir.blocks.iter().any(|b| {
                                if let (Some(p1), Some(p2)) = (
                                    b.insts.iter().position(|&id| id == src_iid),
                                    b.insts.iter().position(|&id| id == cur_iid),
                                ) && p1 < p2
                                {
                                    b.insts[p1 + 1..p2].iter().all(|&mid| {
                                        let m = &hir.insts[mid.0 as usize];
                                        m.dead || !m.op.effect().has(crate::hir::Effect::WRITE_OBJ)
                                    })
                                } else {
                                    false
                                }
                            });
                            if safe_fuse {
                                hir.insts[idx].op = HirOp::LoadObjSlotF64 { obj, slot, deopt };
                                changed = true;
                            }
                        }
                        _ => {}
                    }
                }
                HirOp::F64ToI32(inner) => match hir.inst(inner).op {
                    HirOp::I32ToF64(x) => {
                        replace[val.0 as usize] = Some(x);
                        changed = true;
                    }
                    HirOp::ConstF64(bits) => {
                        let iv = js_to_i32_const(f64::from_bits(bits));
                        hir.insts[idx].op = HirOp::ConstI32(iv);
                        hir.insts[idx].ty = ValueType::i32_range(iv, iv);
                        changed = true;
                    }
                    _ => {}
                },
                HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b } => {
                    let is_neq = matches!(op, HirOp::TaggedStrictNeq { .. });
                    if let (HirOp::BoxF64(fa), HirOp::BoxF64(fb)) =
                        (hir.inst(a).op.clone(), hir.inst(b).op.clone())
                    {
                        // If both `fa` and `fb` are `I32ToF64(ia)` / `ConstF64(exact i32)`, emit
                        // a 2-byte `I32Cmp` instead of 100 bytes of `TaggedStrictEq` + `SlowStrictEq`!
                        let as_i32 = |v: ValId| -> Option<ValId> {
                            match hir.inst(v).op {
                                HirOp::I32ToF64(iv) => Some(iv),
                                _ => None,
                            }
                        };
                        let const_exact_i32 = |v: ValId| -> Option<i32> {
                            if let HirOp::ConstF64(bits) = hir.inst(v).op {
                                let d = f64::from_bits(bits);
                                let i = d as i32;
                                if d.is_finite() && (i as f64) == d && bits != (1u64 << 63) {
                                    return Some(i);
                                }
                            }
                            None
                        };
                        let cmp_op = if is_neq {
                            crate::hir::CmpOp::Neq
                        } else {
                            crate::hir::CmpOp::Eq
                        };
                        if let (Some(ia), Some(ib)) = (as_i32(fa), as_i32(fb)) {
                            hir.insts[idx].op = HirOp::I32Cmp {
                                op: cmp_op,
                                a: ia,
                                b: ib,
                            };
                            changed = true;
                        } else if let (Some(ia), Some(ci)) = (as_i32(fa), const_exact_i32(fb)) {
                            let bc_pc = hir.insts[idx].bc_pc;
                            let cid = crate::hir::InstId(hir.insts.len() as u32);
                            let cv = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(cid);
                            hir.insts.push(crate::hir::HirInst {
                                id: cid,
                                val: cv,
                                ty: ValueType::i32_range(ci, ci),
                                op: HirOp::ConstI32(ci),
                                bc_pc,
                                dead: false,
                            });
                            let target_iid = crate::hir::InstId(idx as u32);
                            for bl in &mut hir.blocks {
                                if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                    bl.insts.insert(pos, cid);
                                    break;
                                }
                            }
                            hir.insts[idx].op = HirOp::I32Cmp {
                                op: cmp_op,
                                a: ia,
                                b: cv,
                            };
                            changed = true;
                        } else if let (Some(ci), Some(ib)) = (const_exact_i32(fa), as_i32(fb)) {
                            let bc_pc = hir.insts[idx].bc_pc;
                            let cid = crate::hir::InstId(hir.insts.len() as u32);
                            let cv = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(cid);
                            hir.insts.push(crate::hir::HirInst {
                                id: cid,
                                val: cv,
                                ty: ValueType::i32_range(ci, ci),
                                op: HirOp::ConstI32(ci),
                                bc_pc,
                                dead: false,
                            });
                            let target_iid = crate::hir::InstId(idx as u32);
                            for bl in &mut hir.blocks {
                                if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                    bl.insts.insert(pos, cid);
                                    break;
                                }
                            }
                            hir.insts[idx].op = HirOp::I32Cmp {
                                op: cmp_op,
                                a: cv,
                                b: ib,
                            };
                            changed = true;
                        } else {
                            // General boxed-f64 strict equality -> `F64Cmp(Eq/Ne, fa, fb)`!
                            hir.insts[idx].op = HirOp::F64Cmp {
                                op: cmp_op,
                                a: fa,
                                b: fb,
                            };
                            changed = true;
                        }
                    }
                }
                HirOp::GetByVal { obj, key, deopt } => {
                    // Fold `GetByVal(GuardTypedArray(kind), BoxF64(f))` -> `BoxF64(LoadTypedArrayElem(obj, F64ToI32(f), kind))`!
                    // Unlocks GC-free `LoadTaDataPtr` + `LoadTaElemFast` + `F64Cmp` in `CachedKeyDecoder.find`
                    // (where `record.bytes` enters the inner byte loop via a block param simplified to `GuardTypedArray`!).
                    if let HirOp::GuardTypedArray { kind, .. } = hir.inst(obj).op {
                        let idx_f64 = match hir.inst(key).op {
                            HirOp::BoxF64(inner) => Some(inner),
                            _ => None,
                        };
                        if let Some(fv) = idx_f64 {
                            let bc_pc = hir.insts[idx].bc_pc;
                            let i_iid = crate::hir::InstId(hir.insts.len() as u32);
                            let i_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(i_iid);
                            hir.insts.push(crate::hir::HirInst {
                                id: i_iid,
                                val: i_v,
                                ty: ValueType::UNBOXED_I32,
                                op: HirOp::F64ToI32(fv),
                                bc_pc,
                                dead: false,
                            });
                            let ld_iid = crate::hir::InstId(hir.insts.len() as u32);
                            let ld_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(ld_iid);
                            hir.insts.push(crate::hir::HirInst {
                                id: ld_iid,
                                val: ld_v,
                                ty: ValueType::UNBOXED_F64,
                                op: HirOp::LoadTypedArrayElem {
                                    ta: obj,
                                    idx: i_v,
                                    kind,
                                    deopt,
                                },
                                bc_pc,
                                dead: false,
                            });
                            let target_iid = crate::hir::InstId(idx as u32);
                            for bl in &mut hir.blocks {
                                if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                    bl.insts.insert(pos, ld_iid);
                                    bl.insts.insert(pos, i_iid);
                                    break;
                                }
                            }
                            hir.insts[idx].op = HirOp::BoxF64(ld_v);
                            hir.insts[idx].ty = ValueType::TAGGED_NUMBER;
                            changed = true;
                        }
                    }
                }
                HirOp::GetLength { obj, .. } => {
                    // `GetLength` on a `GuardTypedArray` (or `GuardPackedDoubleArr`) is a pure
                    // `I32ToF64(ArrOrTaLen(obj))` — zero `MAY_GC` / `CALL_ALL`!
                    if matches!(
                        hir.inst(obj).op,
                        HirOp::GuardTypedArray { .. }
                            | HirOp::GuardPackedDoubleArr { .. }
                            | HirOp::GuardPackedValuesArr { .. }
                    ) {
                        let bc_pc = hir.insts[idx].bc_pc;
                        let len_iid = crate::hir::InstId(hir.insts.len() as u32);
                        let len_v = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(len_iid);
                        hir.insts.push(crate::hir::HirInst {
                            id: len_iid,
                            val: len_v,
                            ty: ValueType::i32_range(0, i32::MAX),
                            op: HirOp::ArrOrTaLen(obj),
                            bc_pc,
                            dead: false,
                        });
                        let f_iid = crate::hir::InstId(hir.insts.len() as u32);
                        let f_v = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(f_iid);
                        hir.insts.push(crate::hir::HirInst {
                            id: f_iid,
                            val: f_v,
                            ty: ValueType::UNBOXED_F64,
                            op: HirOp::I32ToF64(len_v),
                            bc_pc,
                            dead: false,
                        });
                        let target_iid = crate::hir::InstId(idx as u32);
                        for bl in &mut hir.blocks {
                            if let Some(pos) = bl.insts.iter().position(|&id| id == target_iid) {
                                bl.insts.insert(pos, f_iid);
                                bl.insts.insert(pos, len_iid);
                                break;
                            }
                        }
                        hir.insts[idx].op = HirOp::BoxF64(f_v);
                        hir.insts[idx].ty = ValueType::TAGGED_NUMBER;
                        changed = true;
                    }
                }
                HirOp::I32ToF64(inner) => {
                    if let HirOp::ConstI32(iv) = hir.inst(inner).op {
                        hir.insts[idx].op = HirOp::ConstF64((iv as f64).to_bits());
                        hir.insts[idx].ty = ValueType::UNBOXED_F64;
                        changed = true;
                    }
                }
                HirOp::F64Neg(inner) => match hir.inst(inner).op {
                    HirOp::F64Neg(x) => {
                        replace[val.0 as usize] = Some(x);
                        changed = true;
                    }
                    HirOp::ConstF64(bits) => {
                        hir.insts[idx].op = HirOp::ConstF64((-f64::from_bits(bits)).to_bits());
                        changed = true;
                    }
                    _ => {}
                },
                HirOp::ToTruthy(inner) => {
                    if let HirOp::BoxBool(b) = hir.inst(inner).op {
                        replace[val.0 as usize] = Some(b);
                        changed = true;
                    }
                }
                HirOp::I32Bin { op: iop, a, b } => {
                    let ca = const_i32(hir, a);
                    let cb = const_i32(hir, b);
                    if let (Some(va), Some(vb)) = (ca, cb) {
                        let r = eval_i32(iop, va, vb);
                        hir.insts[idx].op = HirOp::ConstI32(r);
                        hir.insts[idx].ty = ValueType::i32_range(r, r);
                        changed = true;
                    } else if let Some(vb) = cb {
                        match (iop, vb) {
                            (IntBinOp::BitOr | IntBinOp::BitXor | IntBinOp::Add | IntBinOp::Sub | IntBinOp::Shl | IntBinOp::Shr, 0) => {
                                replace[val.0 as usize] = Some(a);
                                changed = true;
                            }
                            (IntBinOp::BitAnd, -1) | (IntBinOp::Mul, 1) => {
                                replace[val.0 as usize] = Some(a);
                                changed = true;
                            }
                            (IntBinOp::BitAnd | IntBinOp::Mul, 0) => {
                                hir.insts[idx].op = HirOp::ConstI32(0);
                                hir.insts[idx].ty = ValueType::i32_range(0, 0);
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                }
                HirOp::F64Bin { op: fop, a, b } => {
                    if let (HirOp::ConstF64(ba), HirOp::ConstF64(bb)) = (hir.inst(a).op.clone(), hir.inst(b).op.clone()) {
                        let da = f64::from_bits(ba);
                        let db = f64::from_bits(bb);
                        let dr = match fop {
                            NumBinOp::Add => da + db,
                            NumBinOp::Sub => da - db,
                            NumBinOp::Mul => da * db,
                            NumBinOp::Div => da / db,
                            NumBinOp::Mod => da % db,
                        };
                        let out_bits = if dr.is_nan() {
                            crate::abi::VAL_CANONICAL_NAN
                        } else {
                            dr.to_bits()
                        };
                        hir.insts[idx].op = HirOp::ConstF64(out_bits);
                        changed = true;
                    } else if fop == NumBinOp::Sub
                        && matches!(hir.inst(b).op, HirOp::ConstF64(0))
                        && matches!(hir.inst(a).op, HirOp::I32ToF64(_))
                    {
                        // `I32ToF64(x) - +0.0 === I32ToF64(x)` (IEEE-754 exact because `I32ToF64` NEVER
                        // produces `-0.0` or `NaN`! Eliminates redundant `subsd` in MiniSearch `+different`!).
                        replace[val.0 as usize] = Some(a);
                        changed = true;
                    }
                }
                _ => {}
            }
        }

        if replace.iter().any(Option::is_some) {
            apply_replacements(hir, &replace);
        }
        // Unwrap `BoxF64(x)` / `I32ToF64(x)` inside `DeoptState` maps AND `Terminator::Return(v)`!
        // Both `emit_all_deopt_stubs` and `Terminator::Return` call `materialize_val_to_scr0`
        // lazily at exit/deopt, eliminating dead `BoxF64`/`I32ToF64` from hot loop headers!
        for b in &mut hir.blocks {
            if let Terminator::Return(ref mut v) = b.term {
                for _ in 0..4 {
                    let iid = hir.val_to_inst[v.0 as usize];
                    match hir.insts[iid.0 as usize].op {
                        HirOp::BoxF64(inner) | HirOp::I32ToF64(inner) | HirOp::BoxBool(inner) => {
                            *v = inner;
                            changed = true;
                        }
                        _ => break,
                    }
                }
            }
        }
        for d in &mut hir.deopts {
            for (_, v) in &mut d.reg_map {
                let mut cur = *v;
                for _ in 0..4 {
                    let iid = hir.val_to_inst[cur.0 as usize];
                    match hir.insts[iid.0 as usize].op {
                        HirOp::BoxF64(inner) | HirOp::I32ToF64(inner) | HirOp::BoxBool(inner) => {
                            cur = inner;
                            changed = true;
                        }
                        _ => break,
                    }
                }
                *v = cur;
            }
        }
        changed |= eliminate_dead_insts(hir);
        if !changed {
            break;
        }
    }
}

/// Promote `BlockParam`s whose incoming values are all `BoxF64(f)` (or the param itself) directly to `Repr::F64`.
fn unbox_f64_block_params(hir: &mut HirFunction) -> bool {
    let mut changed = false;
    for bi in 1..hir.blocks.len() {
        let num_params = hir.blocks[bi].params.len();
        for pi in 0..num_params {
            let pval = hir.blocks[bi].params[pi];
            if hir.blocks[bi].param_types[pi].repr != Repr::Tagged {
                continue;
            }
            if !all_incoming_are_boxed_f64(hir, BlockId(bi as u32), pi, pval) {
                continue;
            }
            // Promote whenever at least one `GuardNum(pval)` exists OR `pval` feeds another
            // `BlockParam` that has a `GuardNum` use (e.g. MiniSearch `bb22` diamond merge
            // feeding `bb17` loop header `minDistance`!).
            if !has_guard_num_use(hir, pval) && !feeds_guard_num_param(hir, pval) {
                continue;
            }
            // Promote parameter to `Repr::F64`, unwrap incoming `BoxF64` args, and insert a single
            // `BoxF64(pval)` at the start of `bi` for remaining tagged uses (which `GuardNum(BoxF64(pval)) -> pval` cancels!).
            hir.blocks[bi].param_types[pi] = ValueType::UNBOXED_F64;
            let p_inst_id = hir.val_to_inst[pval.0 as usize];
            hir.insts[p_inst_id.0 as usize].ty = ValueType::UNBOXED_F64;
            let bc_pc = hir.blocks[bi].bc_pc;

            // Unwrap incoming branch/jump args on every predecessor edge targeting `bi`.
            let target_bb = BlockId(bi as u32);
            for pred_i in 0..hir.blocks.len() {
                match &mut hir.blocks[pred_i].term {
                    Terminator::Jump { target, args, .. } if *target == target_bb => {
                        let a = args[pi];
                        if a != pval {
                            let inst_id = hir.val_to_inst[a.0 as usize];
                            if let HirOp::BoxF64(inner) = hir.insts[inst_id.0 as usize].op {
                                args[pi] = inner;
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
                        if *then_bb == target_bb {
                            let a = then_args[pi];
                            if a != pval {
                                let inst_id = hir.val_to_inst[a.0 as usize];
                                if let HirOp::BoxF64(inner) = hir.insts[inst_id.0 as usize].op {
                                    then_args[pi] = inner;
                                }
                            }
                        }
                        if *else_bb == target_bb {
                            let a = else_args[pi];
                            if a != pval {
                                let inst_id = hir.val_to_inst[a.0 as usize];
                                if let HirOp::BoxF64(inner) = hir.insts[inst_id.0 as usize].op {
                                    else_args[pi] = inner;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            // Emit `boxed = BoxF64(pval)` at head of block `bi`, and rewrite all old uses of `pval` to `boxed`.
            let box_inst_id = crate::hir::InstId(hir.insts.len() as u32);
            let box_val = ValId(hir.val_to_inst.len() as u32);
            hir.val_to_inst.push(box_inst_id);
            hir.insts.push(crate::hir::HirInst {
                id: box_inst_id,
                val: box_val,
                ty: ValueType::TAGGED_NUMBER,
                op: HirOp::BoxF64(pval),
                bc_pc,
                dead: false,
            });
            for ii in 0..hir.insts.len() {
                if ii == box_inst_id.0 as usize {
                    continue;
                }
                hir.insts[ii].op.rewrite_uses(|u| {
                    if *u == pval {
                        *u = box_val;
                    }
                });
            }
            for b in &mut hir.blocks {
                match &mut b.term {
                    Terminator::Return(v) => {
                        if *v == pval {
                            *v = box_val;
                        }
                    }
                    Terminator::Jump { target, args, .. } => {
                        for (idx, a) in args.iter_mut().enumerate() {
                            if *a == pval && !(*target == target_bb && idx == pi) {
                                *a = box_val;
                            }
                        }
                    }
                    Terminator::Branch {
                        cond,
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        if *cond == pval {
                            *cond = box_val;
                        }
                        for (idx, a) in then_args.iter_mut().enumerate() {
                            if *a == pval && !(*then_bb == target_bb && idx == pi) {
                                *a = box_val;
                            }
                        }
                        for (idx, a) in else_args.iter_mut().enumerate() {
                            if *a == pval && !(*else_bb == target_bb && idx == pi) {
                                *a = box_val;
                            }
                        }
                    }
                    Terminator::Deopt { .. } => {}
                }
            }
            // Note: do NOT rewrite `hir.deopts` to `box_val` — keep `pval` directly (deopt materializes F64 lazily)!
            hir.blocks[bi].insts.insert(0, box_inst_id);
            changed = true;
        }
    }
    changed
}

/// Promote `Repr::F64` `BlockParam`s whose incoming values are all `I32ToF64(i)` (or self) directly to `Repr::I32`
/// (critical for `mixHash` hash accumulator `h = Math.imul(h ^ c, 16777619) | 0`!).
fn unbox_i32_block_params(hir: &mut HirFunction) -> bool {
    let mut changed = false;
    for bi in 1..hir.blocks.len() {
        let num_params = hir.blocks[bi].params.len();
        for pi in 0..num_params {
            let pval = hir.blocks[bi].params[pi];
            if hir.blocks[bi].param_types[pi].repr != Repr::F64 {
                continue;
            }
            if !all_incoming_are_i32_to_f64(hir, BlockId(bi as u32), pi, pval) {
                continue;
            }
            if !has_f64_to_i32_use(hir, pval) {
                continue;
            }
            hir.blocks[bi].param_types[pi] = ValueType::UNBOXED_I32;
            let p_inst_id = hir.val_to_inst[pval.0 as usize];
            hir.insts[p_inst_id.0 as usize].ty = ValueType::UNBOXED_I32;
            let bc_pc = hir.blocks[bi].bc_pc;
            let target_bb = BlockId(bi as u32);
            for pred_i in 0..hir.blocks.len() {
                // Helper: unwrap `I32ToF64(inner)` or materialize `ConstI32(k)` in `pred_i` for exact-i32 `ConstF64`!
                let unwrap_i32_arg = |hir: &mut HirFunction, a: ValId| -> ValId {
                    if a == pval {
                        return a;
                    }
                    let inst_id = hir.val_to_inst[a.0 as usize];
                    match hir.insts[inst_id.0 as usize].op {
                        HirOp::I32ToF64(inner) => inner,
                        HirOp::ConstF64(bits) => {
                            let k = exact_i32_from_f64_bits(bits).unwrap();
                            let ppc = hir.blocks[pred_i].bc_pc;
                            hir.emit(BlockId(pred_i as u32), ppc, ValueType::i32_range(k, k), HirOp::ConstI32(k))
                        }
                        _ => a,
                    }
                };
                match hir.blocks[pred_i].term.clone() {
                    Terminator::Jump { target, mut args, is_backedge } if target == target_bb => {
                        args[pi] = unwrap_i32_arg(hir, args[pi]);
                        hir.blocks[pred_i].term = Terminator::Jump { target, args, is_backedge };
                    }
                    Terminator::Branch {
                        cond,
                        then_bb,
                        mut then_args,
                        else_bb,
                        mut else_args,
                        then_backedge,
                        else_backedge,
                    } => {
                        let mut mod_any = false;
                        if then_bb == target_bb {
                            then_args[pi] = unwrap_i32_arg(hir, then_args[pi]);
                            mod_any = true;
                        }
                        if else_bb == target_bb {
                            else_args[pi] = unwrap_i32_arg(hir, else_args[pi]);
                            mod_any = true;
                        }
                        if mod_any {
                            hir.blocks[pred_i].term = Terminator::Branch {
                                cond,
                                then_bb,
                                then_args,
                                else_bb,
                                else_args,
                                then_backedge,
                                else_backedge,
                            };
                        }
                    }
                    _ => {}
                }
            }
            // Emit `I32ToF64(pval)` at head of `bi`, rewriting non-deopt uses (deopt materializes `I32` lazily!).
            let f_inst_id = crate::hir::InstId(hir.insts.len() as u32);
            let f_val = ValId(hir.val_to_inst.len() as u32);
            hir.val_to_inst.push(f_inst_id);
            hir.insts.push(crate::hir::HirInst {
                id: f_inst_id,
                val: f_val,
                ty: ValueType::UNBOXED_F64,
                op: HirOp::I32ToF64(pval),
                bc_pc,
                dead: false,
            });
            for ii in 0..hir.insts.len() {
                if ii == f_inst_id.0 as usize {
                    continue;
                }
                hir.insts[ii].op.rewrite_uses(|u| {
                    if *u == pval {
                        *u = f_val;
                    }
                });
            }
            for b in &mut hir.blocks {
                match &mut b.term {
                    Terminator::Return(v) => {
                        if *v == pval {
                            *v = f_val;
                        }
                    }
                    Terminator::Jump { target, args, .. } => {
                        for (idx, a) in args.iter_mut().enumerate() {
                            if *a == pval && !(*target == target_bb && idx == pi) {
                                *a = f_val;
                            }
                        }
                    }
                    Terminator::Branch {
                        cond,
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        if *cond == pval {
                            *cond = f_val;
                        }
                        for (idx, a) in then_args.iter_mut().enumerate() {
                            if *a == pval && !(*then_bb == target_bb && idx == pi) {
                                *a = f_val;
                            }
                        }
                        for (idx, a) in else_args.iter_mut().enumerate() {
                            if *a == pval && !(*else_bb == target_bb && idx == pi) {
                                *a = f_val;
                            }
                        }
                    }
                    Terminator::Deopt { .. } => {}
                }
            }
            hir.blocks[bi].insts.insert(0, f_inst_id);
            changed = true;
        }
    }
    changed
}

fn all_incoming_are_boxed_f64(hir: &HirFunction, target_bb: BlockId, pi: usize, pval: ValId) -> bool {
    let mut saw_any = false;
    let mut saw_non_self = false;
    for b in &hir.blocks {
        let mut check = |a: ValId| -> bool {
            saw_any = true;
            if a == pval {
                return true;
            }
            saw_non_self = true;
            matches!(hir.inst(a).op, HirOp::BoxF64(_))
        };
        match &b.term {
            Terminator::Jump { target, args, .. } if *target == target_bb => {
                if !check(args[pi]) {
                    return false;
                }
            }
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } => {
                if *then_bb == target_bb && !check(then_args[pi]) {
                    return false;
                }
                if *else_bb == target_bb && !check(else_args[pi]) {
                    return false;
                }
            }
            _ => {}
        }
    }
    saw_any && saw_non_self
}

/// Detect mutually-dependent `Tagged` phi cycles where EVERY incoming edge into a closed set of
/// `BlockParam`s (e.g. a loop header `bb17` <-> inner diamond merge `bb22` where `bb17` enters with
/// `BoxF64` and `bb22` takes `(bb17.p, BoxF64)`!) is either `BoxF64` or another member of the cycle!
fn unbox_f64_phi_cycles(hir: &mut HirFunction) -> bool {
    // Find any `BlockParam` `p` in `bi` where one incoming arg is `BoxF64` and the other is a
    // `BlockParam` `q` whose own incoming args are `{p, BoxF64(...)}`!
    let mut changed = false;
    let nb = hir.blocks.len();
    for bi in 1..nb {
        let nparams = hir.blocks[bi].params.len();
        for pi in 0..nparams {
            let pval = hir.blocks[bi].params[pi];
            if hir.blocks[bi].param_types[pi].repr != Repr::Tagged || !has_guard_num_use(hir, pval) {
                continue;
            }
            let target_bb = BlockId(bi as u32);
            let mut other_param: Option<(usize, usize, ValId)> = None;
            let mut ok = true;
            let mut saw_box = false;
            for b in &hir.blocks {
                let mut visit = |a: ValId| {
                    if a == pval {
                        return;
                    }
                    if matches!(hir.inst(a).op, HirOp::BoxF64(_)) {
                        saw_box = true;
                    } else if let HirOp::BlockParam { block, .. } = hir.inst(a).op
                        && let Some(qi) = hir.blocks[block.0 as usize].params.iter().position(|&x| x == a)
                        && hir.blocks[block.0 as usize].param_types[qi].repr == Repr::Tagged
                    {
                        match other_param {
                            None => other_param = Some((block.0 as usize, qi, a)),
                            Some((_, _, prev)) if prev == a => {}
                            _ => ok = false,
                        }
                    } else {
                        ok = false;
                    }
                };
                match &b.term {
                    Terminator::Jump { target, args, .. } if *target == target_bb => visit(args[pi]),
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        if *then_bb == target_bb {
                            visit(then_args[pi]);
                        }
                        if *else_bb == target_bb {
                            visit(else_args[pi]);
                        }
                    }
                    _ => {}
                }
            }
            let Some((qbi, qpi, qval)) = other_param else {
                continue;
            };
            if !ok || !saw_box || qbi == bi {
                continue;
            }
            // Verify every incoming edge into `qval` is either `pval`, `qval`, or `BoxF64(_)`!
            let q_target = BlockId(qbi as u32);
            let mut q_ok = true;
            for b in &hir.blocks {
                let mut visit_q = |a: ValId| {
                    if a != pval && a != qval && !matches!(hir.inst(a).op, HirOp::BoxF64(_)) {
                        q_ok = false;
                    }
                };
                match &b.term {
                    Terminator::Jump { target, args, .. } if *target == q_target => visit_q(args[qpi]),
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        if *then_bb == q_target {
                            visit_q(then_args[qpi]);
                        }
                        if *else_bb == q_target {
                            visit_q(else_args[qpi]);
                        }
                    }
                    _ => {}
                }
            }
            if !q_ok {
                continue;
            }
            // Promote BOTH `pval` and `qval` simultaneously to `Repr::F64`!
            for &(tbi, tpi, tv) in &[(bi, pi, pval), (qbi, qpi, qval)] {
                hir.blocks[tbi].param_types[tpi] = ValueType::UNBOXED_F64;
                let p_inst_id = hir.val_to_inst[tv.0 as usize];
                hir.insts[p_inst_id.0 as usize].ty = ValueType::UNBOXED_F64;
                let tbb = BlockId(tbi as u32);
                for pred_i in 0..hir.blocks.len() {
                    let unwrap = |a: &mut ValId, insts: &[crate::hir::HirInst], v2i: &[crate::hir::InstId]| {
                        if *a != pval && *a != qval {
                            let iid = v2i[a.0 as usize];
                            if let HirOp::BoxF64(inner) = insts[iid.0 as usize].op {
                                *a = inner;
                            }
                        }
                    };
                    match &mut hir.blocks[pred_i].term {
                        Terminator::Jump { target, args, .. } if *target == tbb => {
                            unwrap(&mut args[tpi], &hir.insts, &hir.val_to_inst);
                        }
                        Terminator::Branch {
                            then_bb,
                            then_args,
                            else_bb,
                            else_args,
                            ..
                        } => {
                            if *then_bb == tbb {
                                unwrap(&mut then_args[tpi], &hir.insts, &hir.val_to_inst);
                            }
                            if *else_bb == tbb {
                                unwrap(&mut else_args[tpi], &hir.insts, &hir.val_to_inst);
                            }
                        }
                        _ => {}
                    }
                }
                let bc_pc = hir.blocks[tbi].bc_pc;
                let box_inst_id = crate::hir::InstId(hir.insts.len() as u32);
                let box_val = ValId(hir.val_to_inst.len() as u32);
                hir.val_to_inst.push(box_inst_id);
                hir.insts.push(crate::hir::HirInst {
                    id: box_inst_id,
                    val: box_val,
                    ty: ValueType::TAGGED_NUMBER,
                    op: HirOp::BoxF64(tv),
                    bc_pc,
                    dead: false,
                });
                for ii in 0..hir.insts.len() {
                    if ii == box_inst_id.0 as usize {
                        continue;
                    }
                    hir.insts[ii].op.rewrite_uses(|u| {
                        if *u == tv {
                            *u = box_val;
                        }
                    });
                }
                for b in &mut hir.blocks {
                    match &mut b.term {
                        Terminator::Return(v) if *v == tv => *v = box_val,
                        Terminator::Jump { target, args, .. } => {
                            for (idx, a) in args.iter_mut().enumerate() {
                                if *a == tv
                                    && !(*target == BlockId(bi as u32) && idx == pi)
                                    && !(*target == BlockId(qbi as u32) && idx == qpi)
                                {
                                    *a = box_val;
                                }
                            }
                        }
                        Terminator::Branch {
                            cond,
                            then_bb,
                            then_args,
                            else_bb,
                            else_args,
                            ..
                        } => {
                            if *cond == tv {
                                *cond = box_val;
                            }
                            for (idx, a) in then_args.iter_mut().enumerate() {
                                if *a == tv
                                    && !(*then_bb == BlockId(bi as u32) && idx == pi)
                                    && !(*then_bb == BlockId(qbi as u32) && idx == qpi)
                                {
                                    *a = box_val;
                                }
                            }
                            for (idx, a) in else_args.iter_mut().enumerate() {
                                if *a == tv
                                    && !(*else_bb == BlockId(bi as u32) && idx == pi)
                                    && !(*else_bb == BlockId(qbi as u32) && idx == qpi)
                                {
                                    *a = box_val;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for d in &mut hir.deopts {
                    for (_, v) in &mut d.reg_map {
                        if *v == tv {
                            *v = box_val;
                        }
                    }
                }
                hir.blocks[tbi].insts.insert(0, box_inst_id);
            }
            changed = true;
        }
    }
    changed
}

fn exact_i32_from_f64_bits(bits: u64) -> Option<i32> {
    if bits == (1u64 << 63) {
        return None; // -0.0 must not fold to i32 0!
    }
    let d = f64::from_bits(bits);
    if !d.is_finite() {
        return None;
    }
    let i = d as i32;
    if (i as f64) == d { Some(i) } else { None }
}

fn all_incoming_are_i32_to_f64(hir: &HirFunction, target_bb: BlockId, pi: usize, pval: ValId) -> bool {
    let mut saw_any = false;
    let mut saw_non_self = false;
    for b in &hir.blocks {
        let mut check = |a: ValId| -> bool {
            saw_any = true;
            if a == pval {
                return true;
            }
            saw_non_self = true;
            match hir.inst(a).op {
                HirOp::I32ToF64(_) => true,
                HirOp::ConstF64(bits) => exact_i32_from_f64_bits(bits).is_some(),
                _ => false,
            }
        };
        match &b.term {
            Terminator::Jump { target, args, .. } if *target == target_bb => {
                if !check(args[pi]) {
                    return false;
                }
            }
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } => {
                if *then_bb == target_bb && !check(then_args[pi]) {
                    return false;
                }
                if *else_bb == target_bb && !check(else_args[pi]) {
                    return false;
                }
            }
            _ => {}
        }
    }
    saw_any && saw_non_self
}

fn has_guard_num_use(hir: &HirFunction, pval: ValId) -> bool {
    hir.insts.iter().any(|i| !i.dead && matches!(i.op, HirOp::GuardNum { val, .. } if val == pval))
}

fn feeds_guard_num_param(hir: &HirFunction, pval: ValId) -> bool {
    for b in &hir.blocks {
        let check_edge = |target: BlockId, args: &[ValId]| -> bool {
            let tb = &hir.blocks[target.0 as usize];
            for (idx, &a) in args.iter().enumerate() {
                if a == pval && idx < tb.params.len() && has_guard_num_use(hir, tb.params[idx]) {
                    return true;
                }
            }
            false
        };
        match &b.term {
            Terminator::Jump { target, args, .. } if check_edge(*target, args) => return true,
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } if check_edge(*then_bb, then_args) || check_edge(*else_bb, else_args) => return true,
            _ => {}
        }
    }
    false
}

fn has_f64_to_i32_use(hir: &HirFunction, pval: ValId) -> bool {
    hir.insts.iter().any(|i| !i.dead && matches!(i.op, HirOp::F64ToI32(val) if val == pval))
}

fn const_i32(hir: &HirFunction, v: ValId) -> Option<i32> {
    if let HirOp::ConstI32(k) = hir.inst(v).op {
        Some(k)
    } else {
        None
    }
}

pub fn eval_i32(op: IntBinOp, a: i32, b: i32) -> i32 {
    match op {
        IntBinOp::Add => a.wrapping_add(b),
        IntBinOp::Sub => a.wrapping_sub(b),
        IntBinOp::Mul => a.wrapping_mul(b),
        IntBinOp::BitAnd => a & b,
        IntBinOp::BitOr => a | b,
        IntBinOp::BitXor => a ^ b,
        IntBinOp::Shl => a.wrapping_shl((b as u32) & 31),
        IntBinOp::Shr => a.wrapping_shr((b as u32) & 31),
        IntBinOp::UShr => ((a as u32).wrapping_shr((b as u32) & 31)) as i32,
    }
}

/// Exact ECMAScript `ToInt32` for constant folding.
pub fn js_to_i32_const(d: f64) -> i32 {
    if !d.is_finite() || d == 0.0 {
        return 0;
    }
    if d.abs() < 9223372036854775808.0 {
        return (d as i64) as u32 as i32;
    }
    let t = d.trunc();
    let mut m = t % 4294967296.0;
    if m < 0.0 {
        m += 4294967296.0;
    }
    (m as u32) as i32
}

pub use crate::rules_phi::{apply_replacements, eliminate_dead_insts, inst_deopt_id};
