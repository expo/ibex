//! `Vm` JS/native call dispatch and closure frame entry (`call_value`, `construct_closure`, `enter_closure_inner`).

use super::*;

#[cfg(all(feature = "jit", unix, target_arch = "x86_64"))]
const FIRST_OSR_SLICE: u32 = 1024;

enum Invocation {
    Call,
    Apply,
    Construct,
}

impl Vm {
    /// Expose a global property on `globalThis` (used by host/tests to inject a `HostCap` or API).
    pub fn set_global(&mut self, name: &str, val: Value) -> Result<(), VmError> {
        let atom = self.roots.atoms.intern(name);
        let g = self.roots.intrinsics.global_obj;
        object::put_own_prop_unchecked(self, g, atom, val).map_err(|_| VmError::OutOfMemory)
    }

    pub fn get_global(&mut self, name: &str) -> Value {
        let Some(atom) = self.lookup_global_atom_for_read(name) else {
            return Value::UNDEFINED;
        };
        let g = self.roots.intrinsics.global_obj;
        object::get_prop_by_atom(self, Value::from_object(g), atom)
    }

    /// Invoke any callable JS `Value` via `[[Call]]` (rejecting class constructors).
    #[inline]
    pub fn call_value(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, Value> {
        self.call_value_inner(callee, this_val, args, Invocation::Call)
    }

    /// @ref LLP 0001#8 — materializing the list has charged fuel and may
    /// have invoked getters. A native target must not replay that work.
    pub(crate) fn call_with_list(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, Value> {
        self.call_value_inner(callee, this_val, args, Invocation::Apply)
    }
    /// Invoke a constructor (`new` / `super()`) preserving `this_val` and allowing class constructors.
    #[inline]
    pub fn construct_closure(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, Value> {
        self.call_value_inner(callee, this_val, args, Invocation::Construct)
    }
    fn call_value_inner(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        invocation: Invocation,
    ) -> Result<Value, Value> {
        let allow_class_ctor = matches!(invocation, Invocation::Construct);
        if !callee.is_object() {
            return Err(self.make_type_error("value is not a function"));
        }
        if !allow_class_ctor
            && let Some(res) = self.try_call_value_fast(callee, this_val, args)
        {
            return res;
        }
        let saved = self.push_root(callee);
        self.push_root(this_val);
        let arg_base = self.roots.handles.len();
        for &a in args {
            self.push_root(a);
        }
        let ptr = self.root_at(saved).as_ptr().unwrap();
        let hdr = unsafe { *(self.heap.ptr_to_raw(ptr) as *const CellHeader) };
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
                self.state.status = DISPATCH_OOM;
                return Err(self.make_range_error("Out of memory"));
            };
            for i in 0..n {
                let v = self.root_at(arg_base + i);
                if sc.try_push(&mut self.heap, v).is_err() {
                    sc.release(&mut self.heap);
                    self.heap.latch_oom();
                    self.pop_roots(saved);
                    self.state.status = DISPATCH_OOM;
                    return Err(self.make_range_error("Out of memory"));
                }
            }
            heap_args = Some(sc);
            heap_args.as_ref().unwrap().as_slice()
        };
        let res = match hdr.kind() {
            Some(CellKind::Closure) => {
                let (fn_id, mod_id) = unsafe {
                    let cl = &*(self.heap.ptr_to_raw(ptr) as *const ClosureCell);
                    (cl.header.extra, cl.module_id)
                };
                let fn_flags = self
                    .modules
                    .get(mod_id as usize)
                    .and_then(|m| m.function_flags(fn_id as usize))
                    .unwrap_or(0);
                if !allow_class_ctor && (fn_flags & ibex_bc::FUNC_FLAG_CLASS_CTOR) != 0 {
                    if let Some(sc) = heap_args {
                        sc.release(&mut self.heap);
                    }
                    self.pop_roots(saved);
                    return Err(self.make_type_error("Class constructor cannot be invoked without 'new'"));
                }
                let code_ptr = match self.ensure_verified_in(mod_id, fn_id) {
                    Ok(p) => p,
                    Err(e) => {
                        if let Some(sc) = heap_args {
                            sc.release(&mut self.heap);
                        }
                        self.pop_roots(saved);
                        return Err(self.make_type_error(&e.to_string()));
                    }
                };
                let live_callee = self.root_at(saved);
                let live_this = self.root_at(saved + 1);
                match self.enter_closure_in(mod_id, fn_id, code_ptr, live_callee, live_this, live_args) {
                    Ok(v) if allow_class_ctor && (fn_flags & ibex_bc::FUNC_FLAG_DERIVED_CTOR) != 0 => {
                        crate::es2024_ops::check_derived_ctor_return(self, v)
                    }
                    Ok(v) => Ok(v),
                    Err(VmError::Thrown(_)) => Err(self.roots.pending_exception),
                    Err(VmError::BudgetExceeded) => {
                        self.state.status = DISPATCH_BUDGET;
                        Err(Value::UNDEFINED)
                    }
                    Err(VmError::OutOfMemory) => {
                        self.state.status = DISPATCH_OOM;
                        Err(Value::UNDEFINED)
                    }
                    Err(e) => Err(self.make_type_error(&e.to_string())),
                }
            }
            Some(CellKind::NativeFn) => {
                let (extra, aux, bound_cap, name_str) = unsafe {
                    let nf = &*(self.heap.ptr_to_raw(ptr) as *const ibex_heap::NativeFnCell);
                    (nf.header.extra, nf.header.aux(), nf.bound_cap, nf.name_str)
                };
                let bid = BuiltinId::from_u32(extra);
                if allow_class_ctor {
                    let live_this = self.root_at(saved + 1);
                    crate::object_es2024::construct_native_builtin(
                        self, bid, aux, name_str, live_this, live_args, bound_cap,
                    )
                } else if bid.requires_new_for(bound_cap) {
                    Err(self.make_type_error("Class constructor cannot be invoked without 'new'"))
                } else {
                    let live_this = self.root_at(saved + 1);
                    // @ref LLP 0031.017#execution-mode — a traversal cannot restart to
                    // retry one of its calls, such as a matcher under a short grant.
                    if self.runtime_charge == crate::fuel::RuntimeCharge::Traversal
                        || matches!(invocation, Invocation::Apply)
                        || matches!(bid, BuiltinId::FunctionApply | BuiltinId::ReflectApply)
                    {
                        self.continue_after_effects(|vm| {
                            vm.dispatch_native(bid, aux, name_str, live_this, live_args, bound_cap)
                        })
                    } else {
                        self.dispatch_native(bid, aux, name_str, live_this, live_args, bound_cap)
                    }
                }
            }
            Some(CellKind::Proxy) => {
                let live_this = self.root_at(saved + 1);
                crate::collections::proxy_apply(self, ptr, live_this, live_args)
            }
            Some(CellKind::Object) if !allow_class_ctor && ptr == self.roots.intrinsics.function_proto => Ok(Value::UNDEFINED),
            _ => Err(self.make_type_error("value is not a function")),
        };
        if let Some(sc) = heap_args {
            sc.release(&mut self.heap);
        }
        self.pop_roots(saved);
        res
    }

    /// Fast path for top-level verified JS closures, `Date.prototype.getTime()`, and
    /// `Date.parse(asciiInlineStr)` called from `Vm::call_value`. Kept `#[inline(never)]` so its
    /// stack temporaries are popped before the slow path runs in nested host calls, avoiding
    /// debug recursion stack bloat under GC stress.
    #[inline(never)]
    fn try_call_value_fast(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Option<Result<Value, Value>> {
        #[cfg(feature = "pgo-calls")]
        let has_observer = self.call_observer.is_some();
        #[cfg(not(feature = "pgo-calls"))]
        let has_observer = false;
        if self.profiler.is_some() || has_observer {
            return None;
        }
        let ptr = callee.as_ptr()?;
        let hdr = unsafe { *(self.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if hdr.kind() == Some(CellKind::Closure) && self.roots.active_frames > 0 {
            return self.try_reenter_closure(ptr, callee, this_val, args);
        }
        if hdr.kind() == Some(CellKind::Closure)
            && self.roots.active_frames == 0
            && self.nested_rust_depth == 0
            && !self.heap.gc_stress
            && !self.heap.remembered_overflow
            && !self.memory_exhausted()
            && self.state.fuel_remaining_u64 == u64::MAX
            && self.deadline.is_none()
            && self.preempt_check.is_none()
            && !self.interrupt_requested()
            && !self.timed_out
            && !self.overdraw_exceeded
            && self.state.nursery_ptr == self.heap.nursery_ptr
            && self.state.proto_epoch == self.shapes.proto_epoch
            && self.tables_published()
        {
            let prev_status = self.state.status;
            if self.sync_atom_aux_bytes().is_ok()
                && self.state.nursery_end.saturating_sub(self.state.nursery_ptr) as usize
                    <= self.heap.max_heap_bytes.saturating_sub(self.heap.charged_bytes())
            {
                return self.try_call_verified_closure_fast(ptr, callee, this_val, args);
            }
            self.state.status = prev_status;
            return None;
        }
        if hdr.kind() == Some(CellKind::NativeFn)
            && let Some(ms) = crate::date::try_fast_date_call(self, hdr.extra, this_val, args)
        {
            return Some(Ok(ms));
        }
        None
    }

    /// Fast top-level entry for an already-verified JS closure with unlimited fuel and no active
    /// hooks. Writes `callee`, `this_val`, and `args` directly into the GC-rooted `CallFrame` and
    /// `reg_stack`, skipping `push_root`, `stack_args`, `ensure_verified_in`, and full `VmState`
    /// resynchronization when tables are already published.
    #[inline]
    fn try_call_verified_closure_fast(
        &mut self,
        ptr: HeapPtr32,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Option<Result<Value, Value>> {
        let (fn_id, mod_id) = unsafe {
            let cl = &*(self.state.cage_base.add(ptr.raw() as usize) as *const ClosureCell);
            (cl.header.extra, cl.module_id)
        };
        let (code_ptr, num_regs, ics_ptr, flags) = {
            let m = self.modules.get(mod_id as usize)?;
            let fm = m.funcs.get(fn_id as usize)?;
            if fm.code.is_null() || fm.aot_fn.is_some() {
                return None;
            }
            if (fm.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR) != 0 {
                return None;
            }
            #[cfg(feature = "jit")]
            if self.jit_compile_hook.is_some()
                || self.jit_lifecycle_hook.is_some()
                || m.jit_fns.get(fn_id as usize).copied().flatten().is_some()
            {
                return None;
            }
            (fm.code, fm.num_regs as usize, fm.ics, fm.flags)
        };
        if (flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR)) == 0
            && unsafe { *code_ptr } == ibex_bc::Opcode::RetUndef as u8
        {
            #[cfg(test)]
            fast_path_tests::record_fast_call_value_hit();
            self.state.status = DISPATCH_OK;
            return Some(Ok(Value::UNDEFINED));
        }
        let frame_regs = num_regs.max(args.len());
        if frame_regs > u16::MAX as usize
            || frame_regs > self.roots.reg_stack.len()
            || self.roots.frames.len() <= 1
        {
            return None;
        }
        let root_depth_before = self.roots.handles.len();
        let prev_mod = self.active_module;
        self.roots.reg_stack[..args.len()].copy_from_slice(args);
        for r in &mut self.roots.reg_stack[args.len()..frame_regs] {
            *r = Value::UNDEFINED;
        }
        let regs_ptr = self.roots.reg_stack.as_mut_ptr() as *mut u64;
        let frame_ptr = self.roots.frames.as_mut_ptr();
        unsafe {
            *frame_ptr = CallFrame {
                saved_ip: core::ptr::null(),
                saved_regs: core::ptr::null_mut(),
                saved_ics: core::ptr::null_mut(),
                regs: regs_ptr,
                closure: callee,
                this_val,
                fn_id,
                num_regs: frame_regs as u16,
                dst_reg: 0,
                call_len: 0,
                argc: args.len() as u32,
                mod_id,
            };
        }
        self.watch_native_stack();
        self.roots.active_frames = 1;
        self.state.fp = frame_ptr;
        self.state.entry_fp = frame_ptr;
        self.state.cur_ip = code_ptr;
        self.state.status = DISPATCH_OK;
        if self.active_module != mod_id || self.state.funcs.is_null() {
            self.activate_module(mod_id);
        }
        #[cfg(debug_assertions)]
        self.assert_state_synced();
        #[cfg(test)]
        fast_path_tests::record_fast_call_value_hit();
        self.allow_pause_active = false;
        self.state.fuel_slice_granted = DEFAULT_FUEL_SLICE;
        self.state.fuel_budget_left = DEFAULT_FUEL_SLICE;
        let cage_ptr = self.state.cage_base;
        let status = unsafe {
            self.enter_c_dispatch(code_ptr, regs_ptr, cage_ptr, ics_ptr, DEFAULT_FUEL_SLICE)
        };
        if status == DISPATCH_OK && self.profiler.is_none() {
            if self.state.fuel_remaining_u64 == u64::MAX && !self.overdraw_slice_active {
                let left = self
                    .state
                    .fuel_budget_left
                    .min(self.state.fuel_slice_granted);
                self.state.fuel_spent = self
                    .state
                    .fuel_spent
                    .saturating_add((self.state.fuel_slice_granted - left) as u64);
                self.state.fuel_slice_granted = 0;
                self.state.fuel_budget_left = 0;
            } else {
                self.settle_fuel_slice();
            }
            if self.state.str_append_ext_id != u32::MAX {
                crate::pic_cache::flush_str_append_tip(self);
            }
            self.heap.nursery_ptr = self.state.nursery_ptr;
            self.roots.active_frames = 0;
            self.state.entry_fp = core::ptr::null_mut();
            self.state.fp = core::ptr::null_mut();
            self.state.cur_ip = core::ptr::null();
            if self.active_module != prev_mod {
                self.activate_module(prev_mod);
            }
            #[cfg(debug_assertions)]
            if !self.memory_exhausted() {
                assert_eq!(
                    self.roots.handles.len(),
                    root_depth_before,
                    "try_call_verified_closure_fast leaked GC roots"
                );
            }
            return Some(Ok(self.state.return_val));
        }
        let outcome = self.finish_entry(
            status,
            false,
            false,
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null(),
            prev_mod,
            root_depth_before,
        );
        Some(self.entry_value(outcome))
    }

    fn enter_closure_in(
        &mut self,
        mod_id: u32,
        fn_id: u32,
        code_ptr: *const u8,
        closure_val: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, VmError> {
        match self.enter_closure_inner(
            mod_id,
            fn_id,
            code_ptr,
            closure_val,
            this_val,
            args,
            false,
        )? {
            RunOutcome::Completed(v) => Ok(v),
            RunOutcome::OutOfFuel => Err(VmError::BudgetExceeded),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_closure_inner(
        &mut self,
        mod_id: u32,
        fn_id: u32,
        code_ptr: *const u8,
        closure_val: Value,
        this_val: Value,
        args: &[Value],
        allow_pause: bool,
    ) -> Result<RunOutcome, VmError> {
        if self.memory_exhausted() {
            return Err(VmError::OutOfMemory);
        }
        let root_depth_before = self.roots.handles.len();
        let (num_regs, ics_ptr, aot_fn) = {
            let m = self
                .modules
                .get(mod_id as usize)
                .ok_or_else(|| VmError::Internal(format!("module #{mod_id} not loaded")))?;
            let fm = &m.funcs[fn_id as usize];
            (fm.num_regs as usize, fm.ics, fm.aot_fn)
        };
        #[cfg(feature = "jit")]
        let jit_fn = self
            .modules
            .get(mod_id as usize)
            .and_then(|m| m.jit_fns.get(fn_id as usize).copied().flatten());

        self.sync_heap_from_state();

        let prev_active = self.roots.active_frames;
        if prev_active == 0 {
            self.watch_native_stack();
        }
        let prev_entry_fp = self.state.entry_fp;
        let prev_fp = self.state.fp;
        let prev_cur_ip = self.state.cur_ip;
        let prev_mod = self.active_module;
        let reg_offset = if prev_active == 0 {
            0
        } else {
            let top = &self.roots.frames[prev_active - 1];
            let base_addr = self.roots.reg_stack.as_ptr() as usize;
            ((top.regs as usize - base_addr) / core::mem::size_of::<Value>())
                + (top.num_regs as usize)
        };
        let frame_regs = num_regs.max(args.len());
        if frame_regs > u16::MAX as usize
            || reg_offset + frame_regs > self.roots.reg_stack.len()
            || prev_active + 1 >= self.roots.frames.len()
            // Each host-to-JS entry consumes native stack, unlike JS frame pushes.
            || self.nested_rust_depth >= crate::vm::MAX_NATIVE_REENTRIES
            || self.native_stack_low()
        {
            let err = self.make_range_error("Maximum call stack size exceeded");
            self.roots.pending_exception = err;
            return Err(VmError::Thrown(
                "RangeError: Maximum call stack size exceeded".into(),
            ));
        }

        // Preserve all incoming arguments (including rest args beyond num_regs) and clear tail slots.
        self.roots.reg_stack[reg_offset..reg_offset + args.len()].copy_from_slice(args);
        for r in &mut self.roots.reg_stack[reg_offset + args.len()..reg_offset + frame_regs] {
            *r = Value::UNDEFINED;
        }

        let regs_ptr = unsafe { self.roots.reg_stack.as_mut_ptr().add(reg_offset) as *mut u64 };
        let frame_ptr = unsafe { self.roots.frames.as_mut_ptr().add(prev_active) };
        let saved_caller_ip = if prev_active > 0 && !prev_cur_ip.is_null() {
            unsafe { prev_cur_ip.add(1) }
        } else {
            core::ptr::null()
        };
        unsafe {
            *frame_ptr = CallFrame {
                saved_ip: saved_caller_ip,
                saved_regs: core::ptr::null_mut(),
                saved_ics: core::ptr::null_mut(),
                regs: regs_ptr,
                closure: closure_val,
                this_val,
                fn_id,
                num_regs: frame_regs as u16,
                dst_reg: 0,
                call_len: 0,
                argc: args.len() as u32,
                mod_id,
            };
        }
        if self.profiler.is_some() {
            let kind = if prev_active > 0 {
                crate::inspect_hooks::JsBoundaryKind::ReentrantEnter
            } else {
                crate::inspect_hooks::JsBoundaryKind::TopLevelEnter
            };
            self.notify_profiler_js_boundary(kind);
        }
        self.roots.active_frames = prev_active + 1;
        self.state.fp = frame_ptr;
        self.state.entry_fp = frame_ptr;
        self.state.cur_ip = code_ptr;
        self.state.status = DISPATCH_OK;
        if self.active_module != mod_id || self.state.funcs.is_null() {
            self.activate_module(mod_id);
        }
        self.sync_state_from_heap();

        // @ref LLP 0032.003#2.3 — a second Rust crossing can interrupt
        // the caller's short first OSR sample. Remember only its distance
        // to the poll. The consumed part is settled here as usual.
        #[cfg(all(feature = "jit", unix, target_arch = "x86_64"))]
        let previous_sample = if prev_active > 0
            && self.state.fuel_slice_granted <= FIRST_OSR_SLICE
            && self.state.fuel_remaining_u64 == u64::MAX
        {
            self.state.fuel_budget_left.min(self.state.fuel_slice_granted)
        } else {
            0
        };
        if prev_active > 0 {
            self.settle_fuel_slice();
            self.nested_rust_depth += 1;
        }
        let prev_allow_pause = self.allow_pause_active;
        self.allow_pause_active = allow_pause && prev_active == 0;
        let mut budget = self.take_fuel_slice();
        // @ref LLP 0032.003#2.3 — give a cold reentrant invocation one early
        // loop sample. Keep finite grants and all later refills unchanged.
        #[cfg(all(feature = "jit", unix, target_arch = "x86_64"))]
        if prev_active > 0
            && budget > FIRST_OSR_SLICE
            && self.state.fuel_remaining_u64 == u64::MAX
            && self.jit_osr_hook.is_some()
            && aot_fn.is_none()
            && jit_fn.is_none()
        {
            budget = FIRST_OSR_SLICE;
            self.state.fuel_slice_granted = budget;
            self.state.fuel_budget_left = budget;
        }
        if budget == 0 && self.nested_rust_depth > 0 {
            budget = self.take_overdraw_slice();
        }
        if budget == 0 {
            self.allow_pause_active = prev_allow_pause;
            if allow_pause
                && prev_active == 0
                && !self.overdraw_exceeded
                && !self.timed_out
                && !self.interrupted_abort
            {
                if self.last_pause_reason.is_none() {
                    self.last_pause_reason = Some(crate::interrupt::PauseReason::OutOfFuel);
                }
                self.state.cur_ip = code_ptr;
                self.state.paused_regs = regs_ptr;
                self.state.paused_ics = ics_ptr;
                return Ok(RunOutcome::OutOfFuel);
            }
            if self.last_stop_context.is_none() {
                let reason = self.classify_budget_stop_reason();
                self.record_stop_context(reason);
            }
            if prev_active > 0 {
                self.nested_rust_depth -= 1;
            }
            self.roots.active_frames = prev_active;
            self.state.entry_fp = prev_entry_fp;
            self.state.fp = prev_fp;
            self.state.cur_ip = prev_cur_ip;
            if self.active_module != prev_mod {
                self.activate_module(prev_mod);
            }
            if self.overdraw_exceeded {
                self.state.status = DISPATCH_BUDGET;
            } else if prev_active > 0 && self.take_fuel_slice() == 0 {
                if self.nested_rust_depth > 0 {
                    let _ = self.take_overdraw_slice();
                } else {
                    self.install_unwind_sentinel_slice();
                }
            }
            return Err(VmError::BudgetExceeded);
        }

        let cage_ptr = self.state.cage_base;
        #[cfg(feature = "jit")]
        let jit_entry = if aot_fn.is_none()
            && self.state.jit_depth < crate::abi::AOT_MAX_DEPTH
        {
            if jit_fn.is_some() {
                jit_fn
            } else if self.jit_compile_hook.is_some()
                && let Some(m) = self.modules.get_mut(mod_id as usize)
                && let Some(hc) = m.jit_hotness.get_mut(fn_id as usize)
                && *hc != u16::MAX
            {
                *hc = hc.saturating_sub(1);
                if *hc == 0 {
                    self.state.vm_ptr = (self as *mut Vm).cast();
                    unsafe { crate::jit_rt::ibex_slow_jit_compile(self.state.as_ptr(), fn_id) }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        #[cfg(not(feature = "jit"))]
        let jit_entry: Option<crate::abi::IbexAotFn> = None;
        let status = if let Some(aot) = aot_fn {
            // SAFETY: this verified entry owns the active, rooted frame.
            unsafe { self.run_aot_frame(aot, frame_ptr, mod_id, fn_id) }
        } else if let Some(jf) = jit_entry {
            #[cfg(feature = "jit")]
            {
                // SAFETY: this is the current verified function and its frame is active.
                unsafe { self.run_jit_frame(jf) }
            }
            #[cfg(not(feature = "jit"))]
            {
                let _ = jf;
                unreachable!()
            }
        } else {
            unsafe { self.enter_c_dispatch(code_ptr, regs_ptr, cage_ptr, ics_ptr, budget) }
        };
        let result = self.finish_entry(
            status,
            allow_pause,
            prev_allow_pause,
            prev_active,
            prev_entry_fp,
            prev_fp,
            prev_cur_ip,
            prev_mod,
            root_depth_before,
        )?;
        #[cfg(all(feature = "jit", unix, target_arch = "x86_64"))]
        if previous_sample > 0
            && self.state.fuel_remaining_u64 == u64::MAX
            && self.state.fuel_slice_granted == DEFAULT_FUEL_SLICE
            && self.jit_osr_hook.is_some()
            && matches!(result, RunOutcome::Completed(_))
        {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *ENABLED.get_or_init(|| std::env::var_os("IBEX_JIT_NO_RESUME_SAMPLE").is_none()) {
                self.state.fuel_slice_granted = previous_sample;
                self.state.fuel_budget_left = previous_sample;
            }
        }
        Ok(result)
    }

    /// @ref LLP 0037.000#4 — a queue handoff and a fresh entry must
    /// publish the same return, native depth and census events.
    ///
    /// # Safety
    /// The active frame must be rooted and match this live native entry.
    #[inline]
    pub(crate) unsafe fn run_aot_frame(
        &mut self,
        aot: crate::abi::IbexAotFn,
        frame_ptr: *mut crate::abi::CallFrame,
        mod_id: u32,
        fn_id: u32,
    ) -> i32 {
        #[cfg(not(feature = "aot-census"))]
        let _ = (mod_id, fn_id);
        if self.state.aot_depth >= crate::abi::AOT_MAX_DEPTH {
            let err = self.make_range_error("Maximum call stack size exceeded");
            self.state.exception = err;
            self.state.status = DISPATCH_THROW;
            DISPATCH_THROW
        } else {
            self.state.aot_depth += 1;
            let mut ret_raw = Value::UNDEFINED.raw();
            #[cfg(feature = "aot-census")]
            self.aot_census.enter(frame_ptr, mod_id, fn_id);
            let st = unsafe { self.enter_aot_fn(aot, frame_ptr, &mut ret_raw) };
            #[cfg(feature = "aot-census")]
            self.aot_census.leave(st);
            self.state.aot_depth -= 1;
            if st == DISPATCH_OK {
                self.state.return_val = Value(ret_raw);
            }
            st
        }
    }

    /// # Safety
    /// The active frame must belong to this live entry and have a fuel slice.
    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) unsafe fn run_jit_frame(&mut self, entry: crate::abi::IbexAotFn) -> i32 {
        self.state.jit_depth += 1;
        let mut ret = Value::UNDEFINED.raw();
        let status = unsafe { self.enter_aot_fn(entry, self.state.fp, &mut ret) };
        self.state.jit_depth -= 1;
        if status == DISPATCH_OK {
            self.state.return_val = Value(ret);
        }
        status
    }

    /// Describe the stop while the frames of the entry that caused it are still live.
    pub(crate) fn record_failed_entry(&mut self, status: i32) {
        if status == DISPATCH_THROW
            && (self.last_throw_frames.is_empty()
                || self.roots.last_throw_exc.raw() != self.state.exception.raw())
        {
            let exc = self.state.exception;
            self.capture_throw_frames(exc);
        } else if status == DISPATCH_BUDGET && self.last_stop_context.is_none() {
            let reason = self.classify_budget_stop_reason();
            self.record_stop_context(reason);
        } else if status == DISPATCH_OOM && self.last_stop_context.is_none() {
            let src = self.classify_oom_source();
            self.record_stop_context(crate::diagnostics::StopReason::Oom(src));
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_entry(
        &mut self,
        status: i32,
        allow_pause: bool,
        prev_allow_pause: bool,
        prev_active: usize,
        prev_entry_fp: *mut CallFrame,
        prev_fp: *mut CallFrame,
        prev_cur_ip: *const u8,
        prev_mod: u32,
        root_depth_before: usize,
    ) -> Result<RunOutcome, VmError> {
        self.allow_pause_active = prev_allow_pause;
        self.settle_fuel_slice();
        self.sync_heap_from_state();
        if self.profiler.is_some() {
            self.notify_profiler_js_boundary(crate::inspect_hooks::JsBoundaryKind::FrameExit);
        }
        if prev_active > 0 {
            self.nested_rust_depth -= 1;
        }

        if status == DISPATCH_BUDGET
            && allow_pause
            && prev_active == 0
            && !self.overdraw_exceeded
            && !self.timed_out
            && !self.interrupted_abort
        {
            if self.last_pause_reason.is_none() {
                self.last_pause_reason = Some(crate::interrupt::PauseReason::OutOfFuel);
            }
            self.pause_pending = false;
            if (cfg!(debug_assertions) || self.heap.gc_stress) && !self.memory_exhausted() {
                assert_eq!(
                    self.roots.handles.len(),
                    root_depth_before,
                    "enter_closure_inner(OutOfFuel) leaked GC roots"
                );
            }
            return Ok(RunOutcome::OutOfFuel);
        }

        if status != DISPATCH_OK {
            self.record_failed_entry(status);
        }

        self.roots.active_frames = prev_active;
        self.state.entry_fp = prev_entry_fp;
        self.state.fp = prev_fp;
        self.state.cur_ip = prev_cur_ip;
        #[cfg(feature = "jit")]
        if prev_active == 0 && self.state.jit_depth == 0
            && let Some(mut hook) = self.jit_lifecycle_hook.take()
        {
            hook(self, false);
            self.jit_lifecycle_hook = Some(hook);
        }
        if self.active_module != prev_mod {
            self.activate_module(prev_mod);
        }
        if prev_active > 0 {
            if status == DISPATCH_BUDGET || self.overdraw_exceeded {
                self.state.status = DISPATCH_BUDGET;
            } else if self.take_fuel_slice() == 0 {
                if self.nested_rust_depth > 0 {
                    let _ = self.take_overdraw_slice();
                } else {
                    self.install_unwind_sentinel_slice();
                }
            }
        }

        if (cfg!(debug_assertions) || self.heap.gc_stress)
            && !self.memory_exhausted()
            && status != DISPATCH_OOM
        {
            assert_eq!(
                self.roots.handles.len(),
                root_depth_before,
                "enter_closure_inner(status={status}) leaked GC roots"
            );
        }

        match status {
            DISPATCH_OK => Ok(RunOutcome::Completed(self.state.return_val)),
            DISPATCH_THROW => {
                let exc = self.state.exception;
                self.roots.pending_exception = exc;
                // Callers that catch it run no guest `toString`; reporters call `report_thrown`.
                Err(VmError::Thrown(String::new()))
            }
            DISPATCH_OOM => Err(VmError::OutOfMemory),
            DISPATCH_BUDGET => {
                if prev_active == 0 {
                    self.overdraw_exceeded = false;
                    self.pause_pending = false;
                }
                Err(VmError::BudgetExceeded)
            }
            DISPATCH_VERIFY_ERR => Err(VmError::Verify("bytecode verification failed".into())),
            other => Err(VmError::Internal(format!(
                "unexpected dispatch status {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod fast_path_tests {
    use super::*;
    use crate::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink};
    use ibex_compile::{CompileOptions, compile_source};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    struct CountingBoundaryProfiler {
        enters: Rc<RefCell<usize>>,
        exits: Rc<RefCell<usize>>,
    }

    impl ProfilerSink for CountingBoundaryProfiler {
        fn on_js_boundary(
            &mut self,
            _vm: &Vm,
            kind: JsBoundaryKind,
            _now: Instant,
            _total_fuel: u64,
        ) {
            match kind {
                JsBoundaryKind::TopLevelEnter | JsBoundaryKind::ReentrantEnter => {
                    *self.enters.borrow_mut() += 1;
                }
                JsBoundaryKind::FrameExit => {
                    *self.exits.borrow_mut() += 1;
                }
                _ => {}
            }
        }
        fn on_native_enter(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
        fn on_native_exit(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
        fn as_any(&self) -> &dyn core::any::Any { self }
        fn into_any(self: Box<Self>) -> Box<dyn core::any::Any> { self }
    }

    std::thread_local! {
        static FAST_CALL_VALUE_HITS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
        static FAST_CALL_VALUE_ENTERED: RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
            const { RefCell::new(None) };
    }

    pub(super) fn record_fast_call_value_hit() {
        FAST_CALL_VALUE_HITS.with(|c| c.set(c.get() + 1));
        FAST_CALL_VALUE_ENTERED.with(|slot| {
            if let Some(flag) = slot.borrow().as_ref() {
                flag.store(true, std::sync::atomic::Ordering::Release);
            }
        });
    }

    fn fast_call_value_hits() -> usize {
        FAST_CALL_VALUE_HITS.with(|c| c.get())
    }

    #[test]
    fn verified_closure_fast_call_ret_undef_multi_module_throw_and_guards() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            // Module 0 defines add, empty (RetUndef), boom, and a class constructor.
            let m0 = compile_source(
                r#"
                globalThis.add = function(a, b) { return a + b; };
                globalThis.noop = function() {};
                globalThis.boom = function() { throw new TypeError("fast_throw"); };
                globalThis.Cls = class {};
                globalThis.spin = function(forever) { let i = 0; while (forever) i++; return i; };
                add(1, 2);
                noop();
                spin(false);
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            vm.run_module(m0).unwrap();

            // Module 1 becomes active_module after running, so calling Module 0 closures tests
            // cross-module activation and prev_mod restoration on the fast return path.
            let m1 = compile_source("globalThis.m1Tag = 99;", &CompileOptions::default()).unwrap();
            vm.run_module(m1).unwrap();
            let active_before = vm.active_module;

            let f_add = vm.get_global("add");
            let f_noop = vm.get_global("noop");
            let f_boom = vm.get_global("boom");
            let f_cls = vm.get_global("Cls");
            let f_spin = vm.get_global("spin");
            let r_base = vm.push_root(f_add);
            let r_noop = vm.push_root(f_noop);
            let r_boom = vm.push_root(f_boom);
            let r_cls = vm.push_root(f_cls);
            let r_spin = vm.push_root(f_spin);

            // 1. Verified closure fast path + prev_mod restoration, even when prior module execution
            // left pending shape/atom aux bytes that must be charged on entry.
            if !gc_stress {
                assert!(
                    vm.shapes.pending_bytes() > 0 || vm.roots.atoms.pending_bytes() > 0,
                    "expected pending aux bytes after module setup"
                );
            }
            let hits_before = fast_call_value_hits();
            let sum = vm
                .call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(19.0), Value::from_f64(23.0)],
                )
                .unwrap();
            assert_eq!(sum.as_f64(), Some(42.0));
            assert_eq!(vm.active_module, active_before);
            if !gc_stress {
                assert_eq!(fast_call_value_hits() - hits_before, 1, "expected fast closure entry");
                assert_eq!(vm.shapes.pending_bytes(), 0);
                assert_eq!(vm.roots.atoms.pending_bytes(), 0);
            }

            // 2. 1-opcode RetUndef fast path returns undefined without changing fuel_spent.
            let hits_before = fast_call_value_hits();
            let fuel_before = vm.state.fuel_spent;
            let undef = vm
                .call_value(vm.root_at(r_noop), Value::UNDEFINED, &[])
                .unwrap();
            assert!(undef.is_undefined());
            assert_eq!(vm.state.fuel_spent, fuel_before);
            if !gc_stress {
                assert_eq!(fast_call_value_hits() - hits_before, 1, "expected RetUndef fast hit");
            }

            // 3. Thrown exception routes through finish_entry and returns the thrown Error object;
            // a subsequent call after a stale DISPATCH_THROW state still passes assert_state_synced().
            let exc = vm
                .call_value(vm.root_at(r_boom), Value::UNDEFINED, &[])
                .unwrap_err();
            assert!(vm.format_value(exc).contains("fast_throw"));
            assert_eq!(vm.active_module, active_before);
            let hits_before = fast_call_value_hits();
            vm.state.status = crate::abi::DISPATCH_THROW;
            vm.state.exception = Value::UNDEFINED;
            let after_throw = vm
                .call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(4.0), Value::from_f64(6.0)],
                )
                .unwrap();
            assert_eq!(after_throw.as_f64(), Some(10.0));
            if !gc_stress {
                assert_eq!(fast_call_value_hits() - hits_before, 1);
            }

            // 4. Class constructor still rejects [[Call]] with TypeError.
            let cls_err = vm
                .call_value(vm.root_at(r_cls), Value::UNDEFINED, &[])
                .unwrap_err();
            assert!(vm.format_value(cls_err).contains("Class constructor"));

            // 5. Profiler guard routes through normal entry/exit boundary notifications.
            let enters = Rc::new(RefCell::new(0usize));
            let exits = Rc::new(RefCell::new(0usize));
            vm.set_profiler(Some(Box::new(CountingBoundaryProfiler {
                enters: enters.clone(),
                exits: exits.clone(),
            })));
            let hits_before = fast_call_value_hits();
            let p_sum = vm
                .call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(3.0), Value::from_f64(4.0)],
                )
                .unwrap();
            assert_eq!(p_sum.as_f64(), Some(7.0));
            assert_eq!(*enters.borrow(), 1);
            assert_eq!(*exits.borrow(), 1);
            assert_eq!(fast_call_value_hits(), hits_before, "profiler must bypass fast path");
            let _ = vm.take_profiler();

            // 6. Finite fuel and expired deadline fall back cleanly.
            let hits_before = fast_call_value_hits();
            vm.set_fuel_budget(10_000);
            let f_sum = vm
                .call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(10.0), Value::from_f64(5.0)],
                )
                .unwrap();
            assert_eq!(f_sum.as_f64(), Some(15.0));
            assert_eq!(fast_call_value_hits(), hits_before, "finite fuel must bypass fast path");
            vm.set_fuel_budget(u64::MAX);

            // 6b. Host aux charges between calls tighten remaining heap headroom and must force
            // the slow path to recompute nursery_end instead of letting C allocate past max_heap_bytes.
            if !gc_stress {
                let headroom = vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes());
                let charge = headroom.saturating_sub(64 * 1024);
                if charge > 0 {
                    vm.heap.charge_aux(charge).unwrap();
                    let cur_avail = vm.state.nursery_end.saturating_sub(vm.state.nursery_ptr) as usize;
                    assert!(cur_avail > vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes()));
                    let hits_before = fast_call_value_hits();
                    let res = vm
                        .call_value(
                            vm.root_at(r_base),
                            Value::UNDEFINED,
                            &[Value::from_f64(2.0), Value::from_f64(3.0)],
                        )
                        .unwrap();
                    assert_eq!(res.as_f64(), Some(5.0));
                    assert_eq!(fast_call_value_hits(), hits_before, "tight headroom must bypass fast path");
                    let post_avail = vm.state.nursery_end.saturating_sub(vm.state.nursery_ptr) as usize;
                    assert!(
                        post_avail <= vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes()),
                        "call_value must clamp nursery_end after host aux charge"
                    );
                    vm.heap.release_aux(charge);
                    vm.sync_state_from_heap();
                }
            }

            vm.set_deadline(Some(Instant::now() - Duration::from_secs(1)));
            assert!(
                vm.call_value(vm.root_at(r_base), Value::UNDEFINED, &[Value::from_f64(1.0)])
                    .is_err()
            );
            assert!(vm.budget_exhausted());
            vm.set_deadline(None);
            vm.timed_out = false;

            // 7. InterruptHandle: idle handle stays on the fast path, pre-requested abort
            // bypasses it with interrupted_abort(), and a cross-thread abort stops a loop
            // started on the fast path.
            let interrupt = crate::InterruptHandle::new();
            vm.set_interrupt_handle(Some(interrupt.clone()));

            let hits_before = fast_call_value_hits();
            let idle_sum = vm
                .call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(8.0), Value::from_f64(9.0)],
                )
                .unwrap();
            assert_eq!(idle_sum.as_f64(), Some(17.0));
            if !gc_stress {
                assert_eq!(
                    fast_call_value_hits() - hits_before,
                    1,
                    "idle InterruptHandle must stay on fast path"
                );
            }

            interrupt.request_abort();
            let hits_before = fast_call_value_hits();
            assert!(
                vm.call_value(
                    vm.root_at(r_base),
                    Value::UNDEFINED,
                    &[Value::from_f64(1.0), Value::from_f64(2.0)],
                )
                .is_err()
            );
            assert_eq!(
                fast_call_value_hits(),
                hits_before,
                "requested abort must bypass fast path"
            );
            assert!(vm.interrupted_abort());
            interrupt.clear();
            vm.interrupted_abort = false;

            let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            if !gc_stress {
                FAST_CALL_VALUE_ENTERED.with(|slot| *slot.borrow_mut() = Some(entered.clone()));
            }
            let hits_before = fast_call_value_hits();
            let abort_handle = interrupt.clone();
            let wait_fast = !gc_stress;
            let aborter = std::thread::spawn(move || {
                if wait_fast {
                    let start = Instant::now();
                    while !entered.load(std::sync::atomic::Ordering::Acquire)
                        && start.elapsed() < Duration::from_secs(10)
                    {
                        std::thread::yield_now();
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
                abort_handle.request_abort();
            });
            let spin_res = vm.call_value(
                vm.root_at(r_spin),
                Value::UNDEFINED,
                &[Value::from_bool(true)],
            );
            aborter.join().unwrap();
            FAST_CALL_VALUE_ENTERED.with(|slot| *slot.borrow_mut() = None);
            assert!(spin_res.is_err());
            assert!(vm.interrupted_abort());
            if !gc_stress {
                assert_eq!(
                    fast_call_value_hits() - hits_before,
                    1,
                    "loop should enter on fast path before cross-thread abort"
                );
            }
            interrupt.clear();
            vm.set_interrupt_handle(None);
            vm.pop_roots(r_base);
        }
    }

    #[test]
    fn inline_date_parse_and_get_time_fast_paths() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            let ibc = compile_source(
                r#"
                globalThis.dateParse = Date.parse;
                globalThis.dateGetTime = Date.prototype.getTime;
                globalThis.d = new Date("2020-01-01T00:00:00.000Z");
                const iso = Date.parse("2020-01-01T00:00:00.000Z");
                const coerced = Date.parse({ toString() { return "2020-01-01T00:00:00.000Z"; } });
                const utf16 = Date.parse("2020-01-01T00:00:00.000Z\u2603");
                const invalid = Date.parse("not-a-date");
                [iso, coerced, Number.isNaN(utf16), Number.isNaN(invalid)].join("|");
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            let out = vm.run_module(ibc).unwrap();
            assert_eq!(vm.format_value(out), "1577836800000|1577836800000|true|true");

            // Direct Vm::call_value hits try_fast_date_call for both Date.parse and Date.prototype.getTime.
            let parse_fn = vm.get_global("dateParse");
            let get_time_fn = vm.get_global("dateGetTime");
            let d_obj = vm.get_global("d");
            let r_p = vm.push_root(parse_fn);
            let r_g = vm.push_root(get_time_fn);
            let r_d = vm.push_root(d_obj);
            let s_iso = vm.alloc_str("2020-01-01T00:00:00.000Z").unwrap();
            let r_s = vm.push_root(Value::from_string(s_iso));

            let ms1 = vm
                .call_value(vm.root_at(r_p), Value::UNDEFINED, &[vm.root_at(r_s)])
                .unwrap();
            let ms2 = vm
                .call_value(vm.root_at(r_g), vm.root_at(r_d), &[])
                .unwrap();
            assert_eq!(ms1.as_f64(), Some(1_577_836_800_000.0));
            assert_eq!(ms2.as_f64(), Some(1_577_836_800_000.0));
            vm.pop_roots(r_p);
        }
    }

    #[test]
    fn map_append_pairs_nursery_old_space_tombstones_and_gc_stress() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            // Build a Map with strings, boxed doubles, objects, and deleted tombstones.
            let ibc = compile_source(
                r#"
                const m = new Map();
                for (let i = 0; i < 40; i++) {
                    m.set("k" + i, i % 4 === 1 ? (i + 0.5) : { v: i + 0.5 });
                }
                for (let i = 0; i < 40; i += 2) {
                    m.delete("k" + i);
                }
                const fromEntries = Array.from(m);
                const spreadEntries = [...m];
                const nonCtorFrom = Array.from.call(null, m);
                const nonCtorDoubles = Array.from.call(undefined, [1.5, 2.5, 3.5]);
                globalThis.__m = m;
                [
                    fromEntries.length,
                    spreadEntries.length,
                    nonCtorFrom.length,
                    nonCtorFrom instanceof Array,
                    fromEntries[0][0],
                    fromEntries[0][1],
                    fromEntries[1][0],
                    fromEntries[1][1].v,
                    spreadEntries[19][0],
                    spreadEntries[19][1].v,
                    nonCtorDoubles.join(","),
                ].join("|");
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            let out = vm.run_module(ibc).unwrap();
            assert_eq!(
                vm.format_value(out),
                "20|20|20|true|k1|1.5|k3|3.5|k39|39.5|1.5,2.5,3.5",
                "gc_stress={gc_stress}"
            );

            // Allocate an array with spare storage capacity (64 slots), promote it to old space,
            // and invoke crate::direct_iter::append directly so reserve() keeps the storage in old
            // space and exercises the `!vm.heap.is_nursery(outer_st)` write-barrier branch.
            let m_atom = vm.roots.atoms.intern("__m");
            let g_obj = Value::from_object(vm.roots.intrinsics.global_obj);
            let m_val = crate::object::get_prop_by_atom(&mut vm, g_obj, m_atom);
            let r_map = vm.push_root(m_val);
            let dst_arr =
                crate::array::alloc_array(&mut vm, 64, ibex_heap::ElementsKind::PackedValues)
                    .unwrap();
            let r_dst = vm.push_root(Value::from_object(dst_arr));
            let head_str = vm.alloc_str("head").unwrap();
            let dst_p = vm.root_at(r_dst).as_ptr().unwrap();
            crate::array::array_push(&mut vm, dst_p, Value::from_string(head_str)).unwrap();

            vm.sync_heap_from_state();
            vm.heap.collect_minor(&mut vm.roots).unwrap();
            vm.sync_state_from_heap();

            let dst_ptr = vm.root_at(r_dst).as_ptr().unwrap();
            let outer_st_before = unsafe {
                (*(vm.heap.ptr_to_raw(dst_ptr) as *const ibex_heap::ArrayCell)).storage
            };
            assert!(!vm.heap.is_nursery(outer_st_before), "outer storage must be in old space");

            crate::direct_iter::append(&mut vm, r_dst, r_map)
                .expect("Map must use direct_iter::append")
                .unwrap();

            let dst_ptr_after = vm.root_at(r_dst).as_ptr().unwrap();
            let outer_st_after = unsafe {
                (*(vm.heap.ptr_to_raw(dst_ptr_after) as *const ibex_heap::ArrayCell)).storage
            };
            assert_eq!(
                outer_st_after, outer_st_before,
                "spare capacity must keep outer storage in old space across append_pairs"
            );
            assert!(!vm.heap.is_nursery(outer_st_after));
            assert_eq!(crate::array::array_len(&vm, dst_ptr_after), 21);

            // Verify bumped pairs carry the canonical root_shape_id() before GC.
            let first_pair = crate::array::array_get(&vm, dst_ptr_after, 1).as_ptr().unwrap();
            let first_shape = unsafe {
                (*(vm.heap.ptr_to_raw(first_pair) as *const ibex_heap::ArrayCell)).shape_id
            };
            assert_eq!(first_shape, vm.shapes.root_shape_id());

            // Force minor + major GC after old-space pair insertion so remembered nursery pairs
            // and shared boxed doubles must survive intact.
            vm.sync_heap_from_state();
            vm.heap.collect_minor(&mut vm.roots).unwrap();
            vm.heap.collect_major(&mut vm.roots).unwrap();
            vm.sync_state_from_heap();

            let dst_live = vm.root_at(r_dst).as_ptr().unwrap();
            assert_eq!(crate::array::array_len(&vm, dst_live), 21);
            assert_eq!(vm.format_value(crate::array::array_get(&vm, dst_live, 0)), "head");
            let p0 = crate::array::array_get(&vm, dst_live, 1).as_ptr().unwrap();
            assert_eq!(vm.format_value(crate::array::array_get(&vm, p0, 0)), "k1");
            assert_eq!(crate::array::array_get(&vm, p0, 1).as_f64(), Some(1.5));
            let p1 = crate::array::array_get(&vm, dst_live, 2).as_ptr().unwrap();
            assert_eq!(vm.format_value(crate::array::array_get(&vm, p1, 0)), "k3");
            let v_atom = vm.roots.atoms.intern("v");
            let p1_obj = crate::array::array_get(&vm, p1, 1);
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, p1_obj, v_atom).as_f64(), Some(3.5));
            let p19 = crate::array::array_get(&vm, dst_live, 20).as_ptr().unwrap();
            assert_eq!(vm.format_value(crate::array::array_get(&vm, p19, 0)), "k39");
            let p19_obj = crate::array::array_get(&vm, p19, 1);
            assert_eq!(
                crate::object::get_prop_by_atom(&mut vm, p19_obj, v_atom).as_f64(),
                Some(39.5)
            );
            vm.pop_roots(r_map);
        }
    }

    #[test]
    fn reflect_define_property_single_parse_and_closure_prototype_attrs() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            let ibc = compile_source(
                r#"
                let descReads = 0;
                let keyToStrings = 0;
                const target = {};
                const keyObj = { toString() { keyToStrings++; return "propA"; } };
                const desc = {
                    get value() { descReads++; return 123; },
                    writable: true,
                    enumerable: true,
                    configurable: true,
                };
                const ok1 = Reflect.defineProperty(target, keyObj, desc);

                let taDescReads = 0;
                const ta = new Uint8Array(4);
                const taDesc = {
                    get value() { taDescReads++; return 42; },
                    writable: true,
                    enumerable: true,
                    configurable: true,
                };
                const okTa = Reflect.defineProperty(ta, "0", taDesc);

                let pNoTrapReads = 0;
                const pNoTrap = new Proxy({}, {});
                const okNoTrap = Reflect.defineProperty(pNoTrap, "a", {
                    get value() { pNoTrapReads++; return 9; },
                    writable: true,
                    enumerable: true,
                    configurable: true,
                });

                const frozen = Object.freeze({ x: 1 });
                const ok2 = Reflect.defineProperty(frozen, "y", { value: 2 });

                let trapKey = null;
                let trapCalls = 0;
                let pTrapReads = 0;
                const p = new Proxy({}, {
                    defineProperty(t, k, d) {
                        trapCalls++;
                        trapKey = k;
                        return Reflect.defineProperty(t, k, d);
                    }
                });
                const ok3 = Reflect.defineProperty(p, "px", {
                    get value() { pTrapReads++; return 7; },
                    configurable: true,
                });

                function RegularFn() {}
                const cd = Object.getOwnPropertyDescriptor(RegularFn.prototype, "constructor");
                function* GenFn() {}
                const genHasCtor = Object.prototype.hasOwnProperty.call(GenFn.prototype, "constructor");

                [
                    ok1, target.propA, descReads, keyToStrings,
                    okTa, ta[0], taDescReads,
                    okNoTrap, pNoTrap.a, pNoTrapReads,
                    ok2,
                    ok3, trapCalls, trapKey, p.px, pTrapReads,
                    cd.value === RegularFn, cd.writable, cd.enumerable, cd.configurable,
                    genHasCtor,
                ].join("|");
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            let out = vm.run_module(ibc).unwrap();
            assert_eq!(
                vm.format_value(out),
                "true|123|1|1|true|42|1|true|9|1|false|true|1|px|7|1|true|true|false|true|false",
                "gc_stress={gc_stress}"
            );
        }
    }

    #[cfg(feature = "jit")]
    #[test]
    fn jit_threshold_one_first_run_sets_vm_ptr_before_compile() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        assert!(vm.state.vm_ptr.is_null());
        let seen = Rc::new(RefCell::new(0usize));
        let seen_c = seen.clone();
        vm.jit_compile_hook = Some(Box::new(move |_vm, _mod_id, _fn_id| {
            *seen_c.borrow_mut() += 1;
            None
        }));
        vm.jit_hotness_threshold = 1;
        let ibc = compile_source("40 + 2;", &CompileOptions::default()).unwrap();
        let out = vm.run_module(ibc).unwrap();
        assert_eq!(out.as_f64(), Some(42.0));
        assert_eq!(*seen.borrow(), 1);
    }
}
