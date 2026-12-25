//! Control-flow and register type analysis pass for `.ibc` bytecode verification.

use super::*;

#[derive(Clone, Copy)]
struct DemandMap<'a> {
    local: Option<&'a FxU32Map<CachedDemands>>,
    cache: Option<&'a VerifyCache>,
}

impl<'a> DemandMap<'a> {
    const EMPTY: Self = Self {
        local: None,
        cache: None,
    };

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

fn is_closure_initialized(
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

fn op_can_throw_catchable(op: Opcode) -> bool {
    !matches!(
        op,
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
            | Opcode::LoadStr
            | Opcode::LoadStr8
            | Opcode::LoadStr16
            | Opcode::LoadGlobal
            | Opcode::Mov
            | Opcode::Jmp
            | Opcode::Jmp8
            | Opcode::Jmp32
            | Opcode::JTrue
            | Opcode::JTrue8
            | Opcode::JFalse
            | Opcode::JFalse8
            | Opcode::JNullish
            | Opcode::JNullish8
            | Opcode::JNotNullish
            | Opcode::JNotNullish8
            | Opcode::JTypeOf
            | Opcode::JTypeOf8
            | Opcode::Ret
            | Opcode::RetUndef
            | Opcode::LoadCell
            | Opcode::StoreCell
            | Opcode::GetUpval
            | Opcode::GetUpvals
            | Opcode::SetClosureUpval
            | Opcode::NewCell
            | Opcode::NewClosure
            | Opcode::NewClosure0
            | Opcode::NewClosure0_8
            | Opcode::NewClosure8
            | Opcode::NewClosure1
            | Opcode::NewClosure1_8
    )
}

/// Fast Pass-4 entry when `decoded` borrows `STRUCT_SCRATCH` directly and every
/// referenced child closure (if any) is already present in `cache`.
pub(super) fn analyze_single_borrowed(
    module: &ModuleView<'_>,
    func_id: u32,
    decoded: &DecodedView<'_>,
    cache: Option<&VerifyCache>,
) -> Result<UpvalDemands, VerifyError> {
    let dm = DemandMap { local: None, cache };
    ANALYZE_SCRATCH.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = AnalyzeScratchGuard(&mut borrowed);
            analyze_fn_types(module, func_id, decoded, dm, true, guard.0)
        } else {
            let mut local = AnalyzeScratch::default();
            analyze_fn_types(module, func_id, decoded, dm, true, &mut local)
        }
    })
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

fn verify_heap_operands_with_scratch(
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

#[derive(Default)]
struct AnalyzeScratch {
    leader_states: RegColumns,
    leader_masks: Vec<RegMasks>,
    leader_visited: Vec<bool>,
    in_worklist: Vec<bool>,
    worklist: VecDeque<usize>,
    state_regs: Vec<RegType>,
    initial: Vec<Option<InitialType>>,
}

const ANALYZE_SLOTS_CAP_LIMIT: usize = 4096;
const ANALYZE_SMALL_CAP_LIMIT: usize = 512;

impl AnalyzeScratch {
    fn trim(&mut self) {
        self.leader_states.slots.clear();
        if self.leader_states.slots.capacity() > ANALYZE_SLOTS_CAP_LIMIT {
            self.leader_states.slots = Vec::new();
        }
        self.leader_states.offsets.clear();
        if self.leader_states.offsets.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.leader_states.offsets = Vec::new();
        }
        self.leader_states.next = 0;
        self.leader_states.leaders = 0;
        self.leader_masks.clear();
        if self.leader_masks.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.leader_masks = Vec::new();
        }
        self.leader_visited.clear();
        if self.leader_visited.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.leader_visited = Vec::new();
        }
        self.in_worklist.clear();
        if self.in_worklist.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.in_worklist = Vec::new();
        }
        self.worklist.clear();
        if self.worklist.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.worklist = VecDeque::new();
        }
        self.state_regs.clear();
        if self.state_regs.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.state_regs = Vec::new();
        }
        self.initial.clear();
        if self.initial.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.initial = Vec::new();
        }
    }
}

struct AnalyzeScratchGuard<'a>(&'a mut AnalyzeScratch);

impl Drop for AnalyzeScratchGuard<'_> {
    fn drop(&mut self) {
        self.0.trim();
    }
}

std::thread_local! {
    static ANALYZE_SCRATCH: std::cell::RefCell<AnalyzeScratch> =
        std::cell::RefCell::new(AnalyzeScratch::default());
}

// @ref LLP 0007.012#2.3 — allocate a block-entry column only when a
// register first needs a type that cannot be represented by the masks.
// A mask marks valid entries, so no reset of the flat buffer is needed.
#[derive(Default)]
struct RegColumns {
    slots: Vec<RegType>,
    offsets: Vec<usize>,
    next: usize,
    leaders: usize,
}

impl RegColumns {
    fn reset(&mut self, regs: usize, leaders: usize) {
        self.offsets.clear();
        self.offsets.resize(regs, usize::MAX);
        self.next = 0;
        self.leaders = leaders;
    }

    #[inline]
    fn get(&self, reg: usize, leader: usize) -> &RegType {
        debug_assert_ne!(self.offsets[reg], usize::MAX);
        &self.slots[self.offsets[reg] + leader]
    }

    #[inline]
    fn set(&mut self, reg: usize, leader: usize, ty: RegType) {
        let offset = &mut self.offsets[reg];
        if *offset == usize::MAX {
            *offset = self.next;
            self.next += self.leaders;
            if self.slots.len() < self.next {
                self.slots.resize(self.next, RegType::Any);
            }
        }
        self.slots[*offset + leader] = ty;
    }
}

// @ref LLP 0007.012#2.3 — the first simple type seen for each register
// is stable for one analysis. A remembered bit encodes that exact type,
// including the upvalue index. All other non-Any types use the flat buffer.
#[derive(Clone, Copy, Default)]
struct RegMasks {
    non_any: [u64; 4],
    remembered: [u64; 4],
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum InitialType {
    Cell,
    Object,
    Upval(u8),
}

impl InitialType {
    fn ty(self) -> RegType {
        match self {
            Self::Cell => RegType::Cell,
            Self::Object => RegType::Object,
            Self::Upval(u) => RegType::Upval(u),
        }
    }
}

struct RegState<'a> {
    regs: &'a mut [RegType],
    masks: RegMasks,
    initial: &'a mut [Option<InitialType>],
}

impl<'a> RegState<'a> {
    fn reset(
        buf: &'a mut Vec<RegType>,
        initial_buf: &'a mut Vec<Option<InitialType>>,
        nr: usize,
        single_block: bool,
    ) -> Self {
        buf.clear();
        buf.resize(nr, RegType::Any);
        initial_buf.clear();
        if !single_block {
            initial_buf.resize(nr, None);
        }
        Self {
            regs: buf.as_mut_slice(),
            masks: RegMasks::default(),
            initial: initial_buf.as_mut_slice(),
        }
    }
    #[inline(always)]
    fn get(&self, r: usize) -> &RegType { &self.regs[r] }
    #[inline(always)]
    fn set(&mut self, r: usize, ty: RegType) {
        // @ref LLP 0007.012#2.3 — Any already has both mask bits clear.
        if matches!(ty, RegType::Any) && matches!(self.regs[r], RegType::Any) {
            return;
        }
        self.regs[r] = ty;
        if self.initial.is_empty() {
            return;
        }
        let bit = 1u64 << (r & 63);
        let word = r >> 6;
        self.masks.remembered[word] &= !bit;
        if matches!(ty, RegType::Any) {
            self.masks.non_any[word] &= !bit;
            return;
        }
        self.masks.non_any[word] |= bit;
        let tag = match ty {
            RegType::Cell => InitialType::Cell,
            RegType::Object => InitialType::Object,
            RegType::Upval(u) => InitialType::Upval(u),
            _ => return,
        };
        if *self.initial[r].get_or_insert(tag) == tag {
            self.masks.remembered[word] |= bit;
        }
    }
    #[inline(always)]
    fn load_from(&mut self, src: &RegColumns, lid: usize, masks: RegMasks) {
        let RegMasks { non_any: src_mask, remembered: known } = masks;
        for (w, &sm) in src_mask[..self.regs.len().div_ceil(64)].iter().enumerate() {
            let mut clear = self.masks.non_any[w] & !sm;
            while clear != 0 {
                self.regs[(w << 6) | (clear.trailing_zeros() as usize)] = RegType::Any;
                clear &= clear - 1;
            }
            let mut restore = known[w] & !self.masks.remembered[w];
            while restore != 0 {
                let r = (w << 6) | (restore.trailing_zeros() as usize);
                self.regs[r] = self.initial[r].expect("remembered register").ty();
                restore &= restore - 1;
            }
            let mut copy = sm & !known[w];
            while copy != 0 {
                let r = (w << 6) | (copy.trailing_zeros() as usize);
                self.regs[r] = *src.get(r, lid);
                copy &= copy - 1;
            }
        }
        self.masks = masks;
    }
}

// @ref LLP 0007.012#2.3 — Capturing the PC in per-instruction closures
// forced stack stores even for opcodes with no operand checks. Only the
// ordinary JS value gate needs to be inlined at every call site.
struct OperandChecks<'a> {
    func_id: u32,
    child_demands: DemandMap<'a>,
    enforce_complete: bool,
}

impl OperandChecks<'_> {
    #[inline(always)]
    fn js(&self, pc: usize, ty: &RegType, demands: &mut UpvalDemands) -> Result<(), VerifyError> {
        if matches!(ty, RegType::Any | RegType::ConstStr(_) | RegType::Object)
            && matches!(
                check_js_val_operand_kind(*ty, demands.cell, self.enforce_complete, true),
                JsValCheckResult::Ok
            )
        {
            Ok(())
        } else {
            self.js_slow(pc, ty, demands)
        }
    }

    #[inline(never)]
    fn js_slow(
        &self,
        pc: usize,
        ty: &RegType,
        demands: &mut UpvalDemands,
    ) -> Result<(), VerifyError> {
        let func_id = self.func_id;
        let closure_init = match *ty {
            RegType::Closure {
                fn_id: cfn,
                cell_init,
                ..
            } => is_closure_initialized(cfn, cell_init, self.child_demands),
            _ => true,
        };
        match check_js_val_operand_kind(*ty, demands.cell, self.enforce_complete, closure_init) {
            JsValCheckResult::Ok => Ok(()),
            JsValCheckResult::DemandUpvalValue(u) => {
                demands.value.set(u);
                Ok(())
            }
            JsValCheckResult::DemandUpvalValues(m) => {
                demands.value = demands.value.bitor(m);
                Ok(())
            }
            JsValCheckResult::UpvalConflict(u) => Err(VerifyError::new(
                "inst.upval_type",
                format!("fn {func_id} pc {pc}: upval {u} used as both cell and value"),
            )),
            JsValCheckResult::UpvalMaskConflict => Err(VerifyError::new(
                "inst.upval_type",
                format!("fn {func_id} pc {pc}: merged upvalue used as both cell and value"),
            )),
            JsValCheckResult::CellEscape => Err(VerifyError::new(
                "inst.cell_escape",
                format!("fn {func_id} pc {pc}: UpvalCell cannot be used as a JS value"),
            )),
            JsValCheckResult::ClosureUninit => Err(VerifyError::new(
                "inst.closure_uninit",
                format!("fn {func_id} pc {pc}: uninitialized closure escaped"),
            )),
            JsValCheckResult::ClosureMissingCells(cfn) => Err(VerifyError::new(
                "inst.closure_uninit",
                format!("fn {func_id} pc {pc}: closure for fn {cfn} missing cell upvalues"),
            )),
        }
    }

    fn cell(&self, pc: usize, ty: RegType, demands: &mut UpvalDemands) -> Result<(), VerifyError> {
        let func_id = self.func_id;
        match check_cell_operand_kind(ty, demands.value) {
            CellCheckResult::OkCell => Ok(()),
            CellCheckResult::DemandUpvalCell(u) => {
                demands.cell.set(u);
                Ok(())
            }
            CellCheckResult::UpvalConflict(u) => Err(VerifyError::new(
                "inst.upval_type",
                format!("fn {func_id} pc {pc}: upval {u} used as both cell and value"),
            )),
            CellCheckResult::WrongType => Err(VerifyError::new(
                "inst.cell_type",
                format!("fn {func_id} pc {pc}: expected UpvalCell operand"),
            )),
        }
    }

    fn capture(&self, pc: usize, ty: RegType) -> Result<(), VerifyError> {
        let func_id = self.func_id;
        match ty {
            RegType::Conflict => Err(VerifyError::new(
                "inst.cell_escape",
                format!("fn {func_id} pc {pc}: conflicting cell/value type cannot be captured"),
            )),
            RegType::UninitClosure => Err(VerifyError::new(
                "inst.closure_uninit",
                format!("fn {func_id} pc {pc}: uninitialized closure escaped"),
            )),
            RegType::Closure {
                fn_id: cfn,
                cell_init,
                ..
            } if self.enforce_complete
                && !is_closure_initialized(cfn, cell_init, self.child_demands) =>
            {
                Err(VerifyError::new(
                    "inst.closure_uninit",
                    format!("fn {func_id} pc {pc}: closure for fn {cfn} missing cell upvalues"),
                ))
            }
            _ => Ok(()),
        }
    }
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
    let code = decoded.code;

    let n_insts = decoded.inst_pcs.len();
    let nr = decoded.num_regs;
    let nl = decoded.num_leaders;
    let single_block = !decoded.has_jumps && decoded.handlers.is_empty();
    let leader_states = &mut scratch.leader_states;
    let leader_masks = &mut scratch.leader_masks;
    let leader_visited = &mut scratch.leader_visited;
    let in_worklist = &mut scratch.in_worklist;
    let worklist = &mut scratch.worklist;
    worklist.clear();
    if !single_block {
        // @ref LLP 0007.012#23-per-module-upvaldemands-cache--sparse-bitset-dataflow-verifyrs-modules_rtrs — only masked registers are live in reused snapshots
        leader_states.reset(nr, nl);
        leader_masks.clear();
        leader_masks.resize(nl, RegMasks::default());
        leader_visited.clear();
        leader_visited.resize(nl, false);
        in_worklist.clear();
        in_worklist.resize(nl, false);
        leader_visited[0] = true;
        in_worklist[0] = true;
    }
    worklist.push_back(0usize);
    let mut my_demands = UpvalDemands::default();
    let mut state = RegState::reset(&mut scratch.state_regs, &mut scratch.initial, nr, single_block);

    let join_into = |target_idx: usize,
                     incoming: &RegState,
                     leader_states: &mut RegColumns,
                     leader_masks: &mut [RegMasks],
                     leader_visited: &mut [bool],
                     in_worklist: &mut [bool],
                     worklist: &mut VecDeque<usize>| {
        debug_assert!(!single_block, "join_into called on single_block function");
        let lid = decoded.leader_id[target_idx] as usize;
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
                        &incoming.initial[r].expect("remembered register").ty()
                    } else if *dm & bit != 0 {
                        leader_states.get(r, lid)
                    } else {
                        &RegType::Any
                    };
                    let new = &incoming.regs[r];
                    if old == new {
                        continue;
                    }
                    let joined = join_distinct_reg_types(*old, *new, child_demands);
                    if joined != *old {
                        known[w] &= !bit;
                        if matches!(joined, RegType::Any) {
                            *dm &= !bit;
                        } else {
                            leader_states.set(r, lid, joined);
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
    while let Some(mut idx) = worklist.pop_front() {
        if !single_block {
            let lid = decoded.leader_id[idx] as usize;
            in_worklist[lid] = false;
            state.load_from(leader_states, lid, leader_masks[lid]);
        }
        loop {
            let pc = decoded.inst_pcs[idx] as usize;
            let spec = verify_spec(code[pc]).unwrap();
            let op = spec.op;
            let len = spec.byte_len as usize;
            let ins = &code[pc..pc + len];

            // Propagate exception edges from pre-instruction state for instructions that can
            // throw a catchable JS exception. Strictly infallible opcodes (e.g. GetUpval,
            // SetClosureUpval, Mov, Load*, Jmp*) cannot enter a catch handler mid-initialization.
            if !decoded.handlers.is_empty() && op_can_throw_catchable(op) {
                for &(ts, te, hidx, exc_reg) in decoded.handlers {
                    if pc >= ts && pc < te {
                        let prev = *state.get(exc_reg as usize);
                        state.set(exc_reg as usize, RegType::Any);
                        join_into(
                            hidx,
                            &state,
                            leader_states,
                            leader_masks,
                            leader_visited,
                            in_worklist,
                            worklist,
                        );
                        state.set(exc_reg as usize, prev);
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
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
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
                | Opcode::GetGlobalById8 => {
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::LoadStr => {
                    state.set(ins[1] as usize, RegType::ConstStr(rd_u32(ins, 2)));
                }
                Opcode::LoadStr16 => {
                    state.set(ins[1] as usize, RegType::ConstStr(rd_u16(ins, 2) as u32));
                }
                Opcode::LoadStr8 => {
                    state.set(ins[1] as usize, RegType::ConstStr(ins[2] as u32));
                }
                Opcode::LoadGlobal
                | Opcode::NewArray
                | Opcode::NewArray8
                | Opcode::NewArrayWithBuffer
                | Opcode::NewArrayWithBuffer8 => {
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::NewRestArray => {
                    // NewRestArray reads incoming frame slots `fp->regs[start..fp->argc]`, where
                    // `argc` can exceed `num_params` and reach any frame register >= `start`.
                    // Prove no `UpvalCell` or uninitialized closure can leak into the rest array.
                    let start = (ins[2] as usize).min(decoded.num_regs);
                    for ty in &state.regs[start..decoded.num_regs] {
                        checks.js(pc, ty, &mut my_demands)?;
                    }
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::NewObject
                | Opcode::NewObjectWithBuffer
                | Opcode::NewObjectWithBuffer8 => {
                    state.set(ins[1] as usize, RegType::Object);
                }
                Opcode::NewObjectWithProto => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Object);
                }
                Opcode::Mov => {
                    let src_ty = *state.get(ins[2] as usize);
                    state.set(ins[1] as usize, src_ty);
                }
                Opcode::IncDec => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::Neg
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
                | Opcode::GetByIdx16 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::ArrayPush
                | Opcode::PutById
                | Opcode::PutById8
                | Opcode::PutByIdx
                | Opcode::PutByIdx16 => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                }
                Opcode::PutGlobalById
                | Opcode::PutGlobalById8
                | Opcode::IterClose
                | Opcode::RequireObject => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                }
                Opcode::DefineOwn => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                }
                Opcode::PutOwnBySlot => {
                    let obj_ty = *state.get(ins[1] as usize);
                    if !is_valid_put_own_by_slot_obj(obj_ty) {
                        return Err(VerifyError::new(
                            "inst.object_type",
                            format!(
                                "fn {func_id} pc {pc}: PutOwnBySlot requires verified ordinary object"
                            ),
                        ));
                    }
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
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
                | Opcode::In => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::PutByVal => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                }
                Opcode::Jmp => {
                    let rel = i16::from_le_bytes([ins[1], ins[2]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::Jmp8 => {
                    let rel = (ins[1] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::Jmp32 => {
                    let rel = i32::from_le_bytes([ins[1], ins[2], ins[3], ins[4]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                    falls_through = false;
                }
                Opcode::JTrue | Opcode::JFalse | Opcode::JNullish | Opcode::JNotNullish => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    let rel = i16::from_le_bytes([ins[2], ins[3]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JTrue8 | Opcode::JFalse8 | Opcode::JNullish8 | Opcode::JNotNullish8 => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    let rel = (ins[2] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JLess | Opcode::JLessN | Opcode::JLeN | Opcode::JStrictEq | Opcode::JStrictNeq => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    let tgt = ((pc as isize) + i16::from_le_bytes([ins[3], ins[4]]) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JLess8 | Opcode::JLessN8 | Opcode::JLeN8 | Opcode::JStrictEq8 | Opcode::JStrictNeq8 => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    let tgt = ((pc as isize) + (ins[3] as i8) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JStrictEqI8 | Opcode::JStrictNeqI8 | Opcode::JTypeOf => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    let tgt = ((pc as isize) + i16::from_le_bytes([ins[3], ins[4]]) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::JStrictEqI8_8 | Opcode::JStrictNeqI8_8 | Opcode::JTypeOf8 => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    let tgt = ((pc as isize) + (ins[3] as i8) as isize) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IncAndJLessN => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                    let rel = i16::from_le_bytes([ins[3], ins[4]]) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IncAndJLessN8 => {
                    checks.js(pc, state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                    let rel = (ins[3] as i8) as isize;
                    let tgt = ((pc as isize) + rel) as usize;
                    jump_target = Some(decoded.boundaries.index(tgt).unwrap());
                }
                Opcode::IterNext | Opcode::IterNext8 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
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
                        leader_visited,
                        in_worklist,
                        worklist,
                    );
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::NewCell => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Cell);
                }
                Opcode::LoadCell => {
                    checks.cell(pc, *state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::StoreCell => {
                    checks.cell(pc, *state.get(ins[1] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                }
                Opcode::GetUpval => {
                    state.set(ins[1] as usize, RegType::Upval(ins[2]));
                }
                Opcode::GetUpvals => {
                    let dst = ins[1] as usize;
                    let start = ins[2] as usize;
                    for i in 0..(ins[3] as usize) {
                        state.set(dst + i, RegType::Upval((start + i) as u8));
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
                    state.set(
                        ins[1] as usize,
                        RegType::Closure {
                            fn_id: target_fn,
                            nuv,
                            cell_init: UpvalMask::default(),
                        },
                    );
                }
                Opcode::NewClosure1 | Opcode::NewClosure1_8 => {
                    let (target_fn, uv_reg) = if op == Opcode::NewClosure1 {
                        (rd_u16(ins, 2) as u32, ins[4] as usize)
                    } else {
                        (ins[2] as u32, ins[3] as usize)
                    };
                    let uv_ty = *state.get(uv_reg);
                    let req = child_demands.get(target_fn).unwrap_or_default();
                    let mut cell_init = UpvalMask::default();
                    if req.cell.contains(0) {
                        checks.cell(pc, uv_ty, &mut my_demands)?;
                        cell_init.set(0);
                    } else if req.value.contains(0) {
                        checks.js(pc, &uv_ty, &mut my_demands)?;
                    } else {
                        checks.capture(pc, uv_ty)?;
                        if matches!(uv_ty, RegType::Cell) {
                            cell_init.set(0);
                        }
                    }
                    state.set(
                        ins[1] as usize,
                        RegType::Closure {
                            fn_id: target_fn,
                            nuv: 1,
                            cell_init,
                        },
                    );
                }
                Opcode::SetClosureUpval => {
                    let cl_r = ins[1] as usize;
                    let uv_idx = ins[2];
                    let val_ty = *state.get(ins[3] as usize);
                    match *state.get(cl_r) {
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
                                checks.cell(pc, val_ty, &mut my_demands)?;
                                cell_init.set(uv_idx);
                            } else if req.value.contains(uv_idx) {
                                checks.js(pc, &val_ty, &mut my_demands)?;
                            } else {
                                checks.capture(pc, val_ty)?;
                                if matches!(val_ty, RegType::Cell) {
                                    cell_init.set(uv_idx);
                                }
                            }
                            state.set(
                                cl_r,
                                RegType::Closure {
                                    fn_id: target_fn,
                                    nuv,
                                    cell_init,
                                },
                            );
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
                Opcode::Call | Opcode::Construct => {
                    let base = ins[2] as usize;
                    let argc = ins[3] as usize;
                    for ty in &state.regs[base..base + 2 + argc] {
                        checks.js(pc, ty, &mut my_demands)?;
                    }
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::Call0 | Opcode::CallProp0 | Opcode::CallProp0_8 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::Call1 | Opcode::CallProp1 | Opcode::CallProp1_8 | Opcode::CallThis0 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::Call2 | Opcode::CallProp2 | Opcode::CallProp2_8 | Opcode::CallThis1 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[4] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
                }
                Opcode::Call3 | Opcode::CallThis2 => {
                    checks.js(pc, state.get(ins[2] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[3] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[4] as usize), &mut my_demands)?;
                    checks.js(pc, state.get(ins[5] as usize), &mut my_demands)?;
                    state.set(ins[1] as usize, RegType::Any);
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
                        let (RegType::ConstStr(pkg_sid), RegType::ConstStr(cap_sid)) =
                            (*state.get(base), *state.get(base + 1))
                        else {
                            return Err(VerifyError::new(
                                "inst.cap_operand",
                                format!(
                                    "fn {func_id} pc {pc}: HostCapResolve requires constant string operands"
                                ),
                            ));
                        };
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
                        for ty in &state.regs[0..decoded.num_regs] {
                            checks.js(pc, ty, &mut my_demands)?;
                        }
                    }
                    for ty in &state.regs[base..base + argc] {
                        checks.js(pc, ty, &mut my_demands)?;
                    }
                    state.set(ins[1] as usize, RegType::Any);
                }
            }

            if let Some(tidx) = jump_target {
                join_into(
                    tidx,
                    &state,
                    leader_states,
                    leader_masks,
                    leader_visited,
                    in_worklist,
                    worklist,
                );
            }
            if falls_through && idx + 1 < n_insts {
                let next_idx = idx + 1;
                if !single_block && decoded.leader_id[next_idx] != u32::MAX {
                    join_into(
                        next_idx,
                        &state,
                        leader_states,
                        leader_masks,
                        leader_visited,
                        in_worklist,
                        worklist,
                    );
                    break;
                }
                idx = next_idx;
            } else {
                break;
            }
        }
    }

    Ok(my_demands)
}

