//! Compact 8-byte register type representation, sparse block-entry storage, and operand
//! check helpers for Pass-4 bytecode verification (`verify_types.rs`).

use super::*;

// Tags `< 4` (`TAG_ANY`, `TAG_OBJECT`, `TAG_CONST_STR`) are always valid JS values.
// Every tag `>= 4` has at least one bit in `!3`, so `(t0.tag | t1.tag | t2.tag | t3.tag) >= 4`
// tests all four operands for non-trivial JS checks in a single bitwise OR.
pub(super) const TAG_ANY: u8 = 0;
pub(super) const TAG_OBJECT: u8 = 1;
pub(super) const TAG_CONST_STR: u8 = 2;
pub(super) const TAG_CELL: u8 = 4;
pub(super) const TAG_CONFLICT: u8 = 5;
pub(super) const TAG_UNINIT_CLOSURE: u8 = 6;
pub(super) const TAG_UPVAL: u8 = 7;
pub(super) const TAG_MAYBE_UPVALS_LO: u8 = 8;
pub(super) const TAG_CLOSURE_SMALL: u8 = 9;
pub(super) const TAG_WIDE: u8 = 10;

/// Compact 8-byte mirror of [`RegType`] (vs 40 bytes for full 256-bit `RegType`):
/// keeps `Any`, `Object`, `ConstStr`, `Cell`, `Conflict`, `UninitClosure`, `Upval(u8)`,
/// `MaybeUpvals` (upvalue indices 0..32), and `Closure` (`fn_id < 65536`, `nuv <= 32`)
/// inline in 8 bytes and spills only wide closures or wide (`>= 32`) upvalue bitsets into
/// `AnalyzeScratch::wide_types`.
#[derive(Copy, Clone, Eq, PartialEq, Default)]
#[repr(C, align(8))]
pub(crate) struct FastRegType {
    pub(super) tag: u8,
    pub(super) aux: u8,     // `nuv` for `TAG_CLOSURE_SMALL` (<= 32)
    pub(super) fn_id: u16,  // target `fn_id` for `TAG_CLOSURE_SMALL`
    pub(super) payload: u32, // `sid` / `u` / `cell_init.w0 as u32` / `wide_types` index
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct WideTypeKey(RegType);

impl std::hash::Hash for WideTypeKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(&self.0).hash(state);
        match self.0 {
            RegType::Any
            | RegType::Cell
            | RegType::Object
            | RegType::Conflict
            | RegType::UninitClosure => {}
            RegType::ConstStr(sid) => sid.hash(state),
            RegType::Upval(u) => u.hash(state),
            RegType::MaybeUpvals(m) => {
                m.w0.hash(state);
                m.w1.hash(state);
                m.w2.hash(state);
                m.w3.hash(state);
            }
            RegType::Closure {
                fn_id,
                nuv,
                cell_init,
            } => {
                fn_id.hash(state);
                nuv.hash(state);
                cell_init.w0.hash(state);
                cell_init.w1.hash(state);
                cell_init.w2.hash(state);
                cell_init.w3.hash(state);
            }
        }
    }
}

/// Spilled wide `RegType` pool with hybrid deduplication (`O(1)` amortized interning, zero
/// allocation on functions without wide types).
///
/// Below `INDEX_THRESHOLD`, `intern` checks only the last `RECENT` entries without touching
/// `index`, avoiding hash-table allocation and hashing on ordinary functions. Once a function
/// crosses `INDEX_THRESHOLD` spilled entries, `index` is built lazily from `entries` so repeated
/// loop re-analysis on hostile bytecode stays bounded by `INDEX_THRESHOLD + distinct_types`.
#[derive(Default)]
pub(crate) struct WideTypePool {
    entries: Vec<RegType>,
    index: std::collections::HashMap<WideTypeKey, u32>,
    indexed: bool,
}

impl WideTypePool {
    pub(crate) const RECENT: usize = 8;
    pub(crate) const INDEX_THRESHOLD: usize = 1_024;

    #[inline]
    pub(crate) fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.entries.clear();
            if self.indexed {
                self.indexed = false;
                // `HashMap::clear` is O(capacity), so drop oversized tables between functions.
                if self.index.capacity() > ANALYZE_SMALL_CAP_LIMIT {
                    self.index = std::collections::HashMap::new();
                } else {
                    self.index.clear();
                }
            }
        } else {
            debug_assert!(!self.indexed);
        }
    }

    pub(crate) fn trim(&mut self, max_cap: usize) {
        self.clear();
        if self.entries.capacity() > max_cap {
            self.entries = Vec::new();
        }
        if self.index.capacity() > max_cap {
            self.index = std::collections::HashMap::new();
        }
    }

    #[cold]
    #[inline(never)]
    fn promote_to_index(&mut self) {
        debug_assert!(!self.indexed);
        for (i, &rt) in self.entries.iter().enumerate() {
            self.index.entry(WideTypeKey(rt)).or_insert(i as u32);
        }
        self.indexed = true;
    }

    #[inline]
    pub(crate) fn intern(&mut self, rt: RegType) -> u32 {
        if !self.indexed {
            let start = self.entries.len().saturating_sub(Self::RECENT);
            if let Some(pos) = self.entries[start..]
                .iter()
                .rposition(|existing| *existing == rt)
            {
                return (start + pos) as u32;
            }
            if self.entries.len() < Self::INDEX_THRESHOLD {
                let idx = self.entries.len() as u32;
                self.entries.push(rt);
                return idx;
            }
            self.promote_to_index();
        }
        if let Some(&idx) = self.index.get(&WideTypeKey(rt)) {
            return idx;
        }
        let idx = self.entries.len() as u32;
        self.entries.push(rt);
        self.index.insert(WideTypeKey(rt), idx);
        idx
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn is_indexed(&self) -> bool {
        self.indexed
    }
}

impl core::ops::Deref for WideTypePool {
    type Target = [RegType];

    #[inline(always)]
    fn deref(&self) -> &[RegType] {
        &self.entries
    }
}

impl FastRegType {
    pub(super) const ANY: Self = Self {
        tag: TAG_ANY,
        aux: 0,
        fn_id: 0,
        payload: 0,
    };
    pub(super) const OBJECT: Self = Self {
        tag: TAG_OBJECT,
        aux: 0,
        fn_id: 0,
        payload: 0,
    };
    pub(super) const CELL: Self = Self {
        tag: TAG_CELL,
        aux: 0,
        fn_id: 0,
        payload: 0,
    };

    #[inline(always)]
    pub(super) const fn upval(u: u8) -> Self {
        Self {
            tag: TAG_UPVAL,
            aux: 0,
            fn_id: 0,
            payload: u as u32,
        }
    }

    #[inline(always)]
    pub(super) const fn const_str(sid: u32) -> Self {
        Self {
            tag: TAG_CONST_STR,
            aux: 0,
            fn_id: 0,
            payload: sid,
        }
    }

    #[inline(always)]
    pub(super) const fn closure_small(fn_id: u16, nuv: u8, cell_init_lo: u32) -> Self {
        Self {
            tag: TAG_CLOSURE_SMALL,
            aux: nuv,
            fn_id,
            payload: cell_init_lo,
        }
    }

    #[inline(always)]
    pub(super) fn closure(
        fn_id: u32,
        nuv: u8,
        cell_init: UpvalMask,
        wide: &mut WideTypePool,
    ) -> Self {
        if fn_id <= u16::MAX as u32
            && nuv <= 32
            && (cell_init.w0 >> 32) == 0
            && cell_init.w1 == 0
            && cell_init.w2 == 0
            && cell_init.w3 == 0
        {
            Self::closure_small(fn_id as u16, nuv, cell_init.w0 as u32)
        } else {
            let idx = wide.intern(RegType::Closure {
                fn_id,
                nuv,
                cell_init,
            });
            Self {
                tag: TAG_WIDE,
                aux: 0,
                fn_id: 0,
                payload: idx,
            }
        }
    }

    #[inline(always)]
    pub(crate) fn from_reg_type(rt: RegType, wide: &mut WideTypePool) -> Self {
        match rt {
            RegType::Any => Self::ANY,
            RegType::Object => Self::OBJECT,
            RegType::ConstStr(sid) => Self::const_str(sid),
            RegType::Cell => Self::CELL,
            RegType::Conflict => Self {
                tag: TAG_CONFLICT,
                aux: 0,
                fn_id: 0,
                payload: 0,
            },
            RegType::UninitClosure => Self {
                tag: TAG_UNINIT_CLOSURE,
                aux: 0,
                fn_id: 0,
                payload: 0,
            },
            RegType::Upval(u) => Self::upval(u),
            RegType::MaybeUpvals(m)
                if (m.w0 >> 32) == 0 && m.w1 == 0 && m.w2 == 0 && m.w3 == 0 =>
            {
                Self {
                    tag: TAG_MAYBE_UPVALS_LO,
                    aux: 0,
                    fn_id: 0,
                    payload: m.w0 as u32,
                }
            }
            RegType::Closure {
                fn_id,
                nuv,
                cell_init,
            } => Self::closure(fn_id, nuv, cell_init, wide),
            other => {
                let idx = wide.intern(other);
                Self {
                    tag: TAG_WIDE,
                    aux: 0,
                    fn_id: 0,
                    payload: idx,
                }
            }
        }
    }

    #[inline(always)]
    pub(crate) fn to_reg_type(self, wide: &[RegType]) -> RegType {
        match self.tag {
            TAG_ANY => RegType::Any,
            TAG_OBJECT => RegType::Object,
            TAG_CONST_STR => RegType::ConstStr(self.payload),
            TAG_CELL => RegType::Cell,
            TAG_CONFLICT => RegType::Conflict,
            TAG_UNINIT_CLOSURE => RegType::UninitClosure,
            TAG_UPVAL => RegType::Upval(self.payload as u8),
            TAG_MAYBE_UPVALS_LO => RegType::MaybeUpvals(UpvalMask {
                w0: u64::from(self.payload),
                w1: 0,
                w2: 0,
                w3: 0,
            }),
            TAG_CLOSURE_SMALL => RegType::Closure {
                fn_id: u32::from(self.fn_id),
                nuv: self.aux,
                cell_init: UpvalMask {
                    w0: u64::from(self.payload),
                    w1: 0,
                    w2: 0,
                    w3: 0,
                },
            },
            _ => wide[self.payload as usize],
        }
    }
}

#[derive(Default)]
pub(crate) struct AnalyzeScratch {
    pub(super) leader_states: RegColumns,
    pub(super) leader_masks: Vec<RegMasks>,
    pub(super) leader_masks_narrow: Vec<(u64, u64)>,
    pub(super) leader_visited: Vec<bool>,
    pub(super) in_worklist: Vec<bool>,
    pub(super) worklist: VecDeque<usize>,
    pub(super) state_regs: Vec<FastRegType>,
    pub(super) initial: Vec<Option<InitialType>>,
    pub(super) wide_types: WideTypePool,
}

const ANALYZE_SLOTS_CAP_LIMIT: usize = 4096;
const ANALYZE_SMALL_CAP_LIMIT: usize = 512;

impl AnalyzeScratch {
    #[cfg(test)]
    pub(crate) fn wide_types_len(&self) -> usize {
        self.wide_types.len()
    }

    #[cfg(test)]
    pub(crate) fn wide_types_indexed(&self) -> bool {
        self.wide_types.is_indexed()
    }

    pub(crate) fn trim(&mut self) {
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
        self.leader_masks_narrow.clear();
        if self.leader_masks_narrow.capacity() > ANALYZE_SMALL_CAP_LIMIT {
            self.leader_masks_narrow = Vec::new();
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
        self.wide_types.trim(ANALYZE_SMALL_CAP_LIMIT);
    }
}

pub(super) struct AnalyzeScratchGuard<'a>(pub(super) &'a mut AnalyzeScratch);

impl Drop for AnalyzeScratchGuard<'_> {
    fn drop(&mut self) {
        self.0.trim();
    }
}

std::thread_local! {
    pub(super) static ANALYZE_SCRATCH: std::cell::RefCell<AnalyzeScratch> =
        std::cell::RefCell::new(AnalyzeScratch::default());
}

// @ref LLP 0007.012#2.3 — allocate a block-entry column only when a
// register first needs a type that cannot be represented by the masks.
// A mask marks valid entries, so no reset of the flat buffer is needed.
#[derive(Default)]
pub(super) struct RegColumns {
    pub(super) slots: Vec<FastRegType>,
    pub(super) offsets: Vec<usize>,
    pub(super) next: usize,
    pub(super) leaders: usize,
}

impl RegColumns {
    pub(super) fn reset(&mut self, regs: usize, leaders: usize) {
        self.offsets.clear();
        self.offsets.resize(regs, usize::MAX);
        self.next = 0;
        self.leaders = leaders;
    }

    #[inline(always)]
    pub(super) fn get(&self, reg: usize, leader: usize) -> FastRegType {
        debug_assert_ne!(self.offsets[reg], usize::MAX);
        self.slots[self.offsets[reg] + leader]
    }

    #[inline(always)]
    pub(super) fn set(&mut self, reg: usize, leader: usize, ty: FastRegType) {
        let offset = &mut self.offsets[reg];
        if *offset == usize::MAX {
            *offset = self.next;
            self.next += self.leaders;
            if self.slots.len() < self.next {
                self.slots.resize(self.next, FastRegType::ANY);
            }
        }
        self.slots[*offset + leader] = ty;
    }
}

// @ref LLP 0007.012#2.3 — the first simple type seen for each register
// is stable for one analysis. A remembered bit encodes that exact type,
// including the upvalue index. All other non-Any types use the flat buffer.
#[derive(Clone, Copy, Default)]
pub(super) struct RegMasks {
    pub(super) non_any: [u64; 4],
    pub(super) remembered: [u64; 4],
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum InitialType {
    Cell,
    Object,
    Upval(u8),
}

impl InitialType {
    #[inline(always)]
    pub(super) const fn fast_ty(self) -> FastRegType {
        match self {
            Self::Cell => FastRegType::CELL,
            Self::Object => FastRegType::OBJECT,
            Self::Upval(u) => FastRegType::upval(u),
        }
    }
}

/// Fixed 256-slot register array giving zero-bounds-check indexing for every `u8` register.
pub(super) struct RegState<'a, const NARROW_REGS: bool> {
    pub(super) regs: &'a mut [FastRegType; 256],
    pub(super) nr: usize,
    pub(super) masks: RegMasks,
    pub(super) initial: &'a mut [Option<InitialType>],
}

impl<'a, const NARROW_REGS: bool> RegState<'a, NARROW_REGS> {
    pub(super) fn reset(
        buf: &'a mut Vec<FastRegType>,
        initial_buf: &'a mut Vec<Option<InitialType>>,
        nr: usize,
        single_block: bool,
    ) -> Self {
        if buf.len() != 256 {
            buf.resize(256, FastRegType::ANY);
        }
        buf[..nr].fill(FastRegType::ANY);
        initial_buf.clear();
        if !single_block {
            initial_buf.resize(nr, None);
        }
        let regs: &'a mut [FastRegType; 256] = buf.as_mut_slice().try_into().unwrap();
        Self {
            regs,
            nr,
            masks: RegMasks::default(),
            initial: initial_buf.as_mut_slice(),
        }
    }

    #[inline(always)]
    pub(super) fn get(&self, r: usize) -> FastRegType {
        self.regs[r]
    }

    #[inline(always)]
    pub(super) fn set<const SINGLE_BLOCK: bool>(&mut self, r: usize, ty: FastRegType) {
        if SINGLE_BLOCK {
            self.regs[r] = ty;
            return;
        }
        // @ref LLP 0007.012#2.3 — Any already has both mask bits clear.
        if ty.tag == TAG_ANY && self.regs[r].tag == TAG_ANY {
            return;
        }
        self.regs[r] = ty;
        let bit = 1u64 << (r & 63);
        let word = if NARROW_REGS { 0 } else { r >> 6 };
        self.masks.remembered[word] &= !bit;
        if ty.tag == TAG_ANY {
            self.masks.non_any[word] &= !bit;
            return;
        }
        self.masks.non_any[word] |= bit;
        let tag = match ty.tag {
            TAG_CELL => InitialType::Cell,
            TAG_OBJECT => InitialType::Object,
            TAG_UPVAL => InitialType::Upval(ty.payload as u8),
            _ => return,
        };
        if *self.initial[r].get_or_insert(tag) == tag {
            self.masks.remembered[word] |= bit;
        }
    }

    #[inline(always)]
    pub(super) fn load_from_narrow(&mut self, src: &RegColumns, lid: usize, (sm, known): (u64, u64)) {
        let mut clear = self.masks.non_any[0] & !sm;
        while clear != 0 {
            self.regs[clear.trailing_zeros() as usize] = FastRegType::ANY;
            clear &= clear - 1;
        }
        let mut restore = known & !self.masks.remembered[0];
        while restore != 0 {
            let r = restore.trailing_zeros() as usize;
            self.regs[r] = self.initial[r].expect("remembered register").fast_ty();
            restore &= restore - 1;
        }
        let mut copy = sm & !known;
        while copy != 0 {
            let r = copy.trailing_zeros() as usize;
            self.regs[r] = src.get(r, lid);
            copy &= copy - 1;
        }
        self.masks.non_any[0] = sm;
        self.masks.remembered[0] = known;
    }

    #[inline(always)]
    pub(super) fn load_from(&mut self, src: &RegColumns, lid: usize, masks: RegMasks) {
        let RegMasks {
            non_any: src_mask,
            remembered: known,
        } = masks;
        for (w, &sm) in src_mask[..self.nr.div_ceil(64)].iter().enumerate() {
            let mut clear = self.masks.non_any[w] & !sm;
            while clear != 0 {
                self.regs[(w << 6) | (clear.trailing_zeros() as usize)] = FastRegType::ANY;
                clear &= clear - 1;
            }
            let mut restore = known[w] & !self.masks.remembered[w];
            while restore != 0 {
                let r = (w << 6) | (restore.trailing_zeros() as usize);
                self.regs[r] = self.initial[r].expect("remembered register").fast_ty();
                restore &= restore - 1;
            }
            let mut copy = sm & !known[w];
            while copy != 0 {
                let r = (w << 6) | (copy.trailing_zeros() as usize);
                self.regs[r] = src.get(r, lid);
                copy &= copy - 1;
            }
        }
        self.masks = masks;
    }
}

// @ref LLP 0007.012#2.3 — Capturing the PC in per-instruction closures
// forced stack stores even for opcodes with no operand checks. Only the
// ordinary JS value gate needs to be inlined at every call site.
pub(crate) struct OperandChecks<'a> {
    pub(crate) func_id: u32,
    pub(crate) child_demands: DemandMap<'a>,
    pub(crate) enforce_complete: bool,
}

impl OperandChecks<'_> {
    #[inline(always)]
    pub(crate) fn js(
        &self,
        pc: usize,
        ty: FastRegType,
        wide: &[RegType],
        demands: &mut UpvalDemands,
    ) -> Result<(), VerifyError> {
        // Every fast branch still delegates the admissibility decision to the Verus-proved
        // `verify_core::check_js_val_operand_kind` (`#[inline(always)]`) so constant variants
        // fold cleanly while preserving the single-source proof boundary.
        if ty.tag < TAG_CELL {
            let rt = match ty.tag {
                TAG_ANY => RegType::Any,
                TAG_OBJECT => RegType::Object,
                _ => RegType::ConstStr(ty.payload),
            };
            if matches!(
                check_js_val_operand_kind(rt, demands.cell, self.enforce_complete, true),
                JsValCheckResult::Ok
            ) {
                return Ok(());
            }
        }
        if ty.tag == TAG_UPVAL {
            let rt = RegType::Upval(ty.payload as u8);
            if let JsValCheckResult::DemandUpvalValue(u) =
                check_js_val_operand_kind(rt, demands.cell, self.enforce_complete, true)
            {
                demands.value.set(u);
                return Ok(());
            }
            return self.js_slow(pc, rt, demands);
        }
        if ty.tag == TAG_CLOSURE_SMALL {
            let cfn = u32::from(ty.fn_id);
            let cell_init = UpvalMask {
                w0: u64::from(ty.payload),
                w1: 0,
                w2: 0,
                w3: 0,
            };
            let closed_init = if self.enforce_complete {
                is_closure_initialized(cfn, cell_init, self.child_demands)
            } else {
                true
            };
            let rt = RegType::Closure {
                fn_id: cfn,
                nuv: ty.aux,
                cell_init,
            };
            if matches!(
                check_js_val_operand_kind(rt, demands.cell, self.enforce_complete, closed_init),
                JsValCheckResult::Ok
            ) {
                return Ok(());
            }
            return self.js_slow(pc, rt, demands);
        }
        self.js_slow(pc, ty.to_reg_type(wide), demands)
    }

    #[inline(never)]
    fn js_slow(
        &self,
        pc: usize,
        ty: RegType,
        demands: &mut UpvalDemands,
    ) -> Result<(), VerifyError> {
        let func_id = self.func_id;
        let closure_init = match ty {
            RegType::Closure {
                fn_id: cfn,
                cell_init,
                ..
            } => is_closure_initialized(cfn, cell_init, self.child_demands),
            _ => true,
        };
        match check_js_val_operand_kind(ty, demands.cell, self.enforce_complete, closure_init) {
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

    #[inline(always)]
    pub(crate) fn cell(
        &self,
        pc: usize,
        ty: FastRegType,
        wide: &[RegType],
        demands: &mut UpvalDemands,
    ) -> Result<(), VerifyError> {
        if ty.tag == TAG_CELL {
            if matches!(
                check_cell_operand_kind(RegType::Cell, demands.value),
                CellCheckResult::OkCell
            ) {
                return Ok(());
            }
        } else if ty.tag == TAG_UPVAL {
            let rt = RegType::Upval(ty.payload as u8);
            if let CellCheckResult::DemandUpvalCell(u) =
                check_cell_operand_kind(rt, demands.value)
            {
                demands.cell.set(u);
                return Ok(());
            }
            return self.cell_slow(pc, rt, demands);
        }
        self.cell_slow(pc, ty.to_reg_type(wide), demands)
    }

    #[inline(never)]
    fn cell_slow(
        &self,
        pc: usize,
        ty: RegType,
        demands: &mut UpvalDemands,
    ) -> Result<(), VerifyError> {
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

    pub(super) fn capture(
        &self,
        pc: usize,
        ty: FastRegType,
        wide: &[RegType],
    ) -> Result<(), VerifyError> {
        if ty.tag < TAG_CONFLICT || ty.tag == TAG_UPVAL || ty.tag == TAG_MAYBE_UPVALS_LO {
            return Ok(());
        }
        if ty.tag == TAG_CLOSURE_SMALL {
            if !self.enforce_complete {
                return Ok(());
            }
            let req = self
                .child_demands
                .get(u32::from(ty.fn_id))
                .unwrap_or_default()
                .cell;
            if (req.w0 & !u64::from(ty.payload)) == 0 && (req.w1 | req.w2 | req.w3) == 0 {
                return Ok(());
            }
            return Err(VerifyError::new(
                "inst.closure_uninit",
                format!(
                    "fn {} pc {pc}: closure for fn {} missing cell upvalues",
                    self.func_id, ty.fn_id
                ),
            ));
        }
        let func_id = self.func_id;
        match ty.to_reg_type(wide) {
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
