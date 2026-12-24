//! Complete `T2` kernel-side vector accounting (`Heap::charge_aux`) for `ibex-vm`.
//!
//! Ensures every guest-growable Rust vector outside the GC cage (`VmRoots::handles`,
//! `VmRoots::microtasks`, `VmRoots::bound_callbacks`, `VmRoots::promise_settled`,
//! `VmRoots::combinator_remaining`, `RegExpCache`, and `ExternalPointerTable`) is bounded
//! by `Heap::max_heap_bytes` via `Heap::charge_aux` rather than allowing unbounded host RAM
//! growth under tight `max_heap_bytes`.
//!
//! @ref LLP 0015#6-phased-execution-plan — complete T2 kernel vector accounting

use crate::abi::DISPATCH_OOM;
use crate::callbacks::BoundCallback;
use crate::regexp::RegExpCache;
use crate::vm::{MicrotaskJob, Vm};
use ibex_heap::OutOfMemory;
use ibex_value::Value;

/// Compute total host-heap `preset_args` byte footprint across a slice of `BoundCallback`s
/// (invoked only on major-GC compaction / snapshot restore, keeping hot-path accounting O(1)).
pub(crate) fn bound_callbacks_preset_bytes(callbacks: &[BoundCallback]) -> usize {
    let mut total = 0usize;
    for cb in callbacks {
        if let BoundCallback::BoundFn { preset_args, .. } = cb {
            total = total
                .saturating_add(preset_args.capacity().saturating_mul(core::mem::size_of::<Value>()));
        }
    }
    total
}

impl RegExpCache {
    /// O(1) host-heap footprint of compiled RegExp programs and lookup maps.
    #[inline]
    pub fn approx_bytes(&self) -> usize {
        self.programs
            .capacity()
            .saturating_mul(core::mem::size_of::<usize>() * 2)
            .saturating_add(
                self.fast_table
                    .capacity()
                    .saturating_mul(core::mem::size_of::<crate::abi::RegExpFastEntry>()),
            )
            .saturating_add(self.by_key.capacity().saturating_mul(48))
            .saturating_add(self.by_hash.capacity().saturating_mul(32))
            .saturating_add(self.tracked_bytes)
    }
}

impl Vm {
    #[inline]
    pub(crate) fn clamp_nursery_to_heap_limit(&mut self) {
        let rem = self
            .heap
            .max_heap_bytes
            .saturating_sub(self.heap.charged_bytes());
        let cap_end = self
            .state
            .nursery_ptr
            .saturating_add(rem.min(u32::MAX as usize) as u32);
        if cap_end < self.state.nursery_end {
            self.state.nursery_end = cap_end;
        }
    }

    /// O(1) host-heap byte footprint of all guest-growable kernel vectors outside the GC cage.
    #[inline]
    pub fn kernel_aux_bytes_estimate(&self) -> usize {
        let mut total = self
            .roots
            .handles
            .capacity()
            .saturating_mul(core::mem::size_of::<Value>());
        total = total.saturating_add(
            self.roots
                .microtasks
                .capacity()
                .saturating_mul(core::mem::size_of::<MicrotaskJob>()),
        );
        total = total.saturating_add(
            self.roots
                .bound_callbacks
                .capacity()
                .saturating_mul(core::mem::size_of::<BoundCallback>()),
        );
        #[cfg(feature = "host-async-context")]
        if let Some(events) = &self.roots.rejection_events {
            total = total.saturating_add(events.bytes());
        }
        #[cfg(feature = "host-source-text")]
        if let Some(gc) = &self.roots.explicit_gc {
            total = total.saturating_add(gc.kept.capacity().saturating_mul(size_of::<Value>()));
        }
        total = total.saturating_add(self.roots.bound_preset_bytes);
        total = total.saturating_add(self.roots.promise_settled.capacity());
        total = total.saturating_add(self.roots.combinator_remaining.capacity().saturating_mul(4));
        total = total.saturating_add(self.regexps.approx_bytes());
        #[cfg(ibex_direct_dispatch)]
        {
            total = total.saturating_add(self.dispatch_map_bytes);
        }
        total = total.saturating_add(self.heap.ept.capacity_bytes());
        total = total.saturating_add(
            self.roots
                .template_cache
                .capacity()
                .saturating_mul(core::mem::size_of::<((u32, String), Value)>())
                .saturating_add(self.roots.template_cache_bytes),
        );
        total
    }

    /// Reconcile `self.kernel_aux_charged_bytes` against `Heap::charge_aux` / `release_aux`.
    /// On OOM, latches `oom_latched` and `DISPATCH_OOM` so execution fails closed while remaining
    /// in-place recoverable across `RealmTemplate` resets (`LLP 0014.001`).
    pub fn sync_kernel_aux_bytes(&mut self) -> Result<(), OutOfMemory> {
        self.try_sync_kernel_aux_bytes().inspect_err(|_| {
            self.heap.latch_oom();
            self.state.status = DISPATCH_OOM;
        })
    }

    fn try_sync_kernel_aux_bytes(&mut self) -> Result<(), OutOfMemory> {
        let current = self.kernel_aux_bytes_estimate();
        if current > self.kernel_aux_charged_bytes {
            let delta = current - self.kernel_aux_charged_bytes;
            self.heap.charge_aux(delta)?;
            self.kernel_aux_charged_bytes = current;
        } else if current < self.kernel_aux_charged_bytes {
            let diff = self.kernel_aux_charged_bytes - current;
            self.heap.release_aux(diff);
            self.kernel_aux_charged_bytes = current;
        }
        Ok(())
    }

    /// @ref LLP 0003#2 — only RegExp compilation has supplied all live arguments here.
    pub(crate) fn sync_regexp_aux_bytes(&mut self, live: Option<&mut [Value]>) -> Result<(), OutOfMemory> {
        let previous = self.kernel_aux_charged_bytes;
        if self.try_sync_kernel_aux_bytes().is_ok() {
            // A literal test can return to inline allocation without allocating a cell.
            if self.kernel_aux_charged_bytes > previous {
                self.clamp_nursery_to_heap_limit();
            }
            return Ok(());
        }
        match live {
            Some(args) => self.collect_for_regexp_cache(args),
            None => self.sync_kernel_aux_bytes(),
        }
    }

    #[cold]
    fn collect_for_regexp_cache(&mut self, live: &mut [Value]) -> Result<(), OutOfMemory> {
        // Growing the handle vector would itself need to charge the pending cache.
        let handles = &self.roots.handles;
        if self.memory_exhausted() || handles.capacity() - handles.len() < live.len() {
            return self.sync_kernel_aux_bytes();
        }
        let mut scope = self.root_scope();
        let args = scope.root_slice(live);
        let vm = scope.vm();
        vm.sync_heap_from_state();
        let (minor, major) = (vm.heap.minor_gcs, vm.heap.major_gcs);
        if vm.heap.collect_major(&mut vm.roots).is_err() {
            vm.state.nursery_ptr = vm.heap.nursery_ptr;
            vm.state.nursery_end = vm.heap.nursery_ptr;
            vm.state.status = DISPATCH_OOM;
            return Err(OutOfMemory);
        }
        // Major collection reconciles the complete auxiliary charge, including
        // callback compaction. A second failure is terminal.
        vm.after_gc_caches(minor, major);
        vm.sync_state_from_heap();
        if vm.memory_exhausted() {
            return Err(OutOfMemory);
        }
        for (i, slot) in live.iter_mut().enumerate() {
            *slot = scope.slice_get(args, i);
        }
        Ok(())
    }

    /// Returns `true` if either the Rust microtask queue or C staging buffer has pending jobs.
    #[inline(always)]
    pub fn has_pending_microtasks(&self) -> bool {
        !self.roots.microtasks.is_empty() || self.state.c_microtasks_len != 0
    }

    /// Purge all pending microtasks across both the Rust queue and C staging buffer.
    #[inline]
    pub(crate) fn clear_all_microtasks(&mut self) {
        self.roots.microtasks.clear();
        self.roots.rust_microtasks_len = 0;
        let len = (self.state.c_microtasks_len as usize).min(self.roots.c_microtasks.len());
        for job in &mut self.roots.c_microtasks[..len] {
            *job = crate::abi::CMicrotaskJob::default();
        }
        self.state.c_microtasks_len = 0;
    }

    /// Flush all C-staged `AwaitPromiseThen(572)` microtasks into `roots.microtasks` in strict FIFO order.
    ///
    /// @ref LLP 0007.021#25-pure-c-microtask-staging-queue-for-fulfilled-awaitpromisethen572-abirs-dispatch_abih-vmrs-promisers-dispatch_fast_w18c-dispatch_callincc — FIFO flush of C microtask staging queue
    pub(crate) fn flush_c_microtasks(&mut self) -> Result<(), OutOfMemory> {
        let len = (self.state.c_microtasks_len as usize).min(self.roots.c_microtasks.len());
        if len == 0 {
            return Ok(());
        }
        self.state.c_microtasks_len = 0;
        // Raw enqueue only grows the Rust deque and charges the heap. It
        // cannot enter JS, collect or append to the staging buffer.
        for i in 0..len {
            let job = core::mem::take(&mut self.roots.c_microtasks[i]);
            if let Err(e) = self.enqueue_microtask_raw(MicrotaskJob {
                callback: job.callback,
                arg: job.arg,
                child: job.child,
                is_reject: false,
                host: job.pad != 0,
            }) {
                self.roots.c_microtasks[i + 1..len].fill(crate::abi::CMicrotaskJob::default());
                return Err(e);
            }
        }
        Ok(())
    }

    /// Cap-checked microtask enqueue charging `VmRoots::microtasks` capacity growth to `Heap::charge_aux`.
    pub fn enqueue_microtask(&mut self, job: MicrotaskJob) -> Result<(), OutOfMemory> {
        if self.state.c_microtasks_len != 0 {
            self.flush_c_microtasks()?;
        }
        self.enqueue_microtask_raw(job)
    }

    fn enqueue_microtask_raw(&mut self, job: MicrotaskJob) -> Result<(), OutOfMemory> {
        if self.heap.is_poisoned() {
            self.state.status = DISPATCH_OOM;
            return Err(OutOfMemory);
        }
        if self.roots.microtasks.len() == self.roots.microtasks.capacity() {
            let grow_elems = self.roots.microtasks.capacity().max(16);
            let grow_bytes = grow_elems.saturating_mul(core::mem::size_of::<MicrotaskJob>());
            if self.heap.charged_bytes().saturating_add(grow_bytes) > self.heap.max_heap_bytes {
                self.heap.latch_oom();
                self.state.status = DISPATCH_OOM;
                return Err(OutOfMemory);
            }
        }
        let prev_cap = self.roots.microtasks.capacity();
        self.roots.microtasks.push_back(job);
        self.roots.rust_microtasks_len = self.roots.microtasks.len() as u32;
        // @ref LLP 0007.010#3-fast-promiseresolve-promiseall-and-o1-enqueue_microtask-aux_budgetrs-shapers-object_fastrs-promise_es2024rs — skip aux sync when capacity unchanged
        if self.roots.microtasks.capacity() != prev_cap {
            self.sync_kernel_aux_bytes()?;
        }
        Ok(())
    }

    /// Executable C↔Rust heap well-formedness assertion invoked on every C→Rust slow-path
    /// transition under `IBEX_GC_STRESS=1` (`LLP 0015` §4.4).
    ///
    /// @ref LLP 0015#44-offline-reproducible-toolchain-phase-0-verus-spike--honest-tcbmd — executable heap-WF assertion
    pub fn assert_heap_wf(&self) {
        assert!(
            (self.heap.nursery_ptr & 7) == 0
                && self.heap.nursery_ptr >= self.heap.nursery_start
                && self.heap.nursery_ptr <= self.heap.nursery_end,
            "C/Rust nursery_ptr out of bounds or unaligned: ptr={} range=[{}, {}]",
            self.heap.nursery_ptr,
            self.heap.nursery_start,
            self.heap.nursery_end
        );
        assert_eq!(
            self.state.cage_base,
            self.heap.cage_base(),
            "C/Rust cage_base desync"
        );
        assert_eq!(
            self.state.nursery_start, self.heap.nursery_start,
            "C/Rust nursery_start desync"
        );
        assert!(
            self.state.nursery_end >= self.heap.nursery_start
                && self.state.nursery_end <= self.heap.nursery_end,
            "C/Rust nursery_end out of bounds: state={} heap=[{}, {}]",
            self.state.nursery_end,
            self.heap.nursery_start,
            self.heap.nursery_end
        );
        let (gc_ptr, gc_len) = self.heap.ept.gc_raw_parts();
        let (ar_ptr, ar_len) = self.heap.ept.arena_raw_parts();
        assert_eq!(
            self.state.ept_entries, gc_ptr,
            "C/Rust EPT gc_entries pointer desync"
        );
        assert_eq!(self.state.ept_len, gc_len, "C/Rust EPT gc_len desync");
        assert_eq!(
            self.state.arena_ept_entries, ar_ptr,
            "C/Rust EPT arena_entries pointer desync"
        );
        assert_eq!(
            self.state.arena_ept_len, ar_len,
            "C/Rust EPT arena_len desync"
        );
        let (cf_ptr, cf_len) = self.roots.cap_table.fast_raw_parts();
        assert_eq!(
            self.state.cap_fast_entries, cf_ptr,
            "C/Rust cap_fast_entries pointer desync"
        );
        assert_eq!(self.state.num_cap_fast, cf_len, "C/Rust num_cap_fast desync");
    }

    /// Install or clear an optional direct C-ABI external-native fast call hook.
    ///
    /// When installed and `fast_ext_guards == 0`, C dispatch invokes `func` directly for
    /// `BuiltinId::InvokeExternalNative` instead of crossing Rust `ibex_slow_call_external_native`.
    ///
    /// # Contract
    /// - `this_raw` and `args[0..argc]` are unrooted raw NaN-boxed `Value` bits; any hook that
    ///   allocates on the GC heap or re-enters JS must root them first.
    /// - `state.nursery_ptr` holds the live nursery cursor on entry (`vm.heap.nursery_ptr` may lag
    ///   until synced).
    /// - On handled return (`*out_status == 0`), the hook must propagate throws via
    ///   [`Self::record_throw`] and check OOM/budget exhaustion via [`Self::end_turn_if_spent`] if
    ///   it allocated or interned atoms.
    /// - On bailout (`*out_status != 0`), C dispatch falls through to
    ///   `ibex_slow_call_external_native` with the original unrooted C arguments, so the hook must
    ///   not have triggered GC, mutated JS/VM state, or modified `VmState::status`.
    /// - In-place `Vm::reset_from_template` preserves `fast_ext_fn` and `fast_ext_ctx` (refreshing
    ///   guards), while `Vm::from_template` starts with `None`.
    pub fn set_fast_ext_call(
        &mut self,
        func: Option<crate::abi::IbexFastExtFn>,
        ctx: *mut core::ffi::c_void,
    ) {
        self.state.fast_ext_fn = func;
        self.state.fast_ext_ctx = ctx;
        self.refresh_fast_ext_guards();
    }

    /// Recompute `VmState::fast_ext_guards`: non-zero forces the full Rust external-native path
    /// whenever profiling, preemption, interrupts, GC stress, OOM, finite fuel, stats detail, or
    /// active construct targets are present.
    #[inline(always)]
    pub(crate) fn refresh_fast_ext_guards(&mut self) {
        if self.state.fast_ext_fn.is_none() {
            self.state.fast_ext_guards = 0;
            return;
        }
        #[cfg(feature = "pgo-calls")]
        let has_observer = self.call_observer.is_some();
        #[cfg(not(feature = "pgo-calls"))]
        let has_observer = false;
        let blocked = self.profiler.is_some()
            || has_observer
            || self.deadline.is_some()
            || self.preempt_check.is_some()
            || self.interrupt_handle.is_some()
            || self.slow_stats.detail
            || self.heap.gc_stress
            || self.heap.is_poisoned()
            || self.heap.remembered_overflow
            || self.roots.atoms.is_oom()
            || self.state.fuel_remaining_u64 != u64::MAX
            || !self.construct_targets.is_empty();
        self.state.fast_ext_guards = u32::from(blocked);
    }

    /// Single-active-context C dispatch entry (`LLP 0015` §4.2): derives `NonNull<Vm>` and
    /// `state_ptr` cleanly from `StateBox` immediately before crossing into C with no
    /// intervening `&mut self` re-borrows (used by `enter_closure_in`, `resume_with_fuel`,
    /// and `ibex_aot_dispatch_interpreted`).
    ///
    /// # Safety
    /// Caller must ensure `ip`, `regs`, `cage`, and `ics` are valid active VM pointers.
    #[inline]
    pub(crate) unsafe fn enter_c_dispatch(
        &mut self,
        ip: *const u8,
        regs: *mut u64,
        cage: *mut u8,
        ics: *mut crate::abi::Pic4,
        budget: u32,
    ) -> i32 {
        self.refresh_fast_ext_guards();
        let vm_nn = core::ptr::NonNull::from(&mut *self);
        unsafe {
            let state_ptr = (*vm_nn.as_ptr()).state.as_ptr();
            // @ref LLP 0031.020#revised-ownership-boundary — host entry and reentry
            (*state_ptr).record_box_floor = 0;
            (*state_ptr).vm_ptr = vm_nn.as_ptr().cast();
            crate::vm::ibex_dispatch_enter(state_ptr, ip, regs, cage, ics, budget)
        }
    }

    /// Single-active-context AOT function entry (`LLP 0015` §4.2).
    ///
    /// # Safety
    /// Caller must ensure `frame_ptr` and `out_ret` are valid pointers.
    #[inline]
    pub(crate) unsafe fn enter_aot_fn(
        &mut self,
        aot: crate::abi::IbexAotFn,
        frame_ptr: *mut crate::abi::CallFrame,
        out_ret: *mut u64,
    ) -> i32 {
        self.refresh_fast_ext_guards();
        let vm_nn = core::ptr::NonNull::from(&mut *self);
        unsafe {
            let state_ptr = (*vm_nn.as_ptr()).state.as_ptr();
            // @ref LLP 0031.020#revised-ownership-boundary — host entry and reentry
            (*state_ptr).record_box_floor = 0;
            (*state_ptr).vm_ptr = vm_nn.as_ptr().cast();
            aot(state_ptr, frame_ptr, out_ret)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_jobs_preserve_order_and_release_slots_even_on_oom() {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        vm.enqueue_microtask(MicrotaskJob {
            callback: Value::UNDEFINED,
            arg: Value::from_f64(0.0),
            child: ibex_value::HeapPtr32::NULL,
            is_reject: false,
            host: false,
        })
        .unwrap();
        for (i, slot) in vm.roots.c_microtasks.iter_mut().enumerate() {
            slot.arg = Value::from_f64((i + 1) as f64);
        }
        let count = vm.roots.c_microtasks.len();
        vm.state.c_microtasks_len = count as u32;
        vm.flush_c_microtasks().unwrap();
        assert_eq!(vm.state.c_microtasks_len, 0);
        assert_eq!(vm.roots.microtasks.len(), count + 1);
        for (i, job) in vm.roots.microtasks.iter().enumerate() {
            assert_eq!(job.arg, Value::from_f64(i as f64));
        }
        for slot in &mut vm.roots.c_microtasks[..3] {
            slot.callback = Value::TRUE;
            slot.arg = Value::FALSE;
        }
        vm.state.c_microtasks_len = 3;
        vm.heap.latch_oom();
        assert!(vm.flush_c_microtasks().is_err());
        assert_eq!(vm.state.c_microtasks_len, 0);
        assert_eq!(vm.roots.microtasks.len(), count + 1);
        assert!(vm.roots.c_microtasks.iter().all(|slot| {
            slot.callback == Value::UNDEFINED
                && slot.arg == Value::UNDEFINED
                && slot.child.is_null()
        }));
    }

    #[test]
    fn fast_ext_call_hook_dispatch_bailout_throw_oom_and_guards() {
        use crate::host::{
            alloc_external_native_fn_with_length, register_external_native,
        };
        use crate::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink};
        use crate::{InterruptHandle, VmConfig, VmError};
        use ibex_compile::{CompileOptions, compile_source};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        static SLOW_CALLS: AtomicUsize = AtomicUsize::new(0);

        struct HookCounters {
            fast_calls: usize,
        }

        struct DummyProfiler;
        impl ProfilerSink for DummyProfiler {
            fn on_js_boundary(&mut self, _vm: &Vm, _kind: JsBoundaryKind, _now: Instant, _f: u64) {}
            fn on_native_enter(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
            fn on_native_exit(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
            fn as_any(&self) -> &dyn core::any::Any { self }
            fn into_any(self: Box<Self>) -> Box<dyn core::any::Any> { self }
        }

        fn slow_ext(
            vm: &mut Vm,
            _this: Value,
            args: &[Value],
            op_id: u16,
        ) -> Result<Value, Value> {
            SLOW_CALLS.fetch_add(1, Ordering::Relaxed);
            match op_id {
                1 | 2 => {
                    let x = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
                    Ok(Value::from_f64(x + 10.0))
                }
                3 => Err(vm.make_type_error("slow_boom")),
                4 => {
                    vm.heap.latch_oom();
                    let _ = vm.end_turn_if_spent();
                    Ok(Value::UNDEFINED)
                }
                _ => Ok(Value::UNDEFINED),
            }
        }

        unsafe extern "C" fn fast_ext(
            ctx: *mut core::ffi::c_void,
            state: *mut crate::abi::VmState,
            bound_cap: u32,
            _this_raw: u64,
            args_ptr: *const u64,
            argc: u32,
            out_status: *mut i32,
        ) -> u64 {
            let op_id = (bound_cap & 0x7FFF) as u16;
            if op_id == 2 {
                unsafe { *out_status = 1; }
                return Value::UNDEFINED.raw();
            }
            let counters = unsafe { &mut *(ctx as *mut HookCounters) };
            counters.fast_calls += 1;
            let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
            match op_id {
                1 => {
                    let x = if argc > 0 && !args_ptr.is_null() {
                        Value(unsafe { *args_ptr }).as_f64().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    // Allocate via Vm to verify nursery_ptr sync on entry.
                    let _ = vm.alloc_ascii_fast(b"fast_alloc");
                    Value::from_f64(x + 100.0).raw()
                }
                3 => {
                    let err = vm.make_type_error("fast_boom");
                    vm.record_throw(err);
                    Value::UNDEFINED.raw()
                }
                4 => {
                    vm.heap.latch_oom();
                    let _ = vm.end_turn_if_spent();
                    Value::UNDEFINED.raw()
                }
                _ => Value::UNDEFINED.raw(),
            }
        }

        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;
        let mod_id = register_external_native(&mut vm, slow_ext);
        for (name, op, len) in [
            ("extFast", 1u16, 1u16),
            ("extBail", 2u16, 2u16),
            ("extThrow", 3u16, 0u16),
            ("extOom", 4u16, 0u16),
        ] {
            let fn_ptr = alloc_external_native_fn_with_length(&mut vm, name, mod_id, op, len).unwrap();
            let r = vm.push_root(Value::from_object(fn_ptr));
            let atom = vm.roots.atoms.intern(name);
            let global = vm.roots.intrinsics.global_obj;
            let v = vm.root_at(r);
            crate::object::put_own_prop_unchecked(&mut vm, global, atom, v).unwrap();
            vm.pop_roots(r);
        }
        let tmpl = vm.capture_realm_template().unwrap();

        let mut counters = Box::new(HookCounters { fast_calls: 0 });
        vm.set_fast_ext_call(Some(fast_ext), (&raw mut *counters).cast());
        SLOW_CALLS.store(0, Ordering::Relaxed);

        // 1. Direct fast hit + bailout + caught throw + implicit .length.
        let ibc = compile_source(
            "let caught = '';
             try { extThrow(); } catch (e) { caught = e.message; }
             [extFast(5), extBail(5), caught, extFast.length, extBail.length, extThrow.length].join('|');",
            &CompileOptions::default(),
        )
        .unwrap();
        let out = vm.run_module(ibc).unwrap();
        assert_eq!(vm.format_value(out), "105|15|fast_boom|1|2|0");
        assert_eq!(counters.fast_calls, 2); // extFast + extThrow
        assert_eq!(SLOW_CALLS.load(Ordering::Relaxed), 1); // extBail

        // 2. Uncaught throw from fast hook surfaces as VmError::Thrown.
        let ibc_throw = compile_source("extThrow();", &CompileOptions::default()).unwrap();
        let err = vm.run_module(ibc_throw).unwrap_err();
        assert!(matches!(err, VmError::Thrown(ref m) if m.contains("fast_boom")), "got {err:?}");

        // 3. Each guard forces fallback to slow path instead of fast hook.
        let run_once = |vm: &mut Vm, counters: &mut HookCounters| -> (String, usize, usize) {
            let before_f = counters.fast_calls;
            let before_s = SLOW_CALLS.load(Ordering::Relaxed);
            let ibc = compile_source("extFast(7);", &CompileOptions::default()).unwrap();
            let val = vm.run_module(ibc).unwrap();
            (
                vm.format_value(val),
                counters.fast_calls - before_f,
                SLOW_CALLS.load(Ordering::Relaxed) - before_s,
            )
        };

        vm.set_fuel_budget(100_000);
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        vm.set_fuel_budget(u64::MAX);
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        vm.set_deadline(Some(Instant::now() + Duration::from_secs(60)));
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        vm.set_deadline(None);
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        vm.set_preempt_check(Some(Box::new(|| false)));
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        vm.set_preempt_check(None);
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        vm.set_interrupt_handle(Some(InterruptHandle::new()));
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        vm.set_interrupt_handle(None);
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        vm.set_profiler(Some(Box::new(DummyProfiler)));
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        let _ = vm.take_profiler();
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        vm.heap.gc_stress = true;
        vm.state.gc_stress = 1;
        assert_eq!(run_once(&mut vm, &mut counters), ("17".into(), 0, 1));
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        // 4. OOM latched in fast hook cannot be caught by JS try/catch.
        let ibc_oom = compile_source(
            "try { extOom(); } catch (e) { 'caught'; }",
            &CompileOptions::default(),
        )
        .unwrap();
        let oom_err = vm.run_module(ibc_oom).unwrap_err();
        assert!(matches!(oom_err, VmError::OutOfMemory), "got {oom_err:?}");

        // 5. reset_from_template preserves fast_ext_fn and clears OOM/guards;
        //    Vm::from_template starts without fast_ext_fn.
        vm.reset_from_template(&tmpl).unwrap();
        assert_eq!(run_once(&mut vm, &mut counters), ("107".into(), 1, 0));

        let mut vm2 = Vm::from_template(&tmpl, VmConfig::default()).unwrap();
        vm2.heap.gc_stress = false;
        vm2.state.gc_stress = 0;
        assert!(vm2.state.fast_ext_fn.is_none());
        let ibc2 = compile_source("extFast(7);", &CompileOptions::default()).unwrap();
        let out2 = vm2.run_module(ibc2).unwrap();
        assert_eq!(vm2.format_value(out2), "17");
    }

    #[test]
    fn ext_root_slab_gc_relocation_and_capture_rejection() {
        #[repr(C)]
        struct SlabSlot {
            val: Value,
            tag: u64,
        }

        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let mut slab = Box::new([
            SlabSlot { val: Value::UNDEFINED, tag: 1 },
            SlabSlot { val: Value::from_f64(42.0), tag: 2 },
            SlabSlot { val: Value::UNDEFINED, tag: 3 },
        ]);

        let s_ptr = vm.alloc_str("slab_rooted_string").unwrap();
        let r_s = vm.push_root(Value::from_string(s_ptr));
        let obj_proto = vm.roots.intrinsics.object_proto;
        let o_ptr = crate::object::alloc_object_with_proto(&mut vm, obj_proto, 4).unwrap();
        let r_o = vm.push_root(Value::from_object(o_ptr));
        let k_atom = vm.roots.atoms.intern("k");
        let v_ptr = vm.alloc_str("hello_slab").unwrap();
        let o_live = vm.root_at(r_o).as_ptr().unwrap();
        crate::object::put_own_prop_unchecked(&mut vm, o_live, k_atom, Value::from_string(v_ptr))
            .unwrap();

        slab[0].val = vm.root_at(r_s);
        slab[2].val = vm.root_at(r_o);
        vm.pop_roots(r_s);

        let id = unsafe {
            vm.register_ext_root_slab(
                &raw mut slab[0].val,
                slab.len(),
                core::mem::size_of::<SlabSlot>(),
            )
        };
        assert_eq!(id, 0);

        // Template capture and snapshot save must refuse live external root slabs.
        assert!(vm.capture_realm_template().is_err());
        assert!(vm.save_snapshot().is_err());

        // Minor GC promotes young objects from nursery to old space and updates slab slots in place.
        let before_s = slab[0].val.as_ptr().unwrap();
        let before_o = slab[2].val.as_ptr().unwrap();
        let was_nursery_s = vm.heap.is_nursery(before_s);
        let was_nursery_o = vm.heap.is_nursery(before_o);
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        if was_nursery_s {
            assert_ne!(slab[0].val.as_ptr().unwrap(), before_s);
        }
        if was_nursery_o {
            assert_ne!(slab[2].val.as_ptr().unwrap(), before_o);
        }

        // Major GC compacts old space and updates slab slots again.
        vm.sync_heap_from_state();
        vm.heap.collect_major(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        assert_eq!(vm.format_value(slab[0].val), "slab_rooted_string");
        assert_eq!(slab[1].val, Value::from_f64(42.0));
        let got_k = crate::object::get_prop_by_atom(&mut vm, slab[2].val, k_atom);
        assert_eq!(vm.format_value(got_k), "hello_slab");

        // Unregistering allows template capture and snapshot save again; reset clears slabs.
        vm.clear_ext_root_slabs();
        let tmpl = vm.capture_realm_template().unwrap();
        assert!(vm.save_snapshot().is_ok());

        unsafe {
            vm.register_ext_root_slab(
                &raw mut slab[0].val,
                slab.len(),
                core::mem::size_of::<SlabSlot>(),
            );
        }
        assert_eq!(vm.roots.ext_root_slabs.len(), 1);
        vm.reset_from_template(&tmpl).unwrap();
        assert!(vm.roots.ext_root_slabs.is_empty());
    }

    #[test]
    fn rust_microtasks_len_and_oom_ptrs_stay_in_sync() {
        use ibex_compile::{CompileOptions, compile_source};

        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        assert_eq!(vm.roots.rust_microtasks_len, 0);

        // OOM pointers start false and reflect heap latch.
        let (heap_oom_p, heap_corrupt_p) = vm.heap.oom_ptrs();
        let atom_oom_p = vm.roots.atoms.oom_ptr();
        unsafe {
            assert!(!*heap_oom_p);
            assert!(!*heap_corrupt_p);
            assert!(!*atom_oom_p);
        }

        // Enqueue 3 jobs and verify mirror matches queue len.
        for i in 0..3 {
            vm.enqueue_microtask(MicrotaskJob {
                callback: Value::UNDEFINED,
                arg: Value::from_f64(i as f64),
                child: ibex_value::HeapPtr32::NULL,
                is_reject: false,
                host: false,
            })
            .unwrap();
            assert_eq!(vm.roots.rust_microtasks_len as usize, vm.roots.microtasks.len());
        }
        assert_eq!(vm.roots.rust_microtasks_len, 3);
        vm.clear_all_microtasks();
        assert_eq!(vm.roots.rust_microtasks_len, 0);
        assert!(vm.roots.microtasks.is_empty());

        // Drain via JS Promise microtask checkpoint.
        let ibc = compile_source(
            "let hits = 0; Promise.resolve(1).then(() => { hits++; }).then(() => { hits++; });",
            &CompileOptions::default(),
        )
        .unwrap();
        vm.run_module(ibc).unwrap();
        assert_eq!(vm.roots.rust_microtasks_len, 0);
        assert!(vm.roots.microtasks.is_empty());

        // Latching OOM flips the pointed-to flag in place.
        vm.heap.latch_oom();
        unsafe {
            assert!(*heap_oom_p);
            assert!(!*heap_corrupt_p);
        }
    }
}
