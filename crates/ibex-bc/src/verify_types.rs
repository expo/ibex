//! Control-flow and register type analysis pass for `.ibc` bytecode verification.

use super::*;

#[path = "verify_state.rs"]
#[cfg_attr(test, allow(dead_code))]
pub(super) mod state;
pub(super) use state::AnalyzeScratch;
use state::{
    ANALYZE_SCRATCH, AnalyzeScratchGuard, FastRegType, OperandChecks, RegColumns, RegMasks,
    RegState, TAG_CELL, TAG_CLOSURE_SMALL, TAG_CONST_STR, WideTypePool,
};

#[derive(Clone, Copy)]
pub(super) struct DemandMap<'a> {
    local: Option<&'a FxU32Map<CachedDemands>>,
    cache: Option<&'a VerifyCache>,
}

impl<'a> DemandMap<'a> {
    const EMPTY: Self = Self {
        local: None,
        cache: None,
    };

    #[cfg(test)]
    pub(super) const fn with_cache(cache: &'a VerifyCache) -> Self {
        Self {
            local: None,
            cache: Some(cache),
        }
    }

    #[inline(always)]
    fn get(&self, fn_id: u32) -> Option<UpvalDemands> {
        if let Some(m) = self.local
            && let Some(e) = m.get(&fn_id)
        {
            return Some(e.demands);
        }
        self.cache.and_then(|c| c.get(fn_id))
    }
}

pub(super) fn is_closure_initialized(
    fn_id: u32,
    cell_init: UpvalMask,
    child_demands: DemandMap<'_>,
) -> bool {
    let req = child_demands.get(fn_id).unwrap_or_default().cell;
    req.is_subset_of(cell_init)
}

fn join_distinct_reg_types(
    a: RegType,
    b: RegType,
    child_demands: DemandMap<'_>,
) -> RegType {
    debug_assert_ne!(a, b);
    let a_init = match a {
        RegType::Closure {
            fn_id, cell_init, ..
        } => is_closure_initialized(fn_id, cell_init, child_demands),
        _ => true,
    };
    let b_init = match b {
        RegType::Closure {
            fn_id, cell_init, ..
        } => is_closure_initialized(fn_id, cell_init, child_demands),
        _ => true,
    };
    join_reg_type_core(a, b, a_init, b_init)
}

/// Fast Pass-4 entry when `decoded` borrows `STRUCT_SCRATCH` directly and every
/// referenced child closure (if any) is already present in `cache`.
pub(super) fn analyze_single_borrowed(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedView<'_>,
    cache: Option<&VerifyCache>,
) -> Result<UpvalDemands, VerifyError> {
    ANALYZE_SCRATCH.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = AnalyzeScratchGuard(&mut borrowed);
            analyze_single_borrowed_with_scratch(module, func_id, decoded, cache, guard.0)
        } else {
            let mut local = AnalyzeScratch::default();
            analyze_single_borrowed_with_scratch(module, func_id, decoded, cache, &mut local)
        }
    })
}

pub(super) fn analyze_single_borrowed_with_scratch(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedView<'_>,
    cache: Option<&VerifyCache>,
    scratch: &mut AnalyzeScratch,
) -> Result<UpvalDemands, VerifyError> {
    let dm = DemandMap { local: None, cache };
    analyze_fn_types(module, func_id, decoded, dm, true, scratch)
}

const TD_COMPLETE: u8 = 1;
const TD_IN_WL: u8 = 2;

/// Pass 4: Prove heap-operand and closure-layout invariants across all reachable paths.
pub(super) fn verify_heap_operands(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedFunction,
    mut cache: Option<&mut VerifyCache>,
) -> Result<UpvalDemands, VerifyError> {
    if !decoded.meta.needs_type_analysis {
        if decoded.meta.num_upvalues > 0
            && let Some(c) = cache.as_deref_mut()
        {
            c.set(func_id, UpvalDemands::default(), false);
        }
        return Ok(UpvalDemands::default());
    }
    ANALYZE_SCRATCH.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = AnalyzeScratchGuard(&mut borrowed);
            verify_heap_operands_with_scratch(module, func_id, decoded, cache, guard.0)
        } else {
            let mut local = AnalyzeScratch::default();
            verify_heap_operands_with_scratch(module, func_id, decoded, cache, &mut local)
        }
    })
}

pub(super) fn verify_heap_operands_with_scratch(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedFunction,
    mut cache: Option<&mut VerifyCache>,
    scratch: &mut AnalyzeScratch,
) -> Result<UpvalDemands, VerifyError> {
    let mut used_in_place = false;
    match verify_heap_operands_impl(
        module,
        func_id,
        decoded,
        cache.as_deref_mut(),
        scratch,
        true,
        &mut used_in_place,
    ) {
        Ok(demands) => Ok(demands),
        Err(_) if used_in_place => {
            // Replay in canonical BFS + reverse-fn_id worklist order so invalid
            // bytecode produces identical error-kind precedence without paying
            // clone cost on valid modules.
            let mut replay_flag = false;
            verify_heap_operands_impl(
                module,
                func_id,
                decoded,
                cache,
                scratch,
                false,
                &mut replay_flag,
            )
        }
        Err(err) => Err(err),
    }
}

fn verify_heap_operands_impl(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedFunction,
    cache: Option<&mut VerifyCache>,
    scratch: &mut AnalyzeScratch,
    allow_in_place: bool,
    used_in_place: &mut bool,
) -> Result<UpvalDemands, VerifyError> {
    let mut child_demands: FxU32Map<CachedDemands> = FxU32Map::default();
    let mut newly_converged: Vec<(u32, CachedDemands)> = Vec::new();
    let mut reaches_root = false;
    if !decoded.closure_targets.is_empty() {
        // Discover reachable uncached closure targets that declare upvalues and compute their
        // upvalue-kind demands to a monotone fixpoint using a bottom-up dependency worklist.
        let mut target_decoded: FxU32Map<(DecodedFunction, u8)> = FxU32Map::default();
        let mut dependents: FxU32Map<Vec<u32>> = FxU32Map::default();
        let mut queue: VecDeque<u32> = VecDeque::new();
        for &tid in &decoded.closure_targets {
            if tid == func_id {
                reaches_root = true;
                if decoded.meta.num_upvalues > 0 {
                    dependents.entry(func_id).or_default().push(func_id);
                }
                continue;
            }
            if !module.function_num_upvalues(tid).is_some_and(|n| n > 0) {
                continue;
            }
            if decoded.meta.num_upvalues > 0 {
                dependents.entry(tid).or_default().push(func_id);
            }
            if cache.as_deref().is_some_and(|c| c.get(tid).is_some()) {
                continue;
            }
            queue.push_back(tid);
        }
        while let Some(tid) = queue.pop_front() {
            if tid == func_id {
                reaches_root = true;
                continue;
            }
            if target_decoded.contains_key(&tid)
                || child_demands.contains_key(&tid)
                || cache.as_deref().is_some_and(|c| c.get(tid).is_some())
            {
                continue;
            }
            // Borrow `STRUCT_SCRATCH` to decode `tid`; when `allow_in_place` is set, resolve
            // leaf/ready children immediately in place without cloning `DecodedFunction`.
            let owned: Option<DecodedFunction> =
                with_verified_structure(module, tid, |td_meta, td_scratch| {
                    if allow_in_place {
                        if !td_meta.needs_type_analysis {
                            *used_in_place = true;
                            let entry = CachedDemands {
                                demands: UpvalDemands::default(),
                                verified_child: true,
                            };
                            child_demands.insert(tid, entry);
                            if cache.is_some() {
                                newly_converged.push((tid, entry));
                            }
                            return Ok(None);
                        }
                        let all_resolved = td_scratch.closure_targets.iter().all(|&sub| {
                            sub != func_id
                                && (child_demands.contains_key(&sub)
                                    || cache.as_deref().is_some_and(|c| c.get(sub).is_some()))
                        });
                        if all_resolved {
                            let dm = if td_scratch.closure_targets.is_empty() {
                                DemandMap::EMPTY
                            } else {
                                DemandMap {
                                    local: Some(&child_demands),
                                    cache: cache.as_deref(),
                                }
                            };
                            let ready = cache.is_some()
                                && td_scratch.closure_targets.iter().all(|target| {
                                    child_demands
                                        .get(target)
                                        .is_some_and(|e| e.verified_child)
                                        || cache.as_deref().is_some_and(|c| c.verified_child(*target))
                                });
                            let view = td_scratch.as_view(td_meta, module);
                            let mut complete = false;
                            let analyzed =
                                match analyze_fn_types(module, tid, &view, dm, ready, scratch) {
                                    Ok(d) => {
                                        complete = ready;
                                        Some(d)
                                    }
                                    Err(error) if ready && error.kind == "inst.closure_uninit" => {
                                        analyze_fn_types(module, tid, &view, dm, false, scratch).ok()
                                    }
                                    // Preserve exact structural-first and reverse-fn_id Pass-4 error
                                    // precedence on invalid bytecode by deferring failing children to
                                    // the full discovery + sorted worklist pass.
                                    Err(_) => None,
                                };
                            if let Some(demands) = analyzed {
                                *used_in_place = true;
                                let entry = CachedDemands {
                                    demands,
                                    verified_child: complete,
                                };
                                child_demands.insert(tid, entry);
                                if cache.is_some() {
                                    newly_converged.push((tid, entry));
                                }
                                return Ok(None);
                            }
                        }
                    }
                    Ok(Some(td_scratch.clone_decoded(td_meta)))
                })?;
            let Some(td) = owned else { continue };
            for &sub in &td.closure_targets {
                if sub == func_id {
                    reaches_root = true;
                    dependents.entry(func_id).or_default().push(tid);
                } else if module.function_num_upvalues(sub).is_some_and(|n| n > 0) {
                    dependents.entry(sub).or_default().push(tid);
                    if !target_decoded.contains_key(&sub)
                        && !child_demands.contains_key(&sub)
                        && !cache.as_deref().is_some_and(|c| c.get(sub).is_some())
                    {
                        queue.push_back(sub);
                    }
                }
            }
            target_decoded.insert(tid, (td, 0));
        }

        // Worklist fixpoint seeded in reverse fn_id order (inner closures first -> 1 pass on DAGs).
        if !target_decoded.is_empty() || (decoded.meta.num_upvalues > 0 && reaches_root) {
            let mut ids: Vec<u32> = target_decoded.keys().copied().collect();
            ids.sort_unstable_by(|a, b| b.cmp(a));
            let mut root_in_wl = false;
            if decoded.meta.num_upvalues > 0 && reaches_root {
                ids.push(func_id);
                root_in_wl = true;
            }
            let mut wl: VecDeque<u32> = VecDeque::with_capacity(ids.len());
            for &id in &ids {
                wl.push_back(id);
                if let Some((_, flags)) = target_decoded.get_mut(&id) {
                    *flags |= TD_IN_WL;
                }
            }
            while let Some(id) = wl.pop_front() {
                if id == func_id {
                    root_in_wl = false;
                } else if let Some((_, flags)) = target_decoded.get_mut(&id) {
                    *flags &= !TD_IN_WL;
                }
                let d = if id == func_id {
                    decoded
                } else {
                    &target_decoded[&id].0
                };
                // @ref LLP 0007.012#2.3 — only certify a subtree bottom-up.
                // A cycle or unfinished dependency keeps the ordinary demand pass.
                let ready = !reaches_root
                    && cache.is_some()
                    && d.closure_targets.iter().all(|target| {
                        target_decoded
                            .get(target)
                            .is_some_and(|(_, f)| (*f & TD_COMPLETE) != 0)
                            || child_demands
                                .get(target)
                                .is_some_and(|e| e.verified_child)
                            || cache.as_deref().is_some_and(|c| c.verified_child(*target))
                    });
                let dm = DemandMap {
                    local: Some(&child_demands),
                    cache: cache.as_deref(),
                };
                let d_view = d.as_view(module);
                let cur = match analyze_fn_types(module, id, &d_view, dm, ready, scratch) {
                    Ok(demands) => {
                        if ready && let Some((_, flags)) = target_decoded.get_mut(&id) {
                            *flags |= TD_COMPLETE;
                        }
                        demands
                    }
                    // Delay incomplete-closure diagnostics until first entry, as before.
                    Err(error) if ready && error.kind == "inst.closure_uninit" => {
                        analyze_fn_types(module, id, &d_view, dm, false, scratch)?
                    }
                    Err(error) => return Err(error),
                };
                let prev = child_demands
                    .get(&id)
                    .map(|e| e.demands)
                    .unwrap_or_default();
                let next = prev.union(cur);
                if !next.cell.bitand(next.value).is_empty() {
                    return Err(VerifyError::new(
                        "inst.upval_type",
                        format!("fn {id}: upvalue demanded as both cell and value"),
                    ));
                }
                if next != prev {
                    child_demands.insert(
                        id,
                        CachedDemands {
                            demands: next,
                            verified_child: false,
                        },
                    );
                    if let Some(deps) = dependents.get(&id) {
                        for &dep in deps {
                            if dep == func_id {
                                if !root_in_wl {
                                    root_in_wl = true;
                                    wl.push_back(dep);
                                }
                            } else if let Some((_, flags)) = target_decoded.get_mut(&dep)
                                && (*flags & TD_IN_WL) == 0
                            {
                                *flags |= TD_IN_WL;
                                wl.push_back(dep);
                            }
                        }
                    }
                }
            }
            if cache.is_some() {
                newly_converged.reserve(target_decoded.len());
                for (&tid, (_, flags)) in &target_decoded {
                    newly_converged.push((
                        tid,
                        CachedDemands {
                            demands: child_demands
                                .get(&tid)
                                .map(|e| e.demands)
                                .unwrap_or_default(),
                            verified_child: (*flags & TD_COMPLETE) != 0,
                        },
                    ));
                }
            }
        }
    }

    let dm = DemandMap {
        local: (!child_demands.is_empty()).then_some(&child_demands),
        cache: cache.as_deref(),
    };
    let root_view = decoded.as_view(module);
    let my_demands = analyze_fn_types(module, func_id, &root_view, dm, true, scratch)?;
    if let Some(c) = cache {
        for (tid, entry) in newly_converged {
            c.set(tid, entry.demands, entry.verified_child && !reaches_root);
        }
        if decoded.meta.num_upvalues > 0 {
            c.set(func_id, my_demands, false);
        }
    }
    Ok(my_demands)
}

fn analyze_fn_types(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedView<'_>,
    child_demands: DemandMap<'_>,
    enforce_complete: bool,
    scratch: &mut AnalyzeScratch,
) -> Result<UpvalDemands, VerifyError> {
    if !decoded.needs_type_analysis {
        return Ok(UpvalDemands::default());
    }
    if !decoded.has_jumps && decoded.handlers.is_empty() {
        analyze_fn_types_inner::<true, true>(
            module,
            func_id,
            decoded,
            child_demands,
            enforce_complete,
            scratch,
        )
    } else if decoded.num_regs <= 64 {
        analyze_fn_types_inner::<false, true>(
            module,
            func_id,
            decoded,
            child_demands,
            enforce_complete,
            scratch,
        )
    } else {
        analyze_fn_types_inner::<false, false>(
            module,
            func_id,
            decoded,
            child_demands,
            enforce_complete,
            scratch,
        )
    }
}

fn analyze_fn_types_inner<const SINGLE_BLOCK: bool, const NARROW_REGS: bool>(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedView<'_>,
    child_demands: DemandMap<'_>,
    enforce_complete: bool,
    scratch: &mut AnalyzeScratch,
) -> Result<UpvalDemands, VerifyError> {
    let code = decoded.code;
    let n_insts = decoded.inst_pcs.len();
    let nr = decoded.num_regs;
    let nl = decoded.num_leaders;
    let leader_states = &mut scratch.leader_states;
    let leader_masks = &mut scratch.leader_masks;
    let leader_masks_narrow = &mut scratch.leader_masks_narrow;
    let leader_visited = &mut scratch.leader_visited;
    let in_worklist = &mut scratch.in_worklist;
    let worklist = &mut scratch.worklist;
    let wide = &mut scratch.wide_types;
    wide.clear();
    if !SINGLE_BLOCK {
        worklist.clear();
        // @ref LLP 0007.012#23-per-module-upvaldemands-cache--sparse-bitset-dataflow-verifyrs-modules_rtrs — only masked registers are live in reused snapshots
        leader_states.reset(nr, nl);
        if NARROW_REGS {
            leader_masks_narrow.clear();
            leader_masks_narrow.resize(nl, (0u64, 0u64));
        } else {
            leader_masks.clear();
            leader_masks.resize(nl, RegMasks::default());
        }
        leader_visited.clear();
        leader_visited.resize(nl, false);
        in_worklist.clear();
        in_worklist.resize(nl, false);
        leader_visited[0] = true;
        in_worklist[0] = true;
        worklist.push_back(0usize);
    }
    let mut my_demands = UpvalDemands::default();
    let mut state = RegState::<NARROW_REGS>::reset(
        &mut scratch.state_regs,
        &mut scratch.initial,
        nr,
        SINGLE_BLOCK,
    );

    let join_into = |target_idx: usize,
                     incoming: &RegState<'_, NARROW_REGS>,
                     leader_states: &mut RegColumns,
                     leader_masks: &mut [RegMasks],
                     leader_masks_narrow: &mut [(u64, u64)],
                     leader_visited: &mut [bool],
                     in_worklist: &mut [bool],
                     worklist: &mut VecDeque<usize>,
                     wide: &mut WideTypePool| {
        debug_assert!(!SINGLE_BLOCK, "join_into called on single_block function");
        let lid = decoded.leader_id[target_idx] as usize;
        if NARROW_REGS {
            if !leader_visited[lid] {
                leader_visited[lid] = true;
                let inc_na = incoming.masks.non_any[0];
                let inc_rem = incoming.masks.remembered[0];
                leader_masks_narrow[lid] = (inc_na, inc_rem);
                let mut m = inc_na & !inc_rem;
                while m != 0 {
                    let r = m.trailing_zeros() as usize;
                    leader_states.set(r, lid, incoming.regs[r]);
                    m &= m - 1;
                }
                if !in_worklist[lid] {
                    in_worklist[lid] = true;
                    worklist.push_back(target_idx);
                }
            } else {
                let (dm, known) = &mut leader_masks_narrow[lid];
                let identical = *known & incoming.masks.remembered[0];
                let mut active = (*dm | incoming.masks.non_any[0]) & !identical;
                if active == 0 {
                    return;
                }
                let mut changed = false;
                while active != 0 {
                    let r = active.trailing_zeros() as usize;
                    active &= active - 1;
                    let bit = 1u64 << r;
                    let old = if *known & bit != 0 {
                        incoming.initial[r].expect("remembered register").fast_ty()
                    } else if *dm & bit != 0 {
                        leader_states.get(r, lid)
                    } else {
                        FastRegType::ANY
                    };
                    let new = incoming.regs[r];
                    if old == new {
                        continue;
                    }
                    let old_rt = old.to_reg_type(wide);
                    let new_rt = new.to_reg_type(wide);
                    if old_rt == new_rt {
                        continue;
                    }
                    let joined = join_distinct_reg_types(old_rt, new_rt, child_demands);
                    if joined != old_rt {
                        *known &= !bit;
                        if matches!(joined, RegType::Any) {
                            *dm &= !bit;
                        } else {
                            let jfast = FastRegType::from_reg_type(joined, wide);
                            leader_states.set(r, lid, jfast);
                            *dm |= bit;
                        }
                        changed = true;
                    }
                }
                if changed && !in_worklist[lid] {
                    in_worklist[lid] = true;
                    worklist.push_back(target_idx);
                }
            }
            return;
        }
        if !leader_visited[lid] {
            leader_visited[lid] = true;
            leader_masks[lid] = incoming.masks;
            for w in 0..nr.div_ceil(64) {
                let mut m = incoming.masks.non_any[w] & !incoming.masks.remembered[w];
                while m != 0 {
                    let r = (w << 6) | (m.trailing_zeros() as usize);
                    leader_states.set(r, lid, incoming.regs[r]);
                    m &= m - 1;
                }
            }
            if !in_worklist[lid] {
                in_worklist[lid] = true;
                worklist.push_back(target_idx);
            }
        } else {
            let RegMasks { non_any: dst_mask, remembered: known } = &mut leader_masks[lid];
            let mut changed = false;
            for (w, dm) in dst_mask[..nr.div_ceil(64)].iter_mut().enumerate() {
                // Two remembered bits imply identical values. A one-sided
                // bit still needs the ordinary join, including against Any.
                let identical = known[w] & incoming.masks.remembered[w];
                let mut active = (*dm | incoming.masks.non_any[w]) & !identical;
                while active != 0 {
                    let b = active.trailing_zeros() as usize;
                    let r = (w << 6) | b;
                    active &= active - 1;
                    // The flat slot is valid only for a non-Any type
                    // without a remembered bit in this snapshot.
                    let bit = 1u64 << b;
                    let old = if known[w] & bit != 0 {
                        incoming.initial[r].expect("remembered register").fast_ty()
                    } else if *dm & bit != 0 {
                        leader_states.get(r, lid)
                    } else {
                        FastRegType::ANY
                    };
                    let new = incoming.regs[r];
                    if old == new {
                        continue;
                    }
                    let old_rt = old.to_reg_type(wide);
                    let new_rt = new.to_reg_type(wide);
                    if old_rt == new_rt {
                        continue;
                    }
                    let joined = join_distinct_reg_types(old_rt, new_rt, child_demands);
                    if joined != old_rt {
                        known[w] &= !bit;
                        if matches!(joined, RegType::Any) {
                            *dm &= !bit;
                        } else {
                            let jfast = FastRegType::from_reg_type(joined, wide);
                            leader_states.set(r, lid, jfast);
                            *dm |= bit;
                        }
                        changed = true;
                    }
                }
            }
            if changed && !in_worklist[lid] {
                in_worklist[lid] = true;
                worklist.push_back(target_idx);
            }
        }
    };

    let checks = OperandChecks {
        func_id,
        child_demands,
        enforce_complete,
    };
    let mut single_done = false;
    loop {
        let mut idx = if SINGLE_BLOCK {
            if single_done {
                break;
            }
            single_done = true;
            0usize
        } else {
            let Some(i) = worklist.pop_front() else {
                break;
            };
            let lid = decoded.leader_id[i] as usize;
            in_worklist[lid] = false;
            if NARROW_REGS {
                state.load_from_narrow(leader_states, lid, leader_masks_narrow[lid]);
            } else {
                state.load_from(leader_states, lid, leader_masks[lid]);
            }
            i
        };
        let mut pc = if SINGLE_BLOCK {
            0usize
        } else {
            decoded.inst_pcs[idx] as usize
        };
        loop {
            let meta4 = verify_specs::PASS4_META[code[pc] as usize];
            let op = meta4.op;
            let len = meta4.byte_len as usize;
            let ins = &code[pc..pc + len];

            // Propagate exception edges from pre-instruction state for instructions that can
            // throw a catchable JS exception. Strictly infallible opcodes (e.g. GetUpval,
            // SetClosureUpval, Mov, Load*, Jmp*) cannot enter a catch handler mid-initialization.
            if !SINGLE_BLOCK && !decoded.handlers.is_empty() && meta4.can_throw != 0 {
                for &(ts, te, hidx, exc_reg) in decoded.handlers {
                    if pc >= ts && pc < te {
                        let prev = state.get(exc_reg as usize);
                        state.set::<SINGLE_BLOCK>(exc_reg as usize, FastRegType::ANY);
                        join_into(
                            hidx,
                            &state,
                            leader_states,
                            leader_masks,
                            leader_masks_narrow,
                            leader_visited,
                            in_worklist,
                            worklist,
                            wide,
                        );
                        state.set::<SINGLE_BLOCK>(exc_reg as usize, prev);
                    }
                }
            }

            let mut jump_target: Option<usize> = None;
            let mut falls_through = true;

            match op {
                Opcode::RetUndef | Opcode::ThrowError | Opcode::ThrowError8 => {
                    falls_through = false;
                }
                Opcode::Ret | Opcode::Throw => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    falls_through = false;
                }
                Opcode::LoadUndef
                | Opcode::LoadNull
                | Opcode::LoadTrue
                | Opcode::LoadFalse
                | Opcode::LoadZero
                | Opcode::LoadOne
                | Opcode::LoadThis
                | Opcode::LoadI8
                | Opcode::LoadI16
                | Opcode::LoadI32
                | Opcode::LoadConstF64
                | Opcode::GetGlobalById
                | Opcode::GetGlobalById8
                | Opcode::LoadGlobal
                | Opcode::NewArray
                | Opcode::NewArray8
                | Opcode::NewArrayWithBuffer
                | Opcode::NewArrayWithBuffer8 => {
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::LoadStr | Opcode::LoadStr16 | Opcode::LoadStr8 => {
                    if decoded.has_cap_resolve {
                        let sid = match op {
                            Opcode::LoadStr => rd_u32(ins, 2),
                            Opcode::LoadStr16 => rd_u16(ins, 2) as u32,
                            Opcode::LoadStr8 => ins[2] as u32,
                            _ => unreachable!(),
                        };
                        state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::const_str(sid));
                    } else {
                        state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                    }
                }
                Opcode::NewObject
                | Opcode::NewObjectWithBuffer
                | Opcode::NewObjectWithBuffer8 => {
                    state.set::<SINGLE_BLOCK>(
                        ins[1] as usize,
                        if decoded.has_put_own_by_slot {
                            FastRegType::OBJECT
                        } else {
                            FastRegType::ANY
                        },
                    );
                }
                Opcode::NewObjectWithProto => {
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(
                        ins[1] as usize,
                        if decoded.has_put_own_by_slot {
                            FastRegType::OBJECT
                        } else {
                            FastRegType::ANY
                        },
                    );
                }
                Opcode::Mov => {
                    let src_ty = state.get(ins[2] as usize);
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, src_ty);
                }
                Opcode::IncDec
                | Opcode::Neg
                | Opcode::BitNot
                | Opcode::Not
                | Opcode::TypeOf
                | Opcode::GetLength
                | Opcode::AddI8N
                | Opcode::BitAndI8N
                | Opcode::ShlI8
                | Opcode::ShrI8
                | Opcode::UShrI8
                | Opcode::BitAndU16N
                | Opcode::GetById
                | Opcode::GetById8
                | Opcode::DeleteById
                | Opcode::IterOpen
                | Opcode::GetByIdx
                | Opcode::GetByIdx16
                | Opcode::Call0
                | Opcode::CallProp0
                | Opcode::CallProp0_8 => {
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::Add
                | Opcode::AddN
                | Opcode::Sub
                | Opcode::SubN
                | Opcode::Mul
                | Opcode::MulN
                | Opcode::Div
                | Opcode::DivN
                | Opcode::Mod
                | Opcode::BitAnd
                | Opcode::BitOr
                | Opcode::BitXor
                | Opcode::Shl
                | Opcode::Shr
                | Opcode::UShr
                | Opcode::Eq
                | Opcode::Neq
                | Opcode::StrictEq
                | Opcode::StrictNeq
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::GetByVal
                | Opcode::DeleteByVal
                | Opcode::InstanceOf
                | Opcode::In
                | Opcode::Call1
                | Opcode::CallProp1
                | Opcode::CallProp1_8
                | Opcode::CallThis0 => {
                    let t1 = state.get(ins[2] as usize);
                    let t2 = state.get(ins[3] as usize);
                    if (t1.tag | t2.tag) >= TAG_CELL {
                        checks.js(pc, t1, wide, &mut my_demands)?;
                        checks.js(pc, t2, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::Call2 | Opcode::CallProp2 | Opcode::CallProp2_8 | Opcode::CallThis1 => {
                    let t1 = state.get(ins[2] as usize);
                    let t2 = state.get(ins[3] as usize);
                    let t3 = state.get(ins[4] as usize);
                    if (t1.tag | t2.tag | t3.tag) >= TAG_CELL {
                        checks.js(pc, t1, wide, &mut my_demands)?;
                        checks.js(pc, t2, wide, &mut my_demands)?;
                        checks.js(pc, t3, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::Call3 | Opcode::CallThis2 => {
                    let t1 = state.get(ins[2] as usize);
                    let t2 = state.get(ins[3] as usize);
                    let t3 = state.get(ins[4] as usize);
                    let t4 = state.get(ins[5] as usize);
                    if (t1.tag | t2.tag | t3.tag | t4.tag) >= TAG_CELL {
                        checks.js(pc, t1, wide, &mut my_demands)?;
                        checks.js(pc, t2, wide, &mut my_demands)?;
                        checks.js(pc, t3, wide, &mut my_demands)?;
                        checks.js(pc, t4, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::PutGlobalById
                | Opcode::PutGlobalById8
                | Opcode::IterClose
                | Opcode::RequireObject => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                }
                Opcode::ArrayPush
                | Opcode::PutById
                | Opcode::PutById8
                | Opcode::PutByIdx
                | Opcode::PutByIdx16 => {
                    let t1 = state.get(ins[1] as usize);
                    let t2 = state.get(ins[2] as usize);
                    if (t1.tag | t2.tag) >= TAG_CELL {
                        checks.js(pc, t1, wide, &mut my_demands)?;
                        checks.js(pc, t2, wide, &mut my_demands)?;
                    }
                }
                Opcode::DefineOwn | Opcode::PutByVal => {
                    let t1 = state.get(ins[1] as usize);
                    let t2 = state.get(ins[2] as usize);
                    let t3 = state.get(ins[3] as usize);
                    if (t1.tag | t2.tag | t3.tag) >= TAG_CELL {
                        checks.js(pc, t1, wide, &mut my_demands)?;
                        checks.js(pc, t2, wide, &mut my_demands)?;
                        checks.js(pc, t3, wide, &mut my_demands)?;
                    }
                }
                Opcode::NewRestArray => {
                    // NewRestArray reads incoming frame slots `fp->regs[start..fp->argc]`, where
                    // `argc` can exceed `num_params` and reach any frame register >= `start`.
                    // Prove no `UpvalCell` or uninitialized closure can leak into the rest array.
                    let start = (ins[2] as usize).min(decoded.num_regs);
                    for &ty in &state.regs[start..decoded.num_regs] {
                        checks.js(pc, ty, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::PutOwnBySlot => {
                    let obj_ty = state.get(ins[1] as usize);
                    if !is_valid_put_own_by_slot_obj(obj_ty.to_reg_type(wide)) {
                        return Err(VerifyError::new(
                            "inst.object_type",
                            format!(
                                "fn {func_id} pc {pc}: PutOwnBySlot requires verified ordinary object"
                            ),
                        ));
                    }
                    checks.js(pc, state.get(ins[3] as usize), wide, &mut my_demands)?;
                }
                Opcode::Jmp if !SINGLE_BLOCK => {
                    let rel = i16::from_le_bytes([ins[1], ins[2]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::Jmp8 if !SINGLE_BLOCK => {
                    let rel = (ins[1] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::Jmp32 if !SINGLE_BLOCK => {
                    let rel = i32::from_le_bytes([ins[1], ins[2], ins[3], ins[4]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::JTrue | Opcode::JFalse | Opcode::JNullish | Opcode::JNotNullish
                    if !SINGLE_BLOCK =>
                {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    let rel = i16::from_le_bytes([ins[2], ins[3]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JTrue8 | Opcode::JFalse8 | Opcode::JNullish8 | Opcode::JNotNullish8
                    if !SINGLE_BLOCK =>
                {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    let rel = (ins[2] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JLess | Opcode::JLessN | Opcode::JLeN | Opcode::JStrictEq | Opcode::JStrictNeq
                    if !SINGLE_BLOCK =>
                {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    let tgt = ((pc as isize) + i16::from_le_bytes([ins[3], ins[4]]) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JLess8 | Opcode::JLessN8 | Opcode::JLeN8 | Opcode::JStrictEq8 | Opcode::JStrictNeq8
                    if !SINGLE_BLOCK =>
                {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    let tgt = ((pc as isize) + (ins[3] as i8) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JStrictEqI8 | Opcode::JStrictNeqI8 | Opcode::JTypeOf if !SINGLE_BLOCK => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    let tgt = ((pc as isize) + i16::from_le_bytes([ins[3], ins[4]]) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JStrictEqI8_8 | Opcode::JStrictNeqI8_8 | Opcode::JTypeOf8 if !SINGLE_BLOCK => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    let tgt = ((pc as isize) + (ins[3] as i8) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IncAndJLessN if !SINGLE_BLOCK => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                    let rel = i16::from_le_bytes([ins[3], ins[4]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IncAndJLessN8 if !SINGLE_BLOCK => {
                    checks.js(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                    let rel = (ins[3] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IterNext | Opcode::IterNext8 if !SINGLE_BLOCK => {
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), wide, &mut my_demands)?;
                    let rel = if op == Opcode::IterNext {
                        i16::from_le_bytes([ins[4], ins[5]]) as isize
                    } else {
                        (ins[4] as i8) as isize
                    };
                    let tgt = ((pc as isize) + rel) as usize;
                    // On the taken (`done`) edge, C dispatch & AOT jump WITHOUT writing `dst`.
                    // Join the pre-write `state` into `tidx` so internal cells/uninit closures
                    // in `dst` cannot be silently coerced to `RegType::Any` along the taken edge.
                    join_into(
                        decoded.boundaries.index(tgt).unwrap(),
                        &state,
                        leader_states,
                        leader_masks,
                        leader_masks_narrow,
                        leader_visited,
                        in_worklist,
                        worklist,
                        wide,
                    );
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::Jmp
                | Opcode::Jmp8
                | Opcode::Jmp32
                | Opcode::JTrue
                | Opcode::JFalse
                | Opcode::JNullish
                | Opcode::JNotNullish
                | Opcode::JTrue8
                | Opcode::JFalse8
                | Opcode::JNullish8
                | Opcode::JNotNullish8
                | Opcode::JLess
                | Opcode::JLessN
                | Opcode::JLeN
                | Opcode::JStrictEq
                | Opcode::JStrictNeq
                | Opcode::JLess8
                | Opcode::JLessN8
                | Opcode::JLeN8
                | Opcode::JStrictEq8
                | Opcode::JStrictNeq8
                | Opcode::JStrictEqI8
                | Opcode::JStrictNeqI8
                | Opcode::JTypeOf
                | Opcode::JStrictEqI8_8
                | Opcode::JStrictNeqI8_8
                | Opcode::JTypeOf8
                | Opcode::IncAndJLessN
                | Opcode::IncAndJLessN8
                | Opcode::IterNext
                | Opcode::IterNext8 => {
                    unreachable!("jump opcode in single-block function");
                }
                Opcode::NewCell => {
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::CELL);
                }
                Opcode::LoadCell => {
                    checks.cell(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::StoreCell => {
                    checks.cell(pc, state.get(ins[1] as usize), wide, &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), wide, &mut my_demands)?;
                }
                Opcode::GetUpval => {
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::upval(ins[2]));
                }
                Opcode::GetUpvals => {
                    let dst = ins[1] as usize;
                    let start = ins[2] as usize;
                    for i in 0..(ins[3] as usize) {
                        state.set::<SINGLE_BLOCK>(dst + i, FastRegType::upval((start + i) as u8));
                    }
                }
                Opcode::NewClosure
                | Opcode::NewClosure0
                | Opcode::NewClosure0_8
                | Opcode::NewClosure8 => {
                    let (target_fn, nuv) = match op {
                        Opcode::NewClosure => (rd_u16(ins, 2) as u32, ins[4]),
                        Opcode::NewClosure0 => (rd_u16(ins, 2) as u32, 0),
                        Opcode::NewClosure0_8 => (ins[2] as u32, 0),
                        Opcode::NewClosure8 => (ins[2] as u32, ins[3]),
                        _ => unreachable!(),
                    };
                    let cl = FastRegType::closure(target_fn, nuv, UpvalMask::default(), wide);
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, cl);
                }
                Opcode::NewClosure1 | Opcode::NewClosure1_8 => {
                    let (target_fn, uv_reg) = if op == Opcode::NewClosure1 {
                        (rd_u16(ins, 2) as u32, ins[4] as usize)
                    } else {
                        (ins[2] as u32, ins[3] as usize)
                    };
                    let uv_ty = state.get(uv_reg);
                    let req = child_demands.get(target_fn).unwrap_or_default();
                    let mut cell_lo = 0u32;
                    if req.cell.contains(0) {
                        checks.cell(pc, uv_ty, wide, &mut my_demands)?;
                        cell_lo = 1;
                    } else if req.value.contains(0) {
                        checks.js(pc, uv_ty, wide, &mut my_demands)?;
                    } else {
                        checks.capture(pc, uv_ty, wide)?;
                        if uv_ty.tag == TAG_CELL {
                            cell_lo = 1;
                        }
                    }
                    let cl = if target_fn <= u16::MAX as u32 {
                        FastRegType::closure_small(target_fn as u16, 1, cell_lo)
                    } else {
                        FastRegType::closure(
                            target_fn,
                            1,
                            UpvalMask {
                                w0: u64::from(cell_lo),
                                w1: 0,
                                w2: 0,
                                w3: 0,
                            },
                            wide,
                        )
                    };
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, cl);
                }
                Opcode::SetClosureUpval => {
                    let cl_r = ins[1] as usize;
                    let uv_idx = ins[2];
                    let val_ty = state.get(ins[3] as usize);
                    let cl_ty = state.get(cl_r);
                    if cl_ty.tag == TAG_CLOSURE_SMALL {
                        let nuv = cl_ty.aux;
                        if uv_idx >= nuv {
                            return Err(VerifyError::new(
                                "inst.upval",
                                format!(
                                    "fn {func_id} pc {pc}: SetClosureUpval slot {uv_idx} >= closure upvals {nuv}"
                                ),
                            ));
                        }
                        let target_fn = u32::from(cl_ty.fn_id);
                        let req = child_demands.get(target_fn).unwrap_or_default();
                        let mut cell_lo = cl_ty.payload;
                        if req.cell.contains(uv_idx) {
                            checks.cell(pc, val_ty, wide, &mut my_demands)?;
                            cell_lo |= 1u32 << uv_idx;
                        } else if req.value.contains(uv_idx) {
                            checks.js(pc, val_ty, wide, &mut my_demands)?;
                        } else {
                            checks.capture(pc, val_ty, wide)?;
                            if val_ty.tag == TAG_CELL {
                                cell_lo |= 1u32 << uv_idx;
                            }
                        }
                        state.set::<SINGLE_BLOCK>(
                            cl_r,
                            FastRegType::closure_small(cl_ty.fn_id, nuv, cell_lo),
                        );
                    } else {
                        match cl_ty.to_reg_type(wide) {
                            RegType::Closure {
                                fn_id: target_fn,
                                nuv,
                                mut cell_init,
                            } => {
                                if uv_idx >= nuv {
                                    return Err(VerifyError::new(
                                        "inst.upval",
                                        format!(
                                            "fn {func_id} pc {pc}: SetClosureUpval slot {uv_idx} >= closure upvals {nuv}"
                                        ),
                                    ));
                                }
                                let req = child_demands.get(target_fn).unwrap_or_default();
                                if req.cell.contains(uv_idx) {
                                    checks.cell(pc, val_ty, wide, &mut my_demands)?;
                                    cell_init.set(uv_idx);
                                } else if req.value.contains(uv_idx) {
                                    checks.js(pc, val_ty, wide, &mut my_demands)?;
                                } else {
                                    checks.capture(pc, val_ty, wide)?;
                                    if val_ty.tag == TAG_CELL {
                                        cell_init.set(uv_idx);
                                    }
                                }
                                let cl = FastRegType::closure(target_fn, nuv, cell_init, wide);
                                state.set::<SINGLE_BLOCK>(cl_r, cl);
                            }
                            _ => {
                                return Err(VerifyError::new(
                                    "inst.closure_type",
                                    format!(
                                        "fn {func_id} pc {pc}: SetClosureUpval requires verified closure"
                                    ),
                                ));
                            }
                        }
                    }
                }
                Opcode::Call | Opcode::Construct => {
                    let base = ins[2] as usize;
                    let argc = ins[3] as usize;
                    for &ty in &state.regs[base..base + 2 + argc] {
                        checks.js(pc, ty, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
                Opcode::CallBuiltin => {
                    let bid = u16::from_le_bytes([ins[2], ins[3]]);
                    let base = ins[4] as usize;
                    let argc = ins[5] as usize;
                    // Enforce the explicit compiler-emitted CallBuiltin allowlist (ID + arity).
                    if !is_allowed_call_builtin(bid, argc as u8) {
                        return Err(VerifyError::new(
                            "inst.forbidden_builtin",
                            format!("fn {func_id} pc {pc}: forbidden CallBuiltin id {bid} argc {argc}"),
                        ));
                    }
                    if bid == 405 {
                        // HostCapResolve(pkg_id, cap_spec): operands MUST be static string constants
                        // matching `meta.package_str` (when attributed) and declared in `CapManifest`.
                        let p0 = state.get(base);
                        let p1 = state.get(base + 1);
                        if p0.tag != TAG_CONST_STR || p1.tag != TAG_CONST_STR {
                            return Err(VerifyError::new(
                                "inst.cap_operand",
                                format!(
                                    "fn {func_id} pc {pc}: HostCapResolve requires constant string operands"
                                ),
                            ));
                        }
                        let (pkg_sid, cap_sid) = (p0.payload, p1.payload);
                        if decoded.package_str != u32::MAX && pkg_sid != decoded.package_str {
                            return Err(VerifyError::new(
                                "inst.cap_package",
                                format!(
                                    "fn {func_id} pc {pc}: HostCapResolve package_str {pkg_sid} does not match function package_str {}",
                                    decoded.package_str
                                ),
                            ));
                        }
                        let pkg_s = module.string_to_rust(pkg_sid).ok_or_else(|| {
                            VerifyError::new("inst.cap_operand", "invalid HostCapResolve package string")
                        })?;
                        let cap_s = module.string_to_rust(cap_sid).ok_or_else(|| {
                            VerifyError::new("inst.cap_operand", "invalid HostCapResolve capability string")
                        })?;
                        let declared = module
                            .cap_manifest()
                            .is_some_and(|m| m.capabilities.iter().any(|(p, c)| p == &pkg_s && c == &cap_s));
                        if !declared {
                            return Err(VerifyError::new(
                                "inst.cap_undeclared",
                                format!(
                                    "fn {func_id} pc {pc}: HostCapResolve({pkg_s:?}, {cap_s:?}) not declared in CapManifest"
                                ),
                            ));
                        }
                    }
                    if bid == 415 {
                        // CallSuperForward reads `fp->regs[0..fp->argc]`; prove every frame register
                        // holds a valid JS value (no UpvalCell or uninitialized closure).
                        for &ty in &state.regs[0..decoded.num_regs] {
                            checks.js(pc, ty, wide, &mut my_demands)?;
                        }
                    }
                    for &ty in &state.regs[base..base + argc] {
                        checks.js(pc, ty, wide, &mut my_demands)?;
                    }
                    state.set::<SINGLE_BLOCK>(ins[1] as usize, FastRegType::ANY);
                }
            }

            if SINGLE_BLOCK {
                if !falls_through {
                    break;
                }
                pc += len;
                if pc >= code.len() {
                    break;
                }
            } else {
                if let Some(tidx) = jump_target {
                    join_into(
                        tidx,
                        &state,
                        leader_states,
                        leader_masks,
                        leader_masks_narrow,
                        leader_visited,
                        in_worklist,
                        worklist,
                        wide,
                    );
                }
                if falls_through && idx + 1 < n_insts {
                    let next_idx = idx + 1;
                    if decoded.leader_id[next_idx] != u32::MAX {
                        join_into(
                            next_idx,
                            &state,
                            leader_states,
                            leader_masks,
                            leader_masks_narrow,
                            leader_visited,
                            in_worklist,
                            worklist,
                            wide,
                        );
                        break;
                    }
                    idx = next_idx;
                    pc += len;
                } else {
                    break;
                }
            }
        }
    }

    Ok(my_demands)
}

