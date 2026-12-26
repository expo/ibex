//! Deterministic fuel accounting and resumable pause/resume execution helpers for `Vm`.
//!
//! @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch — deterministic resumable fuel

use crate::abi::{
    DISPATCH_BUDGET, DISPATCH_OK, DISPATCH_OOM, DISPATCH_THROW, DISPATCH_VERIFY_ERR,
};
use crate::promise::DrainStepOutcome;
use crate::vm::{DEFAULT_FUEL_SLICE, RunOutcome, Vm, VmError};
use ibex_heap::{CellHeader, CellKind, ClosureCell, OutOfMemory};
use ibex_value::{HeapPtr32, Value};

/// @ref LLP 0031.017#review-and-revision — resumable traversals cannot replay prior observations.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum RuntimeCharge {
    #[default]
    Ordinary,
    OneShot,
    Traversal,
}

pub(crate) const TURN_IDLE: u32 = 0;
pub(crate) const TURN_PAUSED_MODULE: u32 = 1;
pub(crate) const TURN_PAUSED_DRAIN_QUEUE: u32 = 2;
pub(crate) const TURN_PAUSED_DRAIN_FRAME: u32 = 3;
pub(crate) const TURN_DRAINING_SYNC: u32 = 4;

impl Vm {
    /// Exact deterministic fuel units spent in this VM so far (identical across x86_64 and arm64).
    #[inline]
    pub fn fuel_spent(&self) -> u64 {
        self.state.fuel_spent
    }

    /// Remaining fuel budget (`u64::MAX` means unlimited).
    #[inline]
    pub fn fuel_remaining(&self) -> u64 {
        self.state.fuel_remaining_u64
    }

    /// Set or add fuel budget (`u64::MAX` for unlimited).
    pub fn set_fuel_budget(&mut self, budget: u64) {
        self.restore_unlimited_after_drain = false;
        self.state.fuel_remaining_u64 = budget;
        self.state.fuel_remaining = budget.min(u32::MAX as u64) as u32;
        self.refresh_fast_ext_guards();
    }

    /// Install or clear an optional wall-clock preemption deadline.
    ///
    /// Checked at every `ibex_slow_budget` refill and inside `charge_fuel`/`charge_runtime_fuel`
    /// (preempting tight loops, `JSON`, and `RegExp`). When `None`, execution is 100%
    /// deterministic fuel-only stepping with zero clock syscalls.
    ///
    /// @ref LLP 0006.001#2-phase-0-prerequisites-in-ibex3-explicit-exists-vs-to-build — wall-clock deadline preemption
    pub fn set_deadline(&mut self, deadline: Option<std::time::Instant>) {
        self.deadline = deadline;
        self.timed_out = false;
        self.refresh_fast_ext_guards();
    }

    /// Install or clear an optional host preemption predicate polled alongside
    /// [`Self::set_deadline`] at every fuel-slice refill, native call boundary, and
    /// runtime-fuel check (for example, a `CLOCK_THREAD_CPUTIME_ID` thread-CPU budget).
    /// Returning `true` terminates execution with `VmError::BudgetExceeded`.
    pub fn set_preempt_check(&mut self, check: Option<Box<dyn Fn() -> bool>>) {
        self.preempt_check = check;
        self.timed_out = false;
        self.refresh_fast_ext_guards();
    }

    /// Clear any latched timeout flag before starting a new turn on a reused VM.
    #[inline]
    pub fn clear_timed_out(&mut self) {
        self.timed_out = false;
    }

    #[inline]
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline
    }

    /// Returns `true` if the most recent execution was preempted by the wall-clock deadline.
    #[inline]
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// Whether fuel or the wall-clock deadline stopped the most recent execution: the deadline
    /// fired, nested overdraw ran out, or dispatch recorded `DISPATCH_BUDGET`. An ordinary
    /// throw never sets it, even one raised after the turn's last fuel unit was spent.
    #[inline]
    pub fn budget_exhausted(&self) -> bool {
        self.timed_out
            || self.interrupted_abort
            || self.overdraw_exceeded
            || self.state.status == DISPATCH_BUDGET
    }

    /// Whether memory stopped the most recent execution: the heap is poisoned, the atom table is
    /// full, or dispatch recorded `DISPATCH_OOM`. An embedder reads this one predicate wherever
    /// it classifies a turn, since an allocation refused outside the heap (an atom interned by a
    /// guest `toString`) poisons nothing.
    #[inline]
    pub fn memory_exhausted(&self) -> bool {
        self.heap.is_poisoned() || self.roots.atoms.is_oom() || self.state.status == DISPATCH_OOM
    }

    /// GC-safe allocation synchronized with `VmState`.
    ///
    /// A cell that fits in the nursery needs no exchange of state with the heap,
    /// as long as nothing waits to be charged, collected or published to C.
    ///
    /// @ref LLP 0007.011#24-nursery-bump-alloc-for-nativefncell-arraycell--promise-reactions-pic_cachers-arrayrs-promisers — which checks replace the exchange
    #[inline]
    pub fn alloc_gc(&mut self, size: usize) -> Result<HeapPtr32, OutOfMemory> {
        let (start, end) = (self.state.nursery_ptr, self.state.nursery_end);
        if size <= 1024
            && self.can_nursery_bump()
            && self.state.proto_epoch == self.shapes.proto_epoch
            && self.tables_published()
            && self.roots.atoms.pending_bytes() | self.shapes.pending_bytes() | self.symbols.pending_bytes() == 0
            && end.saturating_sub(start) as usize >= size.next_multiple_of(8)
        {
            self.heap.nursery_ptr = start;
            // C allocates up to nursery_end unchecked, so that too must stay within the limit.
            let room = self.heap.max_heap_bytes.saturating_sub(self.heap.charged_bytes());
            if (end - start) as usize <= room
                && let Some(cell) = self.heap.try_alloc_nursery(size)
            {
                self.state.nursery_ptr = self.heap.nursery_ptr;
                #[cfg(debug_assertions)]
                self.assert_state_synced();
                return Ok(cell);
            }
        }
        self.alloc_gc_synced(size)
    }

    /// Whether C holds the current address and length of every table that Rust can move.
    #[inline]
    pub(crate) fn tables_published(&self) -> bool {
        let state = &self.state;
        let regexps = &self.regexps.fast_table;
        self.bound_fn_fast.entries.len() == self.roots.bound_callbacks.len()
            && (state.bound_fn_fast, state.num_bound_fn_fast as usize)
                == (self.bound_fn_fast.entries.as_ptr(), self.bound_fn_fast.entries.len())
            && (state.ept_entries, state.ept_len) == self.heap.ept.gc_raw_parts()
            && (state.arena_ept_entries, state.arena_ept_len) == self.heap.ept.arena_raw_parts()
            && (state.cap_fast_entries, state.num_cap_fast) == self.roots.cap_table.fast_raw_parts()
            && (state.regexp_fast, state.num_regexp_fast as usize) == (regexps.as_ptr(), regexps.len())
    }

    /// Check that a full exchange would have told C nothing new.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_state_synced(&mut self) {
        use crate::abi::VmState;
        // Setting up a realm ends with an exchange, before any code can run.
        if self.modules.is_empty() {
            return;
        }
        // Whole words: this runs for every small allocation of an unoptimized build.
        const { assert!(align_of::<VmState>() >= 8 && size_of::<VmState>().is_multiple_of(8)) };
        let words = |vm: &Self| -> Vec<u64> {
            let state = (&raw const *vm.state).cast::<u64>();
            // SAFETY: reads the aligned words of one live VmState.
            (0..size_of::<VmState>() / 8).map(|i| unsafe { state.add(i).read_volatile() }).collect()
        };
        self.state.invalidate_weak_offsets();
        let end = self.state.nursery_end;
        #[cfg(all(unix, feature = "jit", target_arch = "x86_64"))]
        let generation = self.state.forward_proof_generation;
        let before = words(self);
        self.sync_state_from_heap();
        // C may go on using a smaller figure than the heap allows.
        assert!(end <= self.state.nursery_end, "nursery_end {end} > {}", self.state.nursery_end);
        self.state.nursery_end = end;
        // Each exchange starts a new generation of proofs. An allocation that moves no
        // cell leaves the old ones true, so the counter itself is not stale.
        #[cfg(all(unix, feature = "jit", target_arch = "x86_64"))]
        {
            self.state.forward_proof_generation = generation;
        }
        let after = words(self);
        if before != after {
            let stale: Vec<usize> = (0..before.len()).filter(|&i| before[i] != after[i]).map(|i| i * 8).collect();
            panic!("allocation skipped a needed sync of VmState words at bytes {stale:?}");
        }
    }

    /// Record `exc` as the pending throw of the dispatch loop, unless the turn has ended (see
    /// `end_turn_if_spent`): guest `catch` never observes an exhausted budget or memory.
    pub(crate) fn record_throw(&mut self, exc: Value) {
        if !self.end_turn_if_spent() {
            self.roots.pending_exception = exc;
            self.state.exception = exc;
            self.state.status = DISPATCH_THROW;
        }
    }

    /// Record `DISPATCH_BUDGET` if fuel or the deadline is spent, else `DISPATCH_OOM` if the
    /// heap is poisoned, the atom table is full or OOM was recorded, and say whether either
    /// holds. A slow path calls it before it throws and after it returns normally, since a
    /// helper may swallow a refused call and a frame entered after the refusal resets the status.
    pub(crate) fn end_turn_if_spent(&mut self) -> bool {
        if self.budget_exhausted() {
            self.state.status = DISPATCH_BUDGET;
        } else if self.memory_exhausted() {
            self.state.status = DISPATCH_OOM;
        } else {
            return false;
        }
        true
    }

    #[inline]
    pub fn check_deadline(&mut self) -> bool {
        if self.timed_out {
            return true;
        }
        if let Some(dl) = self.deadline
            && std::time::Instant::now() >= dl
        {
            self.timed_out = true;
            return true;
        }
        if let Some(ref check) = self.preempt_check
            && check()
        {
            self.timed_out = true;
            return true;
        }
        false
    }

    /// Total fuel currently available (active dispatch slice + reserve + bounded nested overdraw
    /// if inside synchronous Rust reentrancy), or `u64::MAX` if unlimited.
    #[inline]
    pub(crate) fn available_fuel(&self) -> u64 {
        if self.timed_out
            || self.interrupted_abort
            || self.poll_interrupt() == crate::interrupt::InterruptKind::Abort
            || self
                .deadline
                .is_some_and(|dl| std::time::Instant::now() >= dl)
            || self.preempt_check.as_ref().is_some_and(|check| check())
        {
            return 0;
        }
        if self.state.fuel_remaining_u64 == u64::MAX {
            u64::MAX
        } else {
            let slice_left = self
                .state
                .fuel_budget_left
                .min(self.state.fuel_slice_granted) as u64;
            let base = self.state.fuel_remaining_u64.saturating_add(slice_left);
            if self.nested_rust_depth > 0 {
                let overdraw_avail = self
                    .nested_overdraw_cap
                    .saturating_sub(self.nested_overdraw_used);
                base.saturating_add(overdraw_avail)
            } else {
                base
            }
        }
    }

    /// Charge `units` of fuel from a Rust runtime helper that may be invoked either
    /// directly or from inside an active `dispatch.c` fuel slice (e.g. RegExp builtins).
    ///
    /// Every refusal records `DISPATCH_BUDGET` before it returns, so a helper that maps the
    /// error to a thrown value still ends the turn: guest `catch` never observes exhaustion.
    #[inline]
    pub fn charge_runtime_fuel(&mut self, units: u64) -> Result<(), VmError> {
        self.charge_runtime_fuel_inner(units, false)
    }

    /// Retain the ordinary balance across retries. The unwind sentinel isn't spendable fuel.
    pub(crate) fn defer_unpaid_charge(&mut self, units: u64) -> bool {
        let left = if self.overdraw_slice_active {
            0
        } else {
            self.state
                .fuel_budget_left
                .min(self.state.fuel_slice_granted)
        };
        if units
            <= self
                .state
                .fuel_remaining_u64
                .saturating_add(u64::from(left))
        {
            return false;
        }
        self.settle_fuel_slice();
        // A refusal bypasses dispatch_native, which normally polls at the call boundary.
        self.check_deadline();
        self.check_interrupt_abort();
        self.mark_budget_exceeded();
        true
    }

    /// @ref LLP 0031.007#charge — an enclosing native call may already have run guest code.
    #[inline]
    pub(crate) fn charge_synchronous_fuel(&mut self, units: u64) -> Result<(), VmError> {
        self.charge_runtime_fuel_inner(units, true)
    }

    /// @ref LLP 0031.002#resumption — a synchronous array traversal cannot replay earlier callbacks.
    #[inline]
    pub(crate) fn charge_array_callback_step(&mut self, step: u64) -> Result<(), Value> {
        if (step & 1023) == 1023 {
            self.charge_synchronous_fuel(1024)
                .map_err(|_| Value::UNDEFINED)?;
        }
        Ok(())
    }

    #[inline]
    fn charge_runtime_fuel_inner(&mut self, units: u64, synchronous: bool) -> Result<(), VmError> {
        if self.check_deadline() || self.check_interrupt_abort() {
            self.mark_budget_exceeded();
            return Err(VmError::BudgetExceeded);
        }
        if self.state.fuel_remaining_u64 == u64::MAX {
            self.state.fuel_spent = self.state.fuel_spent.saturating_add(units);
            return Ok(());
        }
        let in_slice = self.state.fuel_slice_granted > 0;
        if in_slice {
            self.settle_fuel_slice();
        }
        // Borrow only for the charge itself. Return to the outer slice with the
        // usual one-unit sentinel so dispatch can commit the result before pausing.
        let committed = in_slice && self.allow_pause_active
            && (synchronous || self.runtime_charge == RuntimeCharge::Traversal);
        let res = self.charge_fuel_inner(units, committed);
        if in_slice && res.is_ok() && self.take_fuel_slice() == 0 {
            if self.nested_rust_depth > 0 {
                if self.take_overdraw_slice() == 0 {
                    self.mark_budget_exceeded();
                    return Err(VmError::BudgetExceeded);
                }
            } else {
                self.install_unwind_sentinel_slice();
            }
        }
        res
    }

    /// Record `DISPATCH_BUDGET` pause state when a native runtime helper exhausts host fuel.
    pub(crate) fn mark_budget_exceeded(&mut self) {
        self.state.status = DISPATCH_BUDGET;
        self.state.fuel_budget_left = 0;
        self.state.fuel_slice_granted = 0;
        if self.last_stop_context.is_none()
            && self.last_pause_reason != Some(crate::interrupt::PauseReason::Interrupt)
        {
            let reason = self.classify_budget_stop_reason();
            self.record_stop_context(reason);
        }
        if self.roots.active_frames > 0 && !self.state.fp.is_null() && !self.state.funcs.is_null() {
            unsafe {
                let fp = &*self.state.fp;
                self.state.paused_regs = fp.regs;
                self.state.paused_ics = (*self.state.funcs.add(fp.fn_id as usize)).ics;
            }
        }
    }

    /// Charge `units` of deterministic fuel from Rust runtime helpers (microtasks, RegExp, JSON).
    #[inline]
    pub fn charge_fuel(&mut self, units: u64) -> Result<(), VmError> {
        self.charge_fuel_inner(units, false)
    }

    #[inline]
    fn charge_fuel_inner(&mut self, units: u64, committed: bool) -> Result<(), VmError> {
        if self.check_deadline() || self.check_interrupt_abort() {
            self.mark_budget_exceeded();
            return Err(VmError::BudgetExceeded);
        }
        if self.state.fuel_remaining_u64 == u64::MAX {
            self.state.fuel_spent = self.state.fuel_spent.saturating_add(units);
            return Ok(());
        }
        if self.state.fuel_remaining_u64 >= units {
            self.state.fuel_remaining_u64 -= units;
            self.state.fuel_spent = self.state.fuel_spent.saturating_add(units);
            return Ok(());
        }
        if self.nested_rust_depth > 0 || committed {
            let rem = self.state.fuel_remaining_u64;
            let need = units - rem;
            if self.nested_overdraw_used.saturating_add(need) <= self.nested_overdraw_cap {
                self.pause_pending = true;
                self.state.fuel_remaining_u64 = 0;
                self.nested_overdraw_used += need;
                self.state.fuel_spent = self.state.fuel_spent.saturating_add(units);
                return Ok(());
            }
            self.overdraw_exceeded = true;
        }
        self.state.fuel_spent = self
            .state
            .fuel_spent
            .saturating_add(self.state.fuel_remaining_u64);
        self.state.fuel_remaining_u64 = 0;
        self.mark_budget_exceeded();
        Err(VmError::BudgetExceeded)
    }

    #[inline]
    pub(crate) fn may_scope_traversal(&self) -> bool {
        self.state.fuel_remaining_u64 != u64::MAX
            && self.allow_pause_active
            && self.runtime_charge == RuntimeCharge::Ordinary
    }

    /// @ref LLP 0031.017#execution-mode — finish one traversal and repay its charge afterwards.
    pub(crate) fn in_traversal<T>(&mut self, f: impl FnOnce(&mut Vm) -> T) -> T {
        if !self.may_scope_traversal() {
            return f(self);
        }
        self.runtime_charge = RuntimeCharge::Traversal;
        let result = f(self);
        self.runtime_charge = RuntimeCharge::Ordinary;
        result
    }

    /// Charge 64 fuel units for every completed 64-hop prototype/proxy/bound-function block.
    /// Uses bounded synchronous fuel in repayable turns so short grants do not restart paid blocks.
    #[inline]
    pub(crate) fn charge_proto_walk_step(&mut self, hops: &mut u32) -> Result<bool, Value> {
        *hops += 1;
        if *hops < 64 {
            return Ok(false);
        }
        // @ref LLP 0031.017#execution-mode — do not restart a paid prefix.
        let charge = if self.may_scope_traversal() {
            self.charge_synchronous_fuel(64)
        } else {
            self.charge_runtime_fuel(64)
        };
        charge.map_err(|_| Value::UNDEFINED)?;
        *hops = 0;
        Ok(true)
    }

    /// @ref LLP 0005.001#tier-3--persistent-hostroot-hostpromise-bounded-overdraw-fuel-and-idle-drain-cratesibex-vmsrchostrs — complete a native call that cannot safely replay guest effects
    pub(crate) fn continue_after_effects<T>(&mut self, f: impl FnOnce(&mut Vm) -> T) -> T {
        // @ref LLP 0031.017#review-and-revision — a one-shot run cannot
        // repay a borrowed grant, even after an observable argument read.
        if self.runtime_charge == RuntimeCharge::OneShot
            || !self.allow_pause_active
            || self.nested_rust_depth != 0
            || self.state.fuel_remaining_u64 == u64::MAX
            || self.roots.active_frames == 0
        {
            return f(self);
        }
        self.nested_rust_depth += 1;
        let result = f(self);
        self.nested_rust_depth -= 1;
        if self.overdraw_slice_active && self.state.status == DISPATCH_OK {
            self.settle_fuel_slice();
            self.install_unwind_sentinel_slice();
        }
        result
    }

    /// Grant a bounded overdraw slice while unwinding a synchronous Rust reentrant frame.
    ///
    /// @ref LLP 0005.001#tier-3--persistent-hostroot-hostpromise-bounded-overdraw-fuel-and-idle-drain-cratesibex-vmsrchostrs — bounded nested-frame fuel overdraw
    #[inline]
    pub(crate) fn take_overdraw_slice(&mut self) -> u32 {
        let avail = self
            .nested_overdraw_cap
            .saturating_sub(self.nested_overdraw_used);
        if avail == 0 {
            self.overdraw_exceeded = true;
            self.state.fuel_slice_granted = 0;
            self.state.fuel_budget_left = 0;
            return 0;
        }
        let grant = avail.min(DEFAULT_FUEL_SLICE as u64) as u32;
        self.pause_pending = true;
        self.nested_overdraw_used += grant as u64;
        self.overdraw_slice_active = true;
        self.state.fuel_slice_granted = grant;
        self.state.fuel_budget_left = grant;
        grant
    }

    /// Install a 1-unit sentinel slice when returning `DISPATCH_OK` from a nested frame back to an
    /// outer `dispatch.c` frame at fuel 0, so `dispatch.c` commits the call result and pauses on
    /// the next fuel check instead of underflowing `--budget`.
    #[inline]
    pub(crate) fn install_unwind_sentinel_slice(&mut self) {
        self.pause_pending = true;
        self.overdraw_slice_active = true;
        self.nested_overdraw_used = self.nested_overdraw_used.saturating_add(1);
        self.state.fuel_slice_granted = 1;
        self.state.fuel_budget_left = 1;
    }

    #[inline]
    pub(crate) fn reset_overdraw_flags(&mut self) {
        self.pause_pending = false;
        self.overdraw_slice_active = false;
        self.overdraw_exceeded = false;
    }

    #[inline]
    pub(crate) fn clear_overdraw_state(&mut self) {
        self.pause_pending = false;
        self.nested_overdraw_used = 0;
        self.overdraw_slice_active = false;
        self.overdraw_exceeded = false;
    }

    /// Apply `extra_fuel` during `resume_with_fuel`, repaying any accumulated nested-frame
    /// overdraw debt before crediting net fuel. Returns `true` if execution may proceed, or
    /// `false` if `extra_fuel` was fully absorbed by overdraw debt.
    #[inline]
    fn apply_resume_fuel(&mut self, extra_fuel: u64) -> bool {
        if self.state.fuel_remaining_u64 == u64::MAX {
            return true;
        }
        if self.nested_overdraw_used > 0 {
            if extra_fuel <= self.nested_overdraw_used {
                self.nested_overdraw_used -= extra_fuel;
                return false;
            }
            let net = extra_fuel - self.nested_overdraw_used;
            self.nested_overdraw_used = 0;
            self.state.fuel_remaining_u64 = self.state.fuel_remaining_u64.saturating_add(net);
        } else {
            self.state.fuel_remaining_u64 =
                self.state.fuel_remaining_u64.saturating_add(extra_fuel);
        }
        true
    }

    #[inline]
    pub(crate) fn take_fuel_slice(&mut self) -> u32 {
        self.overdraw_slice_active = false;
        if self.check_deadline() || self.check_interrupt_abort() {
            self.state.fuel_slice_granted = 0;
            self.state.fuel_budget_left = 0;
            return 0;
        }
        if self.allow_pause_active
            && self.nested_rust_depth == 0
            && self.poll_interrupt() == crate::interrupt::InterruptKind::Pause
        {
            self.last_pause_reason = Some(crate::interrupt::PauseReason::Interrupt);
            self.state.fuel_slice_granted = 0;
            self.state.fuel_budget_left = 0;
            return 0;
        }
        if self.state.fuel_remaining_u64 == u64::MAX {
            return self.grant_unlimited_slice();
        }
        let grant = self.state.fuel_remaining_u64.min(DEFAULT_FUEL_SLICE as u64) as u32;
        self.state.fuel_remaining_u64 -= grant as u64;
        self.state.fuel_slice_granted = grant;
        self.state.fuel_budget_left = grant;
        grant
    }

    #[inline]
    fn grant_unlimited_slice(&mut self) -> u32 {
        self.state.fuel_slice_granted = DEFAULT_FUEL_SLICE;
        self.state.fuel_budget_left = DEFAULT_FUEL_SLICE;
        DEFAULT_FUEL_SLICE
    }

    // @ref LLP 0032.002#2.4 — a verified job can renew its unlimited grant in place.
    // No poll or guest operation intervenes between revalidation and the new slice.
    #[inline]
    pub(crate) fn renew_job_slice(&mut self) -> u32 {
        debug_assert_eq!(self.state.fuel_remaining_u64, u64::MAX);
        debug_assert!(!self.overdraw_slice_active);
        let spent = self.state.fuel_slice_granted.saturating_sub(self.state.fuel_budget_left);
        self.state.fuel_spent = self.state.fuel_spent.saturating_add(u64::from(spent) + 1);
        self.grant_unlimited_slice()
    }

    #[inline]
    pub(crate) fn settle_fuel_slice(&mut self) {
        let left = self
            .state
            .fuel_budget_left
            .min(self.state.fuel_slice_granted);
        let spent = (self.state.fuel_slice_granted - left) as u64;
        self.state.fuel_spent = self.state.fuel_spent.saturating_add(spent);
        if self.overdraw_slice_active {
            self.nested_overdraw_used = self.nested_overdraw_used.saturating_sub(left as u64);
            self.overdraw_slice_active = false;
        } else if self.state.fuel_remaining_u64 != u64::MAX {
            self.state.fuel_remaining_u64 =
                self.state.fuel_remaining_u64.saturating_add(left as u64);
        }
        self.state.fuel_slice_granted = 0;
        self.state.fuel_budget_left = 0;
    }

    // @ref LLP 0031.017#review-and-revision — keep interrupt diagnostics, reject traversal debt
    // and discard the continuation when the caller has no way to resume.
    pub(crate) fn run_module_once(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<RunOutcome, VmError>,
    ) -> Result<Value, VmError> {
        let previous = core::mem::replace(&mut self.runtime_charge, RuntimeCharge::OneShot);
        let outcome = run(self);
        self.runtime_charge = previous;
        match outcome? {
            RunOutcome::Completed(v) => Ok(v),
            RunOutcome::OutOfFuel => {
                if self.last_stop_context.is_none() {
                    let reason = if self.last_pause_reason
                        == Some(crate::interrupt::PauseReason::Interrupt)
                    {
                        crate::diagnostics::StopReason::Interrupted
                    } else {
                        crate::diagnostics::StopReason::OutOfFuel
                    };
                    self.record_stop_context(reason);
                }
                // Non-resumable `run_module`: abandon paused continuation so `active_frames` returns to 0
                // and subsequent `reset_from_template` / `checkpoint` / `eval` calls see a clean VM.
                self.clear_all_microtasks();
                self.clear_paused_turn();
                Err(VmError::BudgetExceeded)
            }
        }
    }

    // @ref LLP 0019.003#4-scheduling — a native promise reaction can
    // reenter through eval or Function with no JS frame. The outer drain
    // still owns its result handles, queued jobs and pause state.
    fn inside_turn(&self) -> bool {
        self.roots.active_frames > 0
            || self.nested_rust_depth > 0
            || self.state.pad0 == TURN_DRAINING_SYNC
    }

    /// Load and execute an `.ibc` module with resumable fuel stepping.
    /// Returns `Ok(RunOutcome::OutOfFuel)` if budget expires mid-execution or while draining
    /// microtasks; call `resume_with_fuel(extra)` to continue cleanly until `Completed`.
    pub fn run_module_stepped(&mut self, ibc_bytes: Vec<u8>) -> Result<RunOutcome, VmError> {
        self.run_module_stepped_with(ibc_bytes, true, None, |_| {})
    }

    pub(crate) fn run_module_stepped_with(
        &mut self,
        ibc_bytes: Vec<u8>,
        checkpoint: bool,
        entry_argument: Option<usize>,
        init: impl FnOnce(&mut crate::modules_rt::LoadedModule),
    ) -> Result<RunOutcome, VmError> {
        self.run_module_bytes_stepped_with(
            crate::modules_rt::ModuleBytes::from(ibc_bytes),
            checkpoint,
            entry_argument,
            init,
        )
    }

    pub(crate) fn run_module_bytes_stepped_with(
        &mut self,
        ibc_bytes: crate::modules_rt::ModuleBytes,
        checkpoint: bool,
        entry_argument: Option<usize>,
        init: impl FnOnce(&mut crate::modules_rt::LoadedModule),
    ) -> Result<RunOutcome, VmError> {
        let (reentrant, prev_mod) = self.prepare_run_module();
        let mod_id = self.load_module_bytes_id(ibc_bytes)?;
        init(&mut self.modules[mod_id as usize]);
        self.exec_loaded_module_stepped(mod_id, prev_mod, reentrant, checkpoint, entry_argument)
    }

    pub(crate) fn run_header_verified_stepped_with(
        &mut self,
        module: crate::modules_rt::HeaderVerifiedModule,
        checkpoint: bool,
        entry_argument: Option<usize>,
        init: impl FnOnce(&mut crate::modules_rt::LoadedModule),
    ) -> Result<RunOutcome, VmError> {
        let (reentrant, prev_mod) = self.prepare_run_module();
        let mod_id = self.load_header_verified_module_id(module)?;
        init(&mut self.modules[mod_id as usize]);
        self.exec_loaded_module_stepped(mod_id, prev_mod, reentrant, checkpoint, entry_argument)
    }

    /// Load and execute a pre-verified [`crate::VerifiedModule`] with resumable fuel stepping,
    /// enforcing all per-VM admission gates while skipping redundant bytecode verification.
    pub fn run_verified_module_stepped(
        &mut self,
        module: &crate::VerifiedModule,
    ) -> Result<RunOutcome, VmError> {
        self.run_verified_module_stepped_with(module, true)
    }

    pub(crate) fn run_verified_module_stepped_with(
        &mut self,
        module: &crate::VerifiedModule,
        checkpoint: bool,
    ) -> Result<RunOutcome, VmError> {
        let (reentrant, prev_mod) = self.prepare_run_module();
        let mod_id = self.load_verified_module_id(module)?;
        self.exec_loaded_module_stepped(mod_id, prev_mod, reentrant, checkpoint, None)
    }

    fn prepare_run_module(&mut self) -> (bool, u32) {
        self.sync_heap_from_state();
        let reentrant = self.inside_turn();
        if !reentrant {
            self.clear_paused_turn();
            self.clear_overdraw_state();
            self.interrupted_abort = false;
            self.clear_diagnostics();
        }
        (reentrant, self.active_module)
    }

    fn exec_loaded_module_stepped(
        &mut self,
        mod_id: u32,
        prev_mod: u32,
        reentrant: bool,
        checkpoint: bool,
        entry_argument: Option<usize>,
    ) -> Result<RunOutcome, VmError> {
        let entry_fn = self.modules[mod_id as usize].entry_func;
        let code_ptr = match self.ensure_verified_in(mod_id, entry_fn) {
            Ok(p) => p,
            Err(e) => {
                if reentrant {
                    self.activate_module(prev_mod);
                }
                return Err(e);
            }
        };

        let cl_ptr = match self.alloc_gc(ibex_heap::closure_size(0)) {
            Ok(p) => p,
            Err(_) => {
                if reentrant {
                    self.activate_module(prev_mod);
                }
                return Err(VmError::OutOfMemory);
            }
        };
        unsafe {
            let cl = self.heap.ptr_to_raw(cl_ptr) as *mut ClosureCell;
            (*cl).header = CellHeader::new(CellKind::Closure, 0, 0, entry_fn);
            (*cl).proto = self.roots.intrinsics.function_proto;
            (*cl).instance_shape = 0;
            (*cl).props = HeapPtr32::NULL;
            (*cl).module_id = mod_id;
        }
        let closure_val = Value::from_object(cl_ptr);
        let this_val = Value::from_object(self.roots.intrinsics.global_obj);
        let argument = entry_argument.map(|root| self.root_at(root));
        let outcome = self
            .enter_closure_inner(
                mod_id,
                entry_fn,
                code_ptr,
                closure_val,
                this_val,
                argument.as_slice(),
                !reentrant,
            )
            .map_err(|e| self.report_thrown(e));
        if reentrant {
            self.activate_module(prev_mod);
            return outcome;
        }
        match outcome {
            Ok(RunOutcome::OutOfFuel) => {
                self.state.pad0 = TURN_PAUSED_MODULE;
                Ok(RunOutcome::OutOfFuel)
            }
            // @ref LLP 0019.003#63-script-contexts — the surrounding
            // application turn owns the default context's job checkpoint.
            Ok(RunOutcome::Completed(res)) if !checkpoint && !self.pause_pending => {
                self.state.pad0 = TURN_IDLE;
                Ok(RunOutcome::Completed(res))
            }
            Ok(RunOutcome::Completed(res)) => self.begin_drain_phase(res),
            Err(VmError::BudgetExceeded) => {
                self.clear_all_microtasks();
                self.clear_overdraw_state();
                Err(VmError::BudgetExceeded)
            }
            Err(e) => Err(e),
        }
    }

    /// Invoke any callable JS `Value` with resumable fuel stepping and optional wall-clock
    /// deadline preemption, sharing `run_module_stepped`'s pause/resume and microtask drain state
    /// machine. Only the outermost call can pause.
    ///
    /// @ref LLP 0006.001#2-phase-0-prerequisites-in-ibex3-explicit-exists-vs-to-build — Vm::call_value_stepped
    pub fn call_value_stepped(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<RunOutcome, VmError> {
        if self.heap.is_poisoned() {
            return Err(VmError::OutOfMemory);
        }
        self.sync_heap_from_state();
        let reentrant = self.inside_turn();
        if !reentrant {
            self.clear_paused_turn();
            self.clear_overdraw_state();
            self.interrupted_abort = false;
            self.clear_diagnostics();
        }
        if self.check_deadline() || self.check_interrupt_abort() {
            let reason = self.classify_budget_stop_reason();
            self.record_stop_context(reason);
            return Err(VmError::BudgetExceeded);
        }
        if !callee.is_object() {
            let err = self.make_type_error("value is not a function");
            self.roots.pending_exception = err;
            return Err(VmError::Thrown(self.format_value(err)));
        }
        let prev_mod = self.active_module;
        let saved = self.push_root(callee);
        self.push_root(this_val);
        let arg_base = self.roots.handles.len();
        for &a in args {
            self.push_root(a);
        }
        let n = args.len();
        let mut stack_args = [Value::UNDEFINED; 8];
        let mut heap_args: Option<crate::root::VmScratch<Value>> = None;
        let live_args: &[Value] = if n <= 8 {
            for (i, slot) in stack_args.iter_mut().enumerate().take(n) {
                *slot = self.root_at(arg_base + i);
            }
            &stack_args[..n]
        } else {
            let Ok(mut sc) = crate::root::VmScratch::<Value>::try_with_capacity(&mut self.heap, n) else {
                self.heap.latch_oom();
                self.pop_roots(saved);
                self.state.status = crate::abi::DISPATCH_OOM;
                return Err(VmError::OutOfMemory);
            };
            for i in 0..n {
                let v = self.root_at(arg_base + i);
                if sc.try_push(&mut self.heap, v).is_err() {
                    sc.release(&mut self.heap);
                    self.heap.latch_oom();
                    self.pop_roots(saved);
                    self.state.status = crate::abi::DISPATCH_OOM;
                    return Err(VmError::OutOfMemory);
                }
            }
            heap_args = Some(sc);
            heap_args.as_ref().unwrap().as_slice()
        };
        let ptr = self.root_at(saved).as_ptr().unwrap();
        let hdr = unsafe { *(self.heap.ptr_to_raw(ptr) as *const CellHeader) };
        let outcome = match hdr.kind() {
            Some(CellKind::Closure) => {
                let (fn_id, mod_id) = unsafe {
                    let cl = &*(self.heap.ptr_to_raw(ptr) as *const ClosureCell);
                    (cl.header.extra, cl.module_id)
                };
                match self.ensure_verified_in(mod_id, fn_id) {
                    Ok(code_ptr) => {
                        let live_callee = self.root_at(saved);
                        let live_this = self.root_at(saved + 1);
                        let res = self.enter_closure_inner(
                            mod_id,
                            fn_id,
                            code_ptr,
                            live_callee,
                            live_this,
                            live_args,
                            !reentrant,
                        );
                        if let Some(sc) = heap_args.take() {
                            sc.release(&mut self.heap);
                        }
                        self.pop_roots(saved);
                        res.map_err(|e| self.report_thrown(e))
                    }
                    Err(e) => {
                        if let Some(sc) = heap_args.take() {
                            sc.release(&mut self.heap);
                        }
                        self.pop_roots(saved);
                        Err(e)
                    }
                }
            }
            Some(CellKind::NativeFn) => {
                let (extra, aux, bound_cap, name_str) = unsafe {
                    let nf = &*(self.heap.ptr_to_raw(ptr) as *const ibex_heap::NativeFnCell);
                    (nf.header.extra, nf.header.aux(), nf.bound_cap, nf.name_str)
                };
                let bid = crate::builtins::BuiltinId::from_u32(extra);
                let live_this = self.root_at(saved + 1);
                // Keep `saved` roots alive across `dispatch_native` (`LLP 0028.002` §2.1).
                let call_res = self.dispatch_native(bid, aux, name_str, live_this, live_args, bound_cap);
                if let Some(sc) = heap_args.take() {
                    sc.release(&mut self.heap);
                }
                self.pop_roots(saved);
                match call_res {
                    Ok(v) => Ok(RunOutcome::Completed(v)),
                    Err(exc) => {
                        if self.budget_exhausted() {
                            Err(VmError::BudgetExceeded)
                        } else if self.memory_exhausted() {
                            Err(VmError::OutOfMemory)
                        } else {
                            self.roots.pending_exception = exc;
                            Err(VmError::Thrown(self.format_thrown(exc)))
                        }
                    }
                }
            }
            Some(CellKind::Proxy) => {
                let live_this = self.root_at(saved + 1);
                let res = crate::collections::proxy_apply(self, ptr, live_this, live_args);
                if let Some(sc) = heap_args.take() {
                    sc.release(&mut self.heap);
                }
                self.pop_roots(saved);
                match res {
                    Ok(v) => Ok(RunOutcome::Completed(v)),
                    Err(exc) => {
                        if self.budget_exhausted() {
                            Err(VmError::BudgetExceeded)
                        } else if self.memory_exhausted() {
                            Err(VmError::OutOfMemory)
                        } else {
                            self.roots.pending_exception = exc;
                            Err(VmError::Thrown(self.format_thrown(exc)))
                        }
                    }
                }
            }
            _ => {
                if let Some(sc) = heap_args.take() {
                    sc.release(&mut self.heap);
                }
                self.pop_roots(saved);
                let err = self.make_type_error("value is not a function");
                self.roots.pending_exception = err;
                Err(VmError::Thrown(self.format_value(err)))
            }
        };
        if reentrant {
            self.activate_module(prev_mod);
            return outcome;
        }
        match outcome {
            Ok(RunOutcome::OutOfFuel) => {
                self.state.pad0 = TURN_PAUSED_MODULE;
                Ok(RunOutcome::OutOfFuel)
            }
            Ok(RunOutcome::Completed(res)) => self.begin_drain_phase(res),
            Err(VmError::BudgetExceeded) => {
                self.clear_all_microtasks();
                self.clear_overdraw_state();
                Err(VmError::BudgetExceeded)
            }
            Err(e) => Err(e),
        }
    }

    /// Resume a stepped call previously paused with `RunOutcome::OutOfFuel`, granting `extra_fuel`.
    pub fn resume_call_stepped(&mut self, extra_fuel: u64) -> Result<RunOutcome, VmError> {
        self.resume_with_fuel(extra_fuel)
    }

    /// Resume a module previously paused with `RunOutcome::OutOfFuel`, adding `extra_fuel` units.
    pub fn resume_with_fuel(&mut self, extra_fuel: u64) -> Result<RunOutcome, VmError> {
        if self.check_deadline() || self.check_interrupt_abort() {
            let reason = self.classify_budget_stop_reason();
            self.record_stop_context(reason);
            self.clear_all_microtasks();
            self.clear_paused_turn();
            return Err(VmError::BudgetExceeded);
        }
        self.last_pause_reason = None;
        let phase = if self.state.pad0 == TURN_IDLE
            && !self.state.paused_regs.is_null()
            && !self.state.cur_ip.is_null()
        {
            // Compatibility with callers (e.g. AOT stepped entry) that pause directly via
            // `enter_closure_inner(..., true)` without setting `pad0`.
            TURN_PAUSED_MODULE
        } else {
            self.state.pad0
        };

        match phase {
            TURN_IDLE => Err(VmError::Internal("no paused execution to resume".into())),
            TURN_PAUSED_DRAIN_QUEUE => {
                self.reset_overdraw_flags();
                if !self.apply_resume_fuel(extra_fuel) {
                    return Ok(RunOutcome::OutOfFuel);
                }
                self.continue_drain_phase()
            }
            TURN_PAUSED_MODULE | TURN_PAUSED_DRAIN_FRAME => {
                if self.state.paused_regs.is_null() || self.state.cur_ip.is_null() {
                    self.clear_paused_turn();
                    return Err(VmError::Internal("no paused execution to resume".into()));
                }
                self.reset_overdraw_flags();
                if !self.apply_resume_fuel(extra_fuel) {
                    return Ok(RunOutcome::OutOfFuel);
                }
                let prev_allow_pause = self.allow_pause_active;
                self.allow_pause_active = true;
                let slice = self.take_fuel_slice();
                if slice == 0 {
                    self.allow_pause_active = prev_allow_pause;
                    if self.timed_out || self.interrupted_abort || self.overdraw_exceeded {
                        let reason = self.classify_budget_stop_reason();
                        self.record_stop_context(reason);
                        self.clear_all_microtasks();
                        self.clear_paused_turn();
                        return Err(VmError::BudgetExceeded);
                    }
                    if self.last_pause_reason.is_none() {
                        self.last_pause_reason = Some(crate::interrupt::PauseReason::OutOfFuel);
                    }
                    return Ok(RunOutcome::OutOfFuel);
                }
                self.state.status = DISPATCH_OK;
                self.state.vm_ptr = (self as *mut Vm) as *mut core::ffi::c_void;
                if !self.state.fp.is_null() {
                    let cl_v = unsafe { (*self.state.fp).closure };
                    if let Some(p) = cl_v.as_ptr() {
                        let mid =
                            unsafe { (*(self.heap.ptr_to_raw(p) as *const ClosureCell)).module_id };
                        self.activate_module(mid);
                    }
                }
                self.sync_state_from_heap();
                self.watch_native_stack();

                let ip = self.state.cur_ip;
                let regs_ptr = self.state.paused_regs;
                let cage_ptr = self.state.cage_base;
                let ics_ptr = self.state.paused_ics;
                let status =
                    unsafe { self.enter_c_dispatch(ip, regs_ptr, cage_ptr, ics_ptr, slice) };
                self.allow_pause_active = prev_allow_pause;
                self.settle_fuel_slice();
                self.sync_heap_from_state();

                if phase == TURN_PAUSED_MODULE {
                    match status {
                        DISPATCH_BUDGET => {
                            if self.overdraw_exceeded || self.timed_out || self.interrupted_abort {
                                let reason = self.classify_budget_stop_reason();
                                self.record_stop_context(reason);
                                self.clear_all_microtasks();
                                self.clear_paused_turn();
                                return Err(VmError::BudgetExceeded);
                            }
                            if self.last_pause_reason.is_none() {
                                self.last_pause_reason =
                                    Some(crate::interrupt::PauseReason::OutOfFuel);
                            }
                            self.pause_pending = false;
                            self.state.pad0 = TURN_PAUSED_MODULE;
                            Ok(RunOutcome::OutOfFuel)
                        }
                        DISPATCH_OK => {
                            self.reset_paused_frames();
                            self.state.pad0 = TURN_IDLE;
                            let res = self.state.return_val;
                            self.begin_drain_phase(res)
                        }
                        DISPATCH_THROW => {
                            let exc = self.state.exception;
                            if self.last_throw_frames.is_empty()
                                || self.roots.last_throw_exc.raw() != exc.raw()
                            {
                                self.capture_throw_frames(exc);
                            }
                            self.reset_paused_frames();
                            self.state.pad0 = TURN_IDLE;
                            self.roots.pending_exception = exc;
                            let msg = self.format_thrown(exc);
                            Err(VmError::Thrown(msg))
                        }
                        DISPATCH_OOM => {
                            if self.last_stop_context.is_none() {
                                let src = self.classify_oom_source();
                                self.record_stop_context(crate::diagnostics::StopReason::Oom(src));
                            }
                            self.reset_paused_frames();
                            self.state.pad0 = TURN_IDLE;
                            Err(VmError::OutOfMemory)
                        }
                        DISPATCH_VERIFY_ERR => {
                            self.reset_paused_frames();
                            self.state.pad0 = TURN_IDLE;
                            Err(VmError::Verify("bytecode verification failed".into()))
                        }
                        other => {
                            self.reset_paused_frames();
                            self.state.pad0 = TURN_IDLE;
                            Err(VmError::Internal(format!(
                                "unexpected dispatch status {other}"
                            )))
                        }
                    }
                } else {
                    // Resuming a paused microtask JS closure frame!
                    match status {
                        DISPATCH_BUDGET => {
                            if self.overdraw_exceeded || self.timed_out || self.interrupted_abort {
                                let reason = self.classify_budget_stop_reason();
                                self.record_stop_context(reason);
                                self.clear_all_microtasks();
                                self.clear_paused_turn();
                                return Err(VmError::BudgetExceeded);
                            }
                            if self.last_pause_reason.is_none() {
                                self.last_pause_reason =
                                    Some(crate::interrupt::PauseReason::OutOfFuel);
                            }
                            self.pause_pending = false;
                            self.state.pad0 = TURN_PAUSED_DRAIN_FRAME;
                            Ok(RunOutcome::OutOfFuel)
                        }
                        DISPATCH_OK => {
                            self.reset_paused_frames();
                            let ret = self.state.return_val;
                            let base = self.state.pad1 as usize;
                            let child_val = self.root_at(base + 1);
                            self.set_root(base + 1, Value::UNDEFINED);
                            if child_val.is_object() {
                                let child_ptr = child_val.as_ptr().unwrap();
                                if let Some(h) = self.subsystems.promise
                                    && (h.resolve_promise)(self, child_ptr, ret).is_err()
                                {
                                    self.clear_paused_turn();
                                    return Err(VmError::OutOfMemory);
                                }
                            }
                            self.continue_drain_phase()
                        }
                        DISPATCH_THROW => {
                            self.reset_paused_frames();
                            let exc = self.state.exception;
                            self.state.status = DISPATCH_OK;
                            self.state.exception = Value::UNDEFINED;
                            let base = self.state.pad1 as usize;
                            let child_val = self.root_at(base + 1);
                            self.set_root(base + 1, Value::UNDEFINED);
                            if child_val.is_object() {
                                let child_ptr = child_val.as_ptr().unwrap();
                                if let Some(h) = self.subsystems.promise
                                    && (h.reject_promise)(self, child_ptr, exc).is_err()
                                {
                                    self.clear_paused_turn();
                                    return Err(VmError::OutOfMemory);
                                }
                                self.continue_drain_phase()
                            } else {
                                self.roots.pending_exception = exc;
                                let msg = self.format_thrown(exc);
                                self.clear_paused_turn();
                                Err(VmError::Thrown(msg))
                            }
                        }
                        DISPATCH_OOM => {
                            self.clear_paused_turn();
                            Err(VmError::OutOfMemory)
                        }
                        DISPATCH_VERIFY_ERR => {
                            self.clear_paused_turn();
                            Err(VmError::Verify("bytecode verification failed".into()))
                        }
                        other => {
                            self.clear_paused_turn();
                            Err(VmError::Internal(format!(
                                "unexpected dispatch status {other}"
                            )))
                        }
                    }
                }
            }
            _ => {
                self.clear_paused_turn();
                Err(VmError::Internal("no paused execution to resume".into()))
            }
        }
    }

    pub(crate) fn begin_drain_phase(&mut self, res: Value) -> Result<RunOutcome, VmError> {
        if !self.has_pending_microtasks() && !self.pause_pending {
            self.state.pad0 = TURN_IDLE;
            if self.restore_unlimited_after_drain {
                self.set_fuel_budget(u64::MAX);
            }
            return Ok(RunOutcome::Completed(res));
        }
        let base = self.roots.handles.len();
        self.state.pad1 = base as u32;
        self.push_root(res);
        self.push_root(Value::UNDEFINED); // slot for active microtask child promise
        self.state.pad0 = TURN_PAUSED_DRAIN_QUEUE;
        if self.pause_pending {
            self.pause_pending = false;
            return Ok(RunOutcome::OutOfFuel);
        }
        self.continue_drain_phase()
    }

    pub(crate) fn continue_drain_phase(&mut self) -> Result<RunOutcome, VmError> {
        let step_res = if let Some(h) = self.subsystems.promise {
            (h.drain_stepped)(self, true)
        } else {
            Ok(DrainStepOutcome::Done)
        };
        match step_res {
            Ok(DrainStepOutcome::Done) => {
                let base = self.state.pad1 as usize;
                let final_res = self.root_at(base);
                self.pop_roots(base);
                self.state.pad0 = TURN_IDLE;
                self.state.pad1 = 0;
                if self.restore_unlimited_after_drain {
                    self.set_fuel_budget(u64::MAX);
                }
                Ok(RunOutcome::Completed(final_res))
            }
            Ok(DrainStepOutcome::PausedQueue) => {
                self.state.pad0 = TURN_PAUSED_DRAIN_QUEUE;
                Ok(RunOutcome::OutOfFuel)
            }
            Ok(DrainStepOutcome::PausedFrame(child)) => {
                let base = self.state.pad1 as usize;
                let child_val = if child.is_null() {
                    Value::UNDEFINED
                } else {
                    Value::from_object(child)
                };
                self.set_root(base + 1, child_val);
                self.state.pad0 = TURN_PAUSED_DRAIN_FRAME;
                Ok(RunOutcome::OutOfFuel)
            }
            Err(e) => {
                if matches!(e, VmError::BudgetExceeded) {
                    self.clear_all_microtasks();
                }
                self.clear_paused_turn();
                Err(e)
            }
        }
    }

    pub(crate) fn clear_paused_turn(&mut self) {
        if matches!(
            self.state.pad0,
            TURN_PAUSED_DRAIN_QUEUE | TURN_PAUSED_DRAIN_FRAME
        ) {
            let base = self.state.pad1 as usize;
            if base <= self.roots.handles.len() {
                self.pop_roots(base);
            }
        }
        self.state.pad0 = TURN_IDLE;
        self.state.pad1 = 0;
        self.clear_overdraw_state();
        if self.restore_unlimited_after_drain {
            self.set_fuel_budget(u64::MAX);
        }
        self.reset_paused_frames();
    }

    /// Abandon a stepped paused turn cleanly (recording a [`crate::diagnostics::StopContext`]
    /// with live JS frames if none was recorded yet, purging pending microtasks, and resetting
    /// paused frames and drain handle roots back to `TURN_IDLE`).
    ///
    /// @ref LLP 0016.005#22-live-approval-gates--stepped-interrupthandlepause-cratesibex-agentsrcapprovalrs-srcdriverrs — clean stepped pause teardown
    pub fn abandon_paused_turn(&mut self, reason: Option<crate::diagnostics::StopReason>) {
        if let Some(r) = reason
            && self.last_stop_context.is_none()
        {
            self.record_stop_context(r);
        }
        self.clear_all_microtasks();
        self.clear_paused_turn();
    }

    #[inline]
    fn reset_paused_frames(&mut self) {
        self.roots.active_frames = 0;
        self.state.fp = self.state.frames_base;
        self.state.entry_fp = self.state.frames_base;
        self.state.cur_ip = core::ptr::null();
        self.state.paused_regs = core::ptr::null_mut();
        self.state.paused_ics = core::ptr::null_mut();
    }

    #[cold]
    #[inline(never)]
    fn handle_dispatch_native_root_imbalance(
        &mut self,
        bid: crate::builtins::BuiltinId,
        before: usize,
        after: usize,
    ) {
        if (cfg!(debug_assertions) || self.heap.gc_stress) && !self.memory_exhausted() {
            assert_eq!(
                after, before,
                "dispatch_native({bid:?}) leaked GC roots (before={before}, after={after})"
            );
        }
        if after > before {
            self.roots.handles.truncate(before);
        }
    }

    /// Lightweight state sync after an external allocation that did not trigger GC:
    /// publishes `ept_entries`/`ept_len`, falls back to a full sync if `proto_epoch` or any
    /// table pointer is stale, clamps `nursery_end` to remaining headroom, and checks parity in
    /// debug builds.
    ///
    /// @ref LLP 0007.011#2.4 -- no-GC external state sync
    #[inline]
    pub(crate) fn sync_state_after_external_no_gc(&mut self) {
        self.state.nursery_ptr = self.heap.nursery_ptr;
        let (ept_entries, ept_len) = self.heap.ept.gc_raw_parts();
        self.state.ept_entries = ept_entries;
        self.state.ept_len = ept_len;
        if self.state.proto_epoch != self.shapes.proto_epoch || !self.tables_published() {
            self.sync_state_from_heap();
            return;
        }
        if self.heap.is_poisoned() || self.heap.remembered_overflow {
            self.state.nursery_end = self.heap.nursery_ptr;
        } else {
            let rem = self.heap.max_heap_bytes.saturating_sub(self.heap.charged_bytes());
            self.state.nursery_end = self.heap.nursery_end.min(
                self.heap
                    .nursery_ptr
                    .saturating_add(rem.min(u32::MAX as usize) as u32),
            );
        }
        #[cfg(debug_assertions)]
        self.assert_state_synced();
    }

    /// Reconcile `VmState` after an external-backed allocation, running full cache/state refresh
    /// only when minor or major GC occurred.
    #[inline]
    pub(crate) fn sync_after_external(&mut self, prev_minor: u64, prev_major: u64) {
        if self.heap.minor_gcs != prev_minor || self.heap.major_gcs != prev_major {
            self.after_gc_caches(prev_minor, prev_major);
            self.sync_state_from_heap();
        } else {
            self.sync_state_after_external_no_gc();
        }
    }

    /// Shared native-call epilogue enforcing heap/atom OOM, GC root balance, deadlines, and aborts.
    #[inline]
    pub(crate) fn finish_native_call(
        &mut self,
        bid: crate::builtins::BuiltinId,
        root_depth_before: usize,
        res: Result<Value, Value>,
    ) -> Result<Value, Value> {
        if self.heap.is_poisoned()
            || self.roots.atoms.is_oom()
            || self.sync_atom_aux_bytes().is_err()
        {
            self.state.status = DISPATCH_OOM;
            let root_depth_after = self.roots.handles.len();
            if root_depth_after > root_depth_before {
                self.roots.handles.truncate(root_depth_before);
            }
            return Err(Value::UNDEFINED);
        }
        let root_depth_after = self.roots.handles.len();
        if root_depth_after != root_depth_before {
            self.handle_dispatch_native_root_imbalance(bid, root_depth_before, root_depth_after);
        }
        if self.check_deadline() || self.check_interrupt_abort() {
            self.mark_budget_exceeded();
            return Err(Value::UNDEFINED);
        }
        res
    }
}

#[cfg(test)]
#[path = "fuel_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "fuel_dispatch_tests.rs"]
mod dispatch_tests;
