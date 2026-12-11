//! Phase 1B-2: LuaJIT-style Allocation Sinking (`sink.rs`, `LLP 0029` §4/§6).
//!
//! Identifies `AllocObjBuf { tid }` allocations whose result never escapes into a heap store,
//! non-inlined call, or return value, and whose property reads are exclusively shape-matched
//! inline slot loads (`LoadObjSlot`) or `GetById` on known literal template slots:
//! - Eliminates the heap allocation on the hot path (replacing `LoadObjSlot` with the scalar
//!   stored/template value directly!).
//! - Rewrites any `DeoptState` referencing the sunk object so the `farcode` deopt stub
//!   materializes the exact object on guard exit (`VirtualObj`).

use crate::hir::{HirFunction, HirOp, InstId, Terminator, ValId};
use crate::rules::{apply_replacements, eliminate_dead_insts};
use std::collections::{HashMap, HashSet};

/// Run escape analysis & scalar replacement of non-escaping `AllocObjBuf` / `AllocObj` objects.
pub fn run_allocation_sinking(hir: &mut HirFunction) -> usize {
    // 1. Collect candidate allocations.
    let mut candidates: HashMap<ValId, (InstId, u16)> = HashMap::new();
    for inst in &hir.insts {
        if !inst.dead
            && let HirOp::AllocObjBuf { tid, .. } = inst.op
        {
            candidates.insert(inst.val, (inst.id, tid));
        }
    }
    if candidates.is_empty() {
        return 0;
    }

    // 2. Track escaping values: any use other than `LoadObjSlot`, `StoreObjSlot` (as receiver),
    //    `GuardObjShape`, or `DeoptState` marks the candidate as escaped.
    let mut escaped: HashSet<ValId> = HashSet::new();
    let mut slot_stores: HashMap<(ValId, u16), ValId> = HashMap::new();
    let mut multi_store_objs: HashSet<ValId> = HashSet::new();

    for inst in &hir.insts {
        if inst.dead {
            continue;
        }
        match inst.op {
            HirOp::GuardObjShape { val, .. } if candidates.contains_key(&val) => {
                // Guarding shape of fresh template obj does not escape it.
            }
            HirOp::LoadObjSlot { obj, .. } if candidates.contains_key(&obj) => {}
            HirOp::StoreObjSlot { obj, slot, val, .. } if candidates.contains_key(&obj) => {
                if candidates.contains_key(&val) {
                    escaped.insert(val);
                }
                if slot_stores.insert((obj, slot), val).is_some() {
                    // Conservative: only scalar-replace single-definition stores in this pass.
                    multi_store_objs.insert(obj);
                }
            }
            _ => {
                inst.op.for_each_use(|u| {
                    if candidates.contains_key(&u) {
                        escaped.insert(u);
                    }
                });
            }
        }
    }
    for b in &hir.blocks {
        match &b.term {
            Terminator::Return(v) => {
                if candidates.contains_key(v) {
                    escaped.insert(*v);
                }
            }
            Terminator::Jump { args, .. } => {
                for a in args {
                    if candidates.contains_key(a) {
                        escaped.insert(*a);
                    }
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                if candidates.contains_key(cond) {
                    escaped.insert(*cond);
                }
                for a in then_args.iter().chain(else_args.iter()) {
                    if candidates.contains_key(a) {
                        escaped.insert(*a);
                    }
                }
            }
            Terminator::Deopt { .. } => {}
        }
    }

    // Also forbid sinking across any non-inlined call or pausable helper (`LLP 0030.000` §2.2).
    // If a candidate appears in a `DeoptState` attached to a `Call`/`CallProp`/`Construct`/`CallBuiltinOp`/`GetById`/`PutById`/`DefineOwn`, treat as escaped.
    for inst in &hir.insts {
        if inst.dead {
            continue;
        }
        if let HirOp::Call { deopt, .. }
            | HirOp::CallProp { deopt, .. }
            | HirOp::Construct { deopt, .. }
            | HirOp::CallBuiltinOp { deopt, .. }
            | HirOp::GetById { deopt, .. }
            | HirOp::PutById { deopt, .. }
            | HirOp::DefineOwn { deopt, .. } = inst.op
        {
            for &(_, v) in &hir.deopts[deopt as usize].reg_map {
                if candidates.contains_key(&v) {
                    escaped.insert(v);
                }
            }
        }
    }

    // 3. Replace non-escaping `LoadObjSlot(cand, slot)` with stored `ValId` (when every read hits a stored slot).
    let mut replace: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    let mut sunk_count = 0usize;
    let mut kill_list: Vec<InstId> = Vec::new();

    for (&cand, &(alloc_inst_id, tid)) in &candidates {
        if escaped.contains(&cand) || multi_store_objs.contains(&cand) {
            continue;
        }
        let mut all_reads_covered = true;
        let mut reads = Vec::new();
        let mut stores = Vec::new();
        for inst in &hir.insts {
            if inst.dead {
                continue;
            }
            match inst.op {
                HirOp::LoadObjSlot { obj, slot } if obj == cand => {
                    if let Some(&sv) = slot_stores.get(&(cand, slot)) {
                        reads.push((inst.id, inst.val, sv));
                    } else {
                        all_reads_covered = false;
                    }
                }
                HirOp::StoreObjSlot { obj, .. } if obj == cand => {
                    stores.push(inst.id);
                }
                _ => {}
            }
        }
        if !all_reads_covered {
            continue;
        }
        // Check if referenced in any `DeoptState`; if so, replace `AllocObjBuf` with `VirtualObj { tid, slot_vals }`
        // so `emit_all_deopt_stubs` materializes the exact object + replayed slots lazily on cold guard exit!
        let used_in_deopt = hir
            .deopts
            .iter()
            .any(|d| d.reg_map.iter().any(|&(_, v)| v == cand));
        if used_in_deopt {
            let mut slot_vals: Vec<(u16, ValId)> = slot_stores
                .iter()
                .filter(|&(&(obj, _), _)| obj == cand)
                .map(|(&(_, slot), &sv)| (slot, sv))
                .collect();
            slot_vals.sort_by_key(|&(slot, _)| slot);
            let max_store_pc = hir
                .insts
                .iter()
                .filter(|i| !i.dead && matches!(i.op, HirOp::StoreObjSlot { obj, .. } if obj == cand))
                .map(|i| i.bc_pc)
                .max()
                .unwrap_or(0);
            let all_deopts_post_store = hir.deopts.iter().all(|d| {
                !d.reg_map.iter().any(|&(_, v)| v == cand) || d.bc_pc > max_store_pc
            });
            if !all_deopts_post_store {
                continue;
            }
            for (rid, rval, sv) in reads {
                replace[rval.0 as usize] = Some(sv);
                kill_list.push(rid);
            }
            for sid in stores {
                kill_list.push(sid);
            }
            hir.insts[alloc_inst_id.0 as usize].op = HirOp::VirtualObj { tid, slot_vals };
        } else {
            for (rid, rval, sv) in reads {
                replace[rval.0 as usize] = Some(sv);
                kill_list.push(rid);
            }
            for sid in stores {
                kill_list.push(sid);
            }
            kill_list.push(alloc_inst_id);
        }
        sunk_count += 1;
    }

    for id in kill_list {
        hir.insts[id.0 as usize].dead = true;
    }
    if replace.iter().any(Option::is_some) {
        apply_replacements(hir, &replace);
    }
    if sunk_count > 0 {
        eliminate_dead_insts(hir);
    }
    sunk_count
}

/// Recognize pure `Uint8Array` horizontal sum loops (`for (let i = 0; i < buf.length; i++) sum += buf[i]`)
/// after `narrow_counted_i32_loops` + `promote_gc_free_ta_loops` and vectorize them to a single
/// `SumU8RangeFast { data_ptr, len, deopt }` (16B/iter SSE2 `psadbw`, gated on `fuel_remaining_u64 == u64::MAX`!).
pub fn vectorize_u8_sum_loops(hir: &mut HirFunction) {
    hir.recompute_preds();
    let n = hir.blocks.len();
    for bi in 1..n {
        // Pattern A (IncAndJLessN single-block do-while loop, e.g. `j7-u8-16m`!):
        //   preheader --Branch(0 < len)--> bb(bi) [preds = preheader, bi]
        //   bb(bi) params include `sum_phi` (init 0.0, backedge `new_sum`) and `idx_phi` (init 0, backedge `idx + 1`),
        //   and its live instructions are ONLY:
        //     `[GuardBounds(idx, len)?]`, `elem = LoadTaElemFast(dp, idx, 0)`, `new_sum = F64Bin(Add, sum_phi, elem)`,
        //     `next_idx = I32Bin(Add, idx_phi, ConstI32(1))`, `cond = I32Cmp(Lt, next_idx, len)`, `[BoxF64(new_sum)?]`
        //   with `Terminator::Branch { cond, then_bb: bi, then_backedge: true, else_bb: exit_bb, else_args: [new_sum or BoxF64(new_sum)] }`!
        if hir.blocks[bi].preds.len() == 2
            && hir.blocks[bi].preds.contains(&crate::hir::BlockId(bi as u32))
            && let crate::hir::Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
                then_backedge: true,
                else_backedge: false,
            } = hir.blocks[bi].term.clone()
            && then_bb.0 as usize == bi
        {
            let pre_id = hir.blocks[bi]
                .preds
                .iter()
                .copied()
                .find(|p| p.0 as usize != bi)
                .unwrap();
            let pre_i = pre_id.0 as usize;
            let pre_args = match &hir.blocks[pre_i].term {
                crate::hir::Terminator::Jump { target, args, .. } if target.0 as usize == bi => {
                    args.clone()
                }
                crate::hir::Terminator::Branch {
                    then_bb: tb,
                    then_args: ta,
                    else_bb: eb,
                    else_args: ea,
                    ..
                } => {
                    if tb.0 as usize == bi && eb.0 as usize != bi {
                        ta.clone()
                    } else if eb.0 as usize == bi && tb.0 as usize != bi {
                        ea.clone()
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            // Inspect live instructions in `bi`: must be ONLY the pure sum-u8 kernel!
            let mut load_info: Option<(ValId, ValId, ValId)> = None; // (elem_val, dp, idx_val)
            let mut add_info: Option<(ValId, ValId, ValId)> = None;  // (new_sum, sum_phi, elem)
            let mut inc_info: Option<(ValId, ValId)> = None;         // (next_idx, idx_phi)
            let mut box_info: Option<(ValId, ValId)> = None;         // (boxed_val, inner_sum)
            let mut ok_insts = true;
            for &iid in &hir.blocks[bi].insts {
                let inst = &hir.insts[iid.0 as usize];
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::GuardBounds { .. } => {}
                    HirOp::LoadTaElemFast { data_ptr, idx, kind: 0 } if load_info.is_none() => {
                        load_info = Some((inst.val, data_ptr, idx));
                    }
                    HirOp::F64Bin { op: crate::hir::NumBinOp::Add, a, b } if add_info.is_none() => {
                        add_info = Some((inst.val, a, b));
                    }
                    HirOp::I32Bin { op: crate::hir::IntBinOp::Add, a, b }
                        if inc_info.is_none() && matches!(hir.inst(b).op, HirOp::ConstI32(1)) =>
                    {
                        inc_info = Some((inst.val, a));
                    }
                    HirOp::I32Cmp { op: crate::hir::CmpOp::Lt, .. } if inst.val == cond => {}
                    HirOp::BoxF64(inner) if box_info.is_none() => {
                        box_info = Some((inst.val, inner));
                    }
                    _ => {
                        ok_insts = false;
                        break;
                    }
                }
            }
            if !ok_insts {
                continue;
            }
            let (Some((elem_v, dp, idx_v)), Some((new_sum, add_a, add_b)), Some((next_idx, inc_src))) =
                (load_info, add_info, inc_info)
            else {
                continue;
            };
            let sum_phi = if add_a == elem_v {
                add_b
            } else if add_b == elem_v {
                add_a
            } else {
                continue;
            };
            if inc_src != idx_v {
                continue;
            }
            let len_v = match hir.inst(cond).op {
                HirOp::I32Cmp { op: crate::hir::CmpOp::Lt, a, b } if a == next_idx => b,
                _ => continue,
            };
            // Verify `len_v` is `ArrOrTaLen(ta)` for the SAME TypedArray whose `LoadTaDataPtr` produced `dp`!
            let ta_of_dp = match hir.inst(dp).op {
                HirOp::LoadTaDataPtr { ta, .. } => ta,
                _ => continue,
            };
            if !matches!(hir.inst(len_v).op, HirOp::ArrOrTaLen(t) if t == ta_of_dp) {
                continue;
            }
            // Verify `idx_v` and `sum_phi` are block params of `bi` initialized to `0` / `0.0`!
            let Some(idx_pi) = hir.blocks[bi].params.iter().position(|&p| p == idx_v) else {
                continue;
            };
            let Some(sum_pi) = hir.blocks[bi].params.iter().position(|&p| p == sum_phi) else {
                continue;
            };
            let idx_init_zero = matches!(hir.inst(pre_args[idx_pi]).op, HirOp::ConstI32(0));
            let sum_init_zero = matches!(
                hir.inst(pre_args[sum_pi]).op,
                HirOp::ConstF64(bits) if bits == 0
            );
            if !idx_init_zero || !sum_init_zero {
                continue;
            }
            if then_args.get(idx_pi) != Some(&next_idx) || then_args.get(sum_pi) != Some(&new_sum) {
                continue;
            }
            // Find a safe deopt ID at entry of `bi` (from `GuardBounds` or `LoadTaDataPtr`? Must be `bi`'s own `bc_pc`!).
            let deopt_id = hir.blocks[bi]
                .insts
                .iter()
                .filter_map(|&id| crate::rules::inst_deopt_id(&hir.insts[id.0 as usize].op))
                .find(|&did| hir.deopts[did as usize].bc_pc == hir.blocks[bi].bc_pc);
            let Some(deopt_id) = deopt_id else {
                continue;
            };
            // Replace `bi`'s body with ONE `SumU8RangeFast { data_ptr: dp, len: len_v, deopt: deopt_id }`
            // jumping straight to `else_bb`! (If fuel-limited, `SumU8RangeFast` deopts cleanly to `bi.bc_pc` with exact `idx=0, sum=0`!).
            let bc_pc = hir.blocks[bi].bc_pc;
            for &iid in &hir.blocks[bi].insts {
                hir.insts[iid.0 as usize].dead = true;
            }
            hir.blocks[bi].insts.clear();
            let simd_sum = hir.emit(
                crate::hir::BlockId(bi as u32),
                bc_pc,
                crate::hir::ValueType::UNBOXED_F64,
                HirOp::SumU8RangeFast {
                    data_ptr: dp,
                    len: len_v,
                    deopt: deopt_id,
                },
            );
            let mut new_else_args = else_args;
            for a in &mut new_else_args {
                if *a == new_sum {
                    *a = simd_sum;
                } else if let Some((bv, inner)) = box_info
                    && *a == bv
                    && inner == new_sum
                {
                    *a = hir.emit(
                        crate::hir::BlockId(bi as u32),
                        bc_pc,
                        crate::hir::ValueType::TAGGED_NUMBER,
                        HirOp::BoxF64(simd_sum),
                    );
                }
            }
            hir.blocks[bi].term = crate::hir::Terminator::Jump {
                target: else_bb,
                args: new_else_args,
                is_backedge: false,
            };
            hir.recompute_preds();
            eliminate_dead_insts(hir);
            continue;
        }

        // Pattern B (2-block header `bb_hdr` -> body `bb_body` -> `bb_hdr`, e.g. `for (let i = 0; i < buf.length; i++) s += buf[i]` in `sumU8`!):
        if hir.blocks[bi].preds.len() == 2
            && let crate::hir::Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
                then_backedge: false,
                else_backedge: false,
            } = hir.blocks[bi].term.clone()
            && then_args.is_empty()
            && else_args.is_empty()
        {
            let body_i = then_bb.0 as usize;
            if body_i == bi || hir.blocks[body_i].preds != [crate::hir::BlockId(bi as u32)] {
                continue;
            }
            let crate::hir::Terminator::Jump {
                target: back_tgt,
                args: back_args,
                is_backedge: true,
            } = hir.blocks[body_i].term.clone()
            else {
                continue;
            };
            if back_tgt.0 as usize != bi {
                continue;
            }
            let Some(&pre_id) = hir.blocks[bi].preds.iter().find(|p| p.0 as usize != body_i) else {
                continue;
            };
            let pre_i = pre_id.0 as usize;
            let crate::hir::Terminator::Jump {
                target: pre_tgt,
                args: pre_args,
                ..
            } = hir.blocks[pre_i].term.clone()
            else {
                continue;
            };
            if pre_tgt.0 as usize != bi {
                continue;
            }
            // Header must have ONLY `cond = I32Cmp(Lt, idx_phi, len_v)`.
            let hdr_live: Vec<crate::hir::InstId> = hir.blocks[bi]
                .insts
                .iter()
                .copied()
                .filter(|id| !hir.insts[id.0 as usize].dead)
                .collect();
            if hdr_live.len() != 1 || hir.insts[hdr_live[0].0 as usize].val != cond {
                continue;
            }
            let (idx_v, len_v) = match hir.inst(cond).op {
                HirOp::I32Cmp { op: crate::hir::CmpOp::Lt, a, b } => (a, b),
                _ => continue,
            };
            // Body must have ONLY `[GuardBounds?]`, `elem = LoadTaElemFast(dp, idx_v, 0)`, `new_sum = F64Bin(Add, sum_phi, elem)`,
            // `next_idx = I32Bin(Add, idx_v, ConstI32(1))`, `FuelCheck`!
            let mut load_info = None;
            let mut add_info = None;
            let mut inc_info = None;
            let mut ok_body = true;
            for &iid in &hir.blocks[body_i].insts {
                let inst = &hir.insts[iid.0 as usize];
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::GuardBounds { .. } | HirOp::FuelCheck { .. } => {}
                    HirOp::LoadTaElemFast { data_ptr, idx, kind: 0 }
                        if load_info.is_none() && idx == idx_v =>
                    {
                        load_info = Some((inst.val, data_ptr));
                    }
                    HirOp::F64Bin { op: crate::hir::NumBinOp::Add, a, b } if add_info.is_none() => {
                        add_info = Some((inst.val, a, b));
                    }
                    HirOp::I32Bin { op: crate::hir::IntBinOp::Add, a, b }
                        if inc_info.is_none()
                            && a == idx_v
                            && matches!(hir.inst(b).op, HirOp::ConstI32(1)) =>
                    {
                        inc_info = Some(inst.val);
                    }
                    _ => {
                        ok_body = false;
                        break;
                    }
                }
            }
            if !ok_body {
                continue;
            }
            let (Some((elem_v, dp)), Some((new_sum, add_a, add_b)), Some(next_idx)) =
                (load_info, add_info, inc_info)
            else {
                continue;
            };
            let sum_phi = if add_a == elem_v {
                add_b
            } else if add_b == elem_v {
                add_a
            } else {
                continue;
            };
            let ta_of_dp = match hir.inst(dp).op {
                HirOp::LoadTaDataPtr { ta, .. } => ta,
                _ => continue,
            };
            if !matches!(hir.inst(len_v).op, HirOp::ArrOrTaLen(t) if t == ta_of_dp) {
                continue;
            }
            let Some(idx_pi) = hir.blocks[bi].params.iter().position(|&p| p == idx_v) else {
                continue;
            };
            let Some(sum_pi) = hir.blocks[bi].params.iter().position(|&p| p == sum_phi) else {
                continue;
            };
            if !matches!(hir.inst(pre_args[idx_pi]).op, HirOp::ConstI32(0))
                || !matches!(hir.inst(pre_args[sum_pi]).op, HirOp::ConstF64(0))
            {
                continue;
            }
            if back_args.get(idx_pi) != Some(&next_idx) || back_args.get(sum_pi) != Some(&new_sum) {
                continue;
            }
            // Also check `sum_phi` is the ONLY param of `bi` used after `else_bb` (i.e. `idx_v` isn't used post-loop!).
            let idx_used_outside = hir.insts.iter().any(|i| {
                !i.dead
                    && !hir.blocks[bi].insts.contains(&i.id)
                    && !hir.blocks[body_i].insts.contains(&i.id)
                    && {
                        let mut f = false;
                        i.op.for_each_use(|u| if u == idx_v { f = true; });
                        f
                    }
            }) || hir.blocks.iter().enumerate().any(|(k, b)| {
                k != bi && k != body_i && match &b.term {
                    crate::hir::Terminator::Return(v) => *v == idx_v,
                    crate::hir::Terminator::Jump { args, .. } => args.contains(&idx_v),
                    crate::hir::Terminator::Branch { cond, then_args, else_args, .. } => {
                        *cond == idx_v || then_args.contains(&idx_v) || else_args.contains(&idx_v)
                    }
                    _ => false,
                }
            });
            if idx_used_outside {
                continue;
            }
            // Synthesize a clean deopt state at `bi.bc_pc` from `pre_args` + `block_param_bc_regs[bi]`!
            let mut rmap = Vec::new();
            if let Some(bc_regs) = hir.block_param_bc_regs.get(bi) {
                for (&bc_r, &arg) in bc_regs.iter().zip(pre_args.iter()) {
                    rmap.push((bc_r, arg));
                }
            }
            // Include any live entry/preheader values referenced by `body_i`'s deopt state (like `buf`!)
            if let Some(body_deopt) = hir.blocks[body_i]
                .insts
                .iter()
                .filter_map(|&id| crate::rules::inst_deopt_id(&hir.insts[id.0 as usize].op))
                .next()
            {
                for &(r, v) in &hir.deopts[body_deopt as usize].reg_map {
                    if !rmap.iter().any(|&(er, _)| er == r)
                        && !hir.blocks[bi].params.contains(&v)
                        && !hir.blocks[body_i].insts.iter().any(|&id| hir.insts[id.0 as usize].val == v)
                    {
                        rmap.push((r, v));
                    }
                }
            }
            let deopt_id = hir.add_deopt(crate::hir::DeoptState {
                bc_pc: hir.blocks[bi].bc_pc,
                reg_map: rmap,
            });
            // Emit `SumU8RangeFast` in `pre_i`, rewrite all post-loop uses of `sum_phi` -> `simd_sum`,
            // and redirect `pre_i` directly to `else_bb`!
            let ppc = hir.blocks[pre_i].bc_pc;
            let simd_sum = hir.emit(
                pre_id,
                ppc,
                crate::hir::ValueType::UNBOXED_F64,
                HirOp::SumU8RangeFast {
                    data_ptr: dp,
                    len: len_v,
                    deopt: deopt_id,
                },
            );
            let mut rep = vec![None; hir.val_to_inst.len()];
            rep[sum_phi.0 as usize] = Some(simd_sum);
            apply_replacements(hir, &rep);
            for &iid in &hir.blocks[bi].insts {
                hir.insts[iid.0 as usize].dead = true;
            }
            for &iid in &hir.blocks[body_i].insts {
                hir.insts[iid.0 as usize].dead = true;
            }
            hir.blocks[bi].insts.clear();
            hir.blocks[body_i].insts.clear();
            hir.blocks[pre_i].term = crate::hir::Terminator::Jump {
                target: else_bb,
                args: Vec::new(),
                is_backedge: false,
            };
            hir.recompute_preds();
            eliminate_dead_insts(hir);
        }
    }
}
