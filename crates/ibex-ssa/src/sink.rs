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

    // Also forbid sinking across any non-inlined call (cannot materialize during callee execution).
    // If a candidate appears in a `DeoptState` attached to a `Call`/`CallProp`, treat as escaped.
    for inst in &hir.insts {
        if inst.dead {
            continue;
        }
        if let HirOp::Call { deopt, .. } | HirOp::CallProp { deopt, .. } = inst.op {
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
