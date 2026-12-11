//! Split SSA block-parameter unboxing & cleanup passes (`rules_phi.rs`) for `rules.rs`,
//! keeping both modules cleanly under the 1,500-line structural cap (`rules/RULES.md`).

use crate::hir::{BlockId, HirFunction, HirOp, Repr, Terminator, ValId, ValueType};

/// Rewrite every occurrence of replaced SSA values across instructions, terminators, and deopts.
pub fn apply_replacements(hir: &mut HirFunction, replace: &[Option<ValId>]) {
    let resolve = |mut v: ValId| -> ValId {
        for _ in 0..8 {
            if let Some(next) = replace.get(v.0 as usize).copied().flatten() {
                v = next;
            } else {
                break;
            }
        }
        v
    };
    for inst in &mut hir.insts {
        if !inst.dead {
            inst.op.rewrite_uses(|u| *u = resolve(*u));
        }
    }
    for b in &mut hir.blocks {
        match &mut b.term {
            Terminator::Return(v) => *v = resolve(*v),
            Terminator::Jump { args, .. } => {
                for a in args {
                    *a = resolve(*a);
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                *cond = resolve(*cond);
                for a in then_args {
                    *a = resolve(*a);
                }
                for a in else_args {
                    *a = resolve(*a);
                }
            }
            Terminator::Deopt { .. } => {}
        }
    }
    for d in &mut hir.deopts {
        for (_, v) in &mut d.reg_map {
            *v = resolve(*v);
        }
    }
}

/// Mark unused pure instructions dead (and prune unused `BlockParam`s on non-entry blocks).
pub fn eliminate_dead_insts(hir: &mut HirFunction) -> bool {
    let nvals = hir.val_to_inst.len();
    let mut used = vec![false; nvals];

    for b in &hir.blocks {
        match &b.term {
            Terminator::Return(v) => used[v.0 as usize] = true,
            Terminator::Jump { args, .. } => {
                for &a in args {
                    used[a.0 as usize] = true;
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                used[cond.0 as usize] = true;
                for &a in then_args {
                    used[a.0 as usize] = true;
                }
                for &a in else_args {
                    used[a.0 as usize] = true;
                }
            }
            Terminator::Deopt { deopt } => {
                for &(_, v) in &hir.deopts[*deopt as usize].reg_map {
                    used[v.0 as usize] = true;
                }
            }
        }
    }
    let mut worklist: Vec<ValId> = Vec::new();
    for inst in &hir.insts {
        if inst.dead {
            continue;
        }
        if inst.op.effect() != crate::hir::Effect::PURE
            && !matches!(inst.op, HirOp::EntryReg(_) | HirOp::BlockParam { .. })
        {
            used[inst.val.0 as usize] = true;
            worklist.push(inst.val);
            if let Some(did) = inst_deopt_id(&inst.op) {
                for &(_, v) in &hir.deopts[did as usize].reg_map {
                    if !used[v.0 as usize] {
                        used[v.0 as usize] = true;
                        worklist.push(v);
                    }
                }
            }
        }
    }
    for (vi, &u) in used.iter().enumerate() {
        if u {
            worklist.push(ValId(vi as u32));
        }
    }
    while let Some(v) = worklist.pop() {
        let inst = hir.inst(v);
        let mut to_push = Vec::new();
        inst.op.for_each_use(|u| {
            if !used[u.0 as usize] {
                to_push.push(u);
            }
        });
        for u in to_push {
            used[u.0 as usize] = true;
            worklist.push(u);
        }
    }

    let mut changed = false;
    for inst in &mut hir.insts {
        if !inst.dead
            && !used[inst.val.0 as usize]
            && inst.op.effect() == crate::hir::Effect::PURE
            && !matches!(inst.op, HirOp::EntryReg(_) | HirOp::BlockParam { .. })
        {
            inst.dead = true;
            changed = true;
        }
    }
    for b in &mut hir.blocks {
        b.insts.retain(|&id| !hir.insts[id.0 as usize].dead);
    }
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
    for (bi, &is_br_back) in is_branch_backedge_target.iter().enumerate().skip(1) {
        if is_br_back || hir.blocks[bi].params.is_empty() {
            continue;
        }
        let mut keep = Vec::with_capacity(hir.blocks[bi].params.len());
        let mut any_dropped = false;
        for &pv in &hir.blocks[bi].params {
            let k = used[pv.0 as usize];
            keep.push(k);
            if !k {
                any_dropped = true;
                let iid = hir.val_to_inst[pv.0 as usize];
                hir.insts[iid.0 as usize].dead = true;
            }
        }
        if !any_dropped {
            continue;
        }
        changed = true;
        let target_bb = BlockId(bi as u32);
        let mut pi = 0usize;
        hir.blocks[bi].params.retain(|_| {
            let k = keep[pi];
            pi += 1;
            k
        });
        pi = 0;
        hir.blocks[bi].param_types.retain(|_| {
            let k = keep[pi];
            pi += 1;
            k
        });
        if bi < hir.block_param_bc_regs.len() {
            pi = 0;
            hir.block_param_bc_regs[bi].retain(|_| {
                let k = keep[pi];
                pi += 1;
                k
            });
        }
        for b in &mut hir.blocks {
            match &mut b.term {
                Terminator::Jump { target, args, .. } if *target == target_bb => {
                    let mut idx = 0usize;
                    args.retain(|_| {
                        let k = keep[idx];
                        idx += 1;
                        k
                    });
                }
                Terminator::Branch {
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                    ..
                } => {
                    if *then_bb == target_bb {
                        let mut idx = 0usize;
                        then_args.retain(|_| {
                            let k = keep[idx];
                            idx += 1;
                            k
                        });
                    }
                    if *else_bb == target_bb {
                        let mut idx = 0usize;
                        else_args.retain(|_| {
                            let k = keep[idx];
                            idx += 1;
                            k
                        });
                    }
                }
                _ => {}
            }
        }
    }
    changed
}

pub fn inst_deopt_id(op: &HirOp) -> Option<u32> {
    match *op {
        HirOp::GuardNum { deopt, .. }
        | HirOp::GuardInlineAsciiStr { deopt, .. }
        | HirOp::GuardObjShape { deopt, .. }
        | HirOp::GuardProtoEpoch { deopt, .. }
        | HirOp::GuardPackedDoubleArr { deopt, .. }
        | HirOp::GuardPackedValuesArr { deopt, .. }
        | HirOp::GuardTypedArray { deopt, .. }
        | HirOp::LoadTaDataPtr { deopt, .. }
        | HirOp::StoreTaElemFast { deopt, .. }
        | HirOp::GuardClosureFn { deopt, .. }
        | HirOp::GuardNativeFn { deopt, .. }
        | HirOp::GuardBounds { deopt, .. }
        | HirOp::AsciiCodeToStr { deopt, .. }
        | HirOp::TaggedAdd { deopt, .. }
        | HirOp::TaggedInstanceOf { deopt, .. }
        | HirOp::TaggedIn { deopt, .. }
        | HirOp::TaggedToNum { deopt, .. }
        | HirOp::IterOpen { deopt, .. }
        | HirOp::IterNext { deopt, .. }
        | HirOp::IterClose { deopt, .. }
        | HirOp::LoadObjSlotF64 { deopt, .. }
        | HirOp::LoadObjOverflowSlot { deopt, .. }
        | HirOp::LoadObjSlotPoly2 { deopt, .. }
        | HirOp::LoadProtoMethodUpval { deopt, .. }
        | HirOp::StoreObjSlot { deopt, .. }
        | HirOp::StoreObjOverflowSlot { deopt, .. }
        | HirOp::LoadPackedDoubleElem { deopt, .. }
        | HirOp::LoadPackedValuesElem { deopt, .. }
        | HirOp::StorePackedDoubleElem { deopt, .. }
        | HirOp::LoadTypedArrayElem { deopt, .. }
        | HirOp::DataViewGetU8 { deopt, .. }
        | HirOp::DataViewGetU16Be { deopt, .. }
        | HirOp::DataViewGetF64Be { deopt, .. }
        | HirOp::SumU8RangeFast { deopt, .. }
        | HirOp::StoreTypedArrayElem { deopt, .. }
        | HirOp::DataViewSetU8 { deopt, .. }
        | HirOp::DataViewSetU16Be { deopt, .. }
        | HirOp::StoreCell { deopt, .. }
        | HirOp::AllocObjBuf { deopt, .. }
        | HirOp::AllocObj { deopt, .. }
        | HirOp::AllocArr { deopt, .. }
        | HirOp::AllocArrBuf { deopt, .. }
        | HirOp::AllocClosure { deopt, .. }
        | HirOp::AllocClosure1 { deopt, .. }
        | HirOp::SetClosureUpval { deopt, .. }
        | HirOp::ArrayPush { deopt, .. }
        | HirOp::ArrayPushRet { deopt, .. }
        | HirOp::CallBuiltinOp { deopt, .. }
        | HirOp::AllocCell { deopt, .. }
        | HirOp::DefineOwn { deopt, .. }
        | HirOp::GetLength { deopt, .. }
        | HirOp::GetById { deopt, .. }
        | HirOp::PutById { deopt, .. }
        | HirOp::GetGlobalById { deopt, .. }
        | HirOp::GetByVal { deopt, .. }
        | HirOp::PutByVal { deopt, .. }
        | HirOp::Call { deopt, .. }
        | HirOp::CallProp { deopt, .. }
        | HirOp::Construct { deopt, .. }
        | HirOp::ChargeCallFuel { deopt, .. }
        | HirOp::FuelCheck { deopt, .. }
        | HirOp::Deopt { deopt } => Some(deopt),
        _ => None,
    }
}

/// Suppress unused-import warning if helper signatures evolve.
#[allow(dead_code)]
fn _check_imports(_: Repr, _: ValueType) {}
