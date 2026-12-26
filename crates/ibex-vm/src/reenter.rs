//! Calls from a built-in back into JavaScript, such as the function given to `replace`.

use super::*;

impl Vm {
    /// Whether an entry or a return has only to renew an unlimited slice of fuel.
    #[inline(always)]
    fn undisturbed(&self) -> bool {
        self.state.fuel_remaining_u64 == u64::MAX
            && !(self.overdraw_slice_active || self.overdraw_exceeded || self.timed_out)
            && self.deadline.is_none()
            && self.preempt_check.is_none()
            && self.profiler.is_none()
            && !self.interrupt_requested()
    }

    /// Replace the current slice, as settling it and taking another would.
    #[inline(always)]
    fn next_unlimited_slice(&mut self) {
        let left = self.state.fuel_budget_left.min(self.state.fuel_slice_granted);
        let spent = u64::from(self.state.fuel_slice_granted - left);
        self.state.fuel_spent = self.state.fuel_spent.saturating_add(spent);
        self.state.fuel_slice_granted = DEFAULT_FUEL_SLICE;
        self.state.fuel_budget_left = DEFAULT_FUEL_SLICE;
    }

    /// Enter a verified function below a running frame, when C
    /// already knows the state of the heap. Otherwise change nothing and return `None`.
    ///
    /// Nothing here allocates before the frame roots the function and its arguments.
    ///
    /// @ref LLP 0005.001#entries-from-built-ins — the checks that allow it, and what it skips
    ///
    /// Kept out of line: a copy in every built-in that calls it adds about 70 KB and no speed.
    #[inline(never)]
    pub(crate) fn try_reenter(
        &mut self,
        mod_id: u32,
        fn_id: u32,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Option<Result<RunOutcome, VmError>> {
        let prev_fp = self.state.fp;
        if self.roots.active_frames == 0
            || prev_fp < self.state.frames_base
            || !self.undisturbed()
            || !self.can_nursery_bump()
            || self.state.nursery_ptr != self.heap.nursery_ptr
            || self.state.str_append_ext_id != u32::MAX
            || self.state.proto_epoch != self.shapes.proto_epoch
            || self.roots.atoms.pending_bytes() | self.shapes.pending_bytes() | self.symbols.pending_bytes() != 0
            || !self.tables_published()
            || self.nested_rust_depth >= crate::vm::MAX_NATIVE_REENTRIES
            || self.native_stack_low()
        {
            return None;
        }
        #[cfg(feature = "jit")]
        if self.jit_compile_hook.is_some() || self.jit_lifecycle_hook.is_some() || self.jit_osr_hook.is_some() {
            return None;
        }
        let room = self.heap.max_heap_bytes.saturating_sub(self.heap.charged_bytes());
        if self.state.nursery_end.saturating_sub(self.state.nursery_ptr) as usize > room {
            return None;
        }
        let module = self.modules.get(mod_id as usize)?;
        #[cfg(feature = "jit")]
        if module.jit_fns.get(fn_id as usize).copied().flatten().is_some() {
            return None;
        }
        let func = module.funcs.get(fn_id as usize)?;
        let (code, ics, aot) = (func.code, func.ics, func.aot_fn);
        if code.is_null() {
            return None;
        }
        let num_regs = (func.num_regs as usize).max(args.len());
        // SAFETY: `prev_fp` is the live top frame, within the frame stack.
        let (prev_active, first_reg) = unsafe {
            let top = &*prev_fp;
            (prev_fp.offset_from(self.state.frames_base) as usize + 1,
             top.regs.cast::<Value>().add(top.num_regs as usize))
        };
        let regs_end = self.roots.reg_stack.as_mut_ptr_range().end;
        if num_regs > u16::MAX as usize
            || (regs_end as usize).saturating_sub(first_reg as usize) / size_of::<Value>() < num_regs
            || prev_active + 1 >= self.roots.frames.len()
        {
            return None;
        }
        // This reads all of `VmState` twice, too slow for every entry of a program.
        #[cfg(debug_assertions)]
        {
            use std::sync::atomic::{AtomicU32, Ordering};
            static ENTRIES: AtomicU32 = AtomicU32::new(0);
            if cfg!(test) || ENTRIES.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
                self.assert_state_synced();
            }
        }
        #[cfg(test)]
        tests::record_entry();

        let root_depth_before = self.roots.handles.len();
        let (prev_entry_fp, prev_cur_ip) = (self.state.entry_fp, self.state.cur_ip);
        // SAFETY: the checks above left room for one frame and its registers.
        let frame = unsafe {
            core::ptr::copy_nonoverlapping(args.as_ptr(), first_reg, args.len());
            for i in args.len()..num_regs {
                first_reg.add(i).write(Value::UNDEFINED);
            }
            let frame = prev_fp.add(1);
            frame.write(CallFrame {
                saved_ip: if prev_cur_ip.is_null() { prev_cur_ip } else { prev_cur_ip.add(1) },
                saved_regs: core::ptr::null_mut(),
                saved_ics: core::ptr::null_mut(),
                regs: first_reg.cast(),
                closure: callee,
                this_val,
                fn_id,
                num_regs: num_regs as u16,
                dst_reg: 0,
                call_len: 0,
                argc: args.len() as u32,
                mod_id,
            });
            frame
        };
        self.roots.active_frames = prev_active + 1;
        let prev_mod = self.active_module;
        if prev_mod != mod_id {
            self.activate_module(mod_id);
        }
        self.state.fp = frame;
        self.state.entry_fp = frame;
        self.state.cur_ip = code;
        self.state.status = DISPATCH_OK;
        self.state.invalidate_weak_offsets();
        self.next_unlimited_slice();
        self.nested_rust_depth += 1;
        let prev_allow_pause = core::mem::replace(&mut self.allow_pause_active, false);
        let status = if let Some(aot) = aot {
            // SAFETY: this verified entry owns the active, rooted frame.
            unsafe { self.run_aot_frame(aot, frame, mod_id, fn_id) }
        } else {
            // SAFETY: the frame, its registers and the verified code are live.
            unsafe {
                self.enter_c_dispatch(code, first_reg.cast(), self.state.cage_base, ics, DEFAULT_FUEL_SLICE)
            }
        };
        if status != DISPATCH_OK
            || self.active_module != mod_id
            || !self.undisturbed()
        {
            return Some(self.finish_entry(
                status,
                false,
                prev_allow_pause,
                prev_active,
                prev_entry_fp,
                prev_fp,
                prev_cur_ip,
                prev_mod,
                root_depth_before,
            ));
        }
        self.allow_pause_active = prev_allow_pause;
        self.next_unlimited_slice();
        self.state.invalidate_weak_offsets();
        crate::pic_cache::flush_str_append_tip(self);
        self.heap.nursery_ptr = self.state.nursery_ptr;
        self.nested_rust_depth -= 1;
        self.roots.active_frames = prev_active;
        self.state.entry_fp = prev_entry_fp;
        self.state.fp = prev_fp;
        self.state.cur_ip = prev_cur_ip;
        if prev_mod != mod_id {
            self.activate_module(prev_mod);
        }
        debug_assert!(self.memory_exhausted() || self.roots.handles.len() == root_depth_before, "try_reenter leaked GC roots");
        Some(Ok(RunOutcome::Completed(self.state.return_val)))
    }

    /// The same for any closure, if it has run before and is no class constructor.
    pub(crate) fn try_reenter_closure(
        &mut self,
        ptr: HeapPtr32,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Option<Result<Value, Value>> {
        // SAFETY: the caller has checked that this live cell is a closure.
        let (fn_id, mod_id) = unsafe {
            let cell = &*(self.heap.ptr_to_raw(ptr) as *const ClosureCell);
            (cell.header.extra, cell.module_id)
        };
        let flags = self.modules.get(mod_id as usize)?.funcs.get(fn_id as usize)?.flags;
        if flags & ibex_bc::FUNC_FLAG_CLASS_CTOR != 0 {
            return None;
        }
        let outcome = self.try_reenter(mod_id, fn_id, callee, this_val, args)?;
        Some(self.entry_value(outcome))
    }

    /// The outcome of an entry that cannot pause, as built-ins report it.
    #[inline]
    pub(crate) fn entry_value(&mut self, outcome: Result<RunOutcome, VmError>) -> Result<Value, Value> {
        match outcome {
            Ok(RunOutcome::Completed(v)) => Ok(v),
            Err(VmError::Thrown(_)) => Err(self.roots.pending_exception),
            Ok(RunOutcome::OutOfFuel) | Err(VmError::BudgetExceeded) => {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_compile::{CompileOptions, compile_source};

    std::thread_local! {
        static ENTRIES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    pub(super) fn record_entry() {
        ENTRIES.with(|n| n.set(n.get() + 1));
    }

    /// Both ways into a function give the same results and spend the same fuel.
    #[test]
    fn short_and_general_entries_agree() {
        let library = "globalThis.join = (all, x, i) => all + ',' + x + i;";
        let program = r#"
            const log = [];
            const list = Array.from({ length: 300 }, (_, i) => ({ id: i, text: 'n' + i }));
            // Another module's function, missing and extra arguments, `this`.
            log.push(new Uint8Array([3, 1, 2]).reduce(join, 'start'));
            log.push('a-b'.replace(/[a-z]/g, (...all) => all.length));
            new Set([1, 2]).forEach(function (a, b, c, d) { log.push(this.t + a + d); }, { t: 't' });
            // A function that leaves early, by itself or through a nested one.
            for (const at of [0, 7]) {
                try {
                    Array.from([1, 2, 3], x => 'abc'.replace(/./g, c => {
                        if (at === 7 && x === 2) throw new Error('at ' + c);
                        return c + x;
                    }));
                    log.push('done');
                } catch (e) { log.push(e.message); }
            }
            // Enough garbage for several collections, and a call that adds shapes and atoms.
            const groups = Object.groupBy(list, x => 'g' + (x.id % 7) + JSON.stringify([x]).length);
            log.push(Object.keys(groups).length);
            let total = 0;
            for (let round = 0; round < 400; round++) {
                total += Array.from(list, x => ({ ...x, copy: x.text + round, a: [x.id] })).length;
            }
            log.push(total, JSON.stringify(list, (k, v) => k === 'text' ? undefined : v).length);
            globalThis.answer = log.join('|');
        "#;
        // Each level of the short entry needs less native stack, so it may go deeper.
        let recursion = r#"
            const down = () => 'x'.replace(/x/, down);
            try { down(); } catch (e) { globalThis.caught = e instanceof RangeError; }
            globalThis.after = 'x'.replace(/x/, () => 'fine');
        "#;
        let run = |general: bool| {
            let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
            if general {
                // A deadline needs the general entry, even one that never comes.
                vm.deadline = Some(std::time::Instant::now() + std::time::Duration::from_secs(3600));
            }
            let before = ENTRIES.with(|n| n.get());
            for source in [library, program] {
                let code = compile_source(source, &CompileOptions::default()).unwrap();
                vm.run_module(code).unwrap();
            }
            let entries = ENTRIES.with(|n| n.get()) - before;
            assert_eq!(entries > 10_000, !general, "{entries} short entries");
            assert!(general || vm.heap.minor_gcs > 0);
            let answer = vm.get_global("answer");
            let result = (vm.format_value(answer), vm.fuel_spent());
            vm.run_module(compile_source(recursion, &CompileOptions::default()).unwrap()).unwrap();
            assert_eq!(vm.get_global("caught"), Value::TRUE);
            let after = vm.get_global("after");
            assert_eq!(vm.format_value(after), "fine");
            result
        };
        let short = run(false);
        assert_eq!(short, run(true));
        assert!(short.0.starts_with("start,30,11,22|3-3|t1undefined|t2undefined|done|at a|"), "{}", short.0);
    }
}
