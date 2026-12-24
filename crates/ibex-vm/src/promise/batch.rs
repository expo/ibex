//! @ref LLP 0007.021#2.5 — verified promise callbacks sharing a top-level entry.
//! @ref LLP 0032.002#2.4 — preserve JIT entry and callback warmup across handoffs.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Options {
    handoff: bool,
    renew: bool,
    forward: bool,
    reuse: bool,
    warmup: bool,
}

#[cfg(not(feature = "jit"))]
pub(super) fn select(vm: &Vm, allow_pause: bool) -> Option<Options> {
    if !allow_pause
        || vm.state.fuel_remaining_u64 != u64::MAX
        || (vm.state.c_microtasks_len == 0 && vm.roots.microtasks.is_empty())
    {
        return None;
    }
    Some(Options {
        handoff: true,
        renew: true,
        forward: true,
        reuse: true,
        warmup: false,
    })
}

#[cfg(feature = "jit")]
pub(super) fn select(vm: &Vm, allow_pause: bool) -> Option<Options> {
    if !allow_pause
        || vm.jit_compile_hook.is_none()
        || vm.state.fuel_remaining_u64 != u64::MAX
        || std::env::var_os("IBEX_JIT_NO_STAGED").is_some()
    {
        return None;
    }
    let handoff = std::env::var_os("IBEX_JIT_NO_HANDOFF").is_none();
    let renew = handoff && std::env::var_os("IBEX_JIT_NO_JOB_SLICE").is_none();
    let forward = std::env::var_os("IBEX_JIT_NO_JOB_RESOLVE").is_none();
    let reuse = forward && handoff && std::env::var_os("IBEX_JIT_NO_JOB_REUSE").is_none();
    let warmup = std::env::var_os("IBEX_JIT_NO_JOB_WARMUP").is_none();
    Some(Options {
        handoff,
        renew,
        forward,
        reuse,
        warmup,
    })
}

// @ref LLP 0007.021#2.5 — batch verified continuations on the outer frame.
// @ref LLP 0032.002#2.4 — load each live JIT entry anew and preserve the ordinary exit.
struct VerifiedJob {
    fn_id: u32,
    mod_id: u32,
    code: *const u8,
    ics: *mut crate::abi::Pic4,
    nregs: u16,
    native: Option<crate::abi::IbexAotFn>,
    #[cfg(feature = "jit")]
    count_down: bool,
}

// Both callers pass a constant frame state. Inline the hot handoff so
// the validator can reuse its guards and return the frame fields in registers.
#[inline(always)]
fn next_verified_job(vm: &mut Vm, in_frame: bool, _warmup: bool) -> Option<VerifiedJob> {
    let job = vm.roots.microtasks.front()?;
    let settles_child = job.callback.is_undefined() && !job.child.is_null() && !job.is_reject;
    if (!settles_child && (!job.child.is_null() || !job.callback.is_object()))
        || vm.roots.active_frames != usize::from(in_frame)
        || vm.roots.frames.is_empty()
        || vm.profiler.is_some()
        || vm.deadline.is_some()
        || vm.interrupt_requested()
        || vm.timed_out
        || vm.interrupted_abort
        || vm.pause_pending
        || vm.memory_exhausted()
        || vm.state.fuel_remaining_u64 != u64::MAX
        || vm.heap.gc_stress
        || vm.state.funcs.is_null()
        || (!in_frame && vm.roots.handles.len() + 2 > vm.roots.handles.capacity())
    {
        return None;
    }
    if settles_child && !settle_children(vm, in_frame) {
        return None;
    }
    let job = vm.roots.microtasks.front()?;
    if !job.child.is_null() || !job.callback.is_object() {
        return None;
    }
    // The job still roots its callback. No safepoint between checking
    // the kind and reading the closure header.
    let raw = vm.heap.ptr_to_raw(job.callback.as_ptr()?);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Closure) {
        return None;
    }
    let mod_id = unsafe { (*(raw as *const ibex_heap::ClosureCell)).module_id };
    let fn_id = hdr.extra;
    if mod_id != vm.active_module {
        return None;
    }
    let m = vm.current_module()?;
    let i = fn_id as usize;
    let fm = m.funcs.get(i)?;
    let nregs = fm.num_regs.max(1);
    let code = fm.code;
    let ics = fm.ics;
    if !m.verified[i]
        || code.is_null()
        // @ref LLP 0007.021#2.5 — a native job must have room for
        // the same top-level entry as the ordinary queue drain.
        || (fm.aot_fn.is_some()
            && (!cfg!(all(feature = "aot-jobs", not(feature = "jit")))
                || vm.state.aot_depth >= crate::abi::AOT_MAX_DEPTH
                // @ref LLP 0019.003#35-large-argument-lists — nested host
                // entries must pass the ordinary native stack checks.
                || vm.nested_rust_depth != 0
                || vm.roots.frames.len() < 2))
        || nregs as usize > vm.roots.reg_stack.len()
    {
        return None;
    }
    #[cfg(feature = "jit")]
    let (native, count_down) = {
        let jit = m.jit_fns[i];
        if vm.state.jit_depth != 0 {
            return None;
        }
        // @ref LLP 0032.002#2.4 — leave the call that can compile or rearm
        // the counter to ordinary entry, with its own frame and live arguments.
        let count_down = jit.is_none() && m.jit_hotness[i] != u16::MAX;
        if count_down && (!_warmup || m.jit_hotness[i] <= 1 || vm.jit_compile_hook.is_none()) {
            return None;
        }
        (jit, count_down)
    };
    #[cfg(not(feature = "jit"))]
    let native = fm.aot_fn;
    Some(VerifiedJob {
        fn_id,
        mod_id,
        code,
        ics,
        nregs,
        native,
        #[cfg(feature = "jit")]
        count_down,
    })
}

// @ref LLP 0007.021#2.5 — a leading job without a callback only settles its child, which usually
// queues the next callback. Settle it here so the batch can go on. Returns `false` if the
// ordinary drain must take the queue.
fn settle_children(vm: &mut Vm, in_frame: bool) -> bool {
    if !in_frame {
        vm.sync_heap_from_state();
        vm.sync_state_from_heap();
    }
    while let Some(&MicrotaskJob {
        callback,
        arg,
        child,
        is_reject,
        ..
    }) = vm.roots.microtasks.front()
        && callback.is_undefined()
        && !child.is_null()
        && !is_reject
    {
        // A promise can need a reaction array, and thus a nursery cell.
        if is_promise(vm, arg) || !forward::resolve(vm, child, arg) {
            return false;
        }
        vm.roots.microtasks.pop_front();
        vm.roots.rust_microtasks_len = vm.roots.microtasks.len() as u32;
        vm.state.fuel_spent = vm.state.fuel_spent.saturating_add(1);
        if vm.roots.microtasks.len() + vm.state.c_microtasks_len as usize
            > vm.roots.microtasks.capacity()
            || flush_reserved_jobs(vm).is_err()
        {
            return false;
        }
    }
    true
}

// @ref LLP 0032.002#2.4 — a verified handoff already reserved enough
// queue capacity. Moving jobs cannot change the heap charge or collect.
#[inline(always)]
fn flush_reserved_jobs(vm: &mut Vm) -> Result<(), OutOfMemory> {
    if vm.heap.is_poisoned() {
        return vm.flush_c_microtasks();
    }
    let count =
        (core::mem::take(&mut vm.state.c_microtasks_len) as usize).min(vm.roots.c_microtasks.len());
    debug_assert!(count <= vm.roots.microtasks.capacity() - vm.roots.microtasks.len());
    for slot in &mut vm.roots.c_microtasks[..count] {
        let job = core::mem::take(slot);
        vm.roots.microtasks.push_back(MicrotaskJob {
            callback: job.callback,
            arg: job.arg,
            child: job.child,
            is_reject: false,
            host: job.pad != 0,
        });
    }
    vm.roots.rust_microtasks_len = vm.roots.microtasks.len() as u32;
    Ok(())
}

#[inline(never)]
pub(super) fn drain_verified_jobs(
    vm: &mut Vm,
    options: Options,
) -> Result<Option<DrainStepOutcome>, VmError> {
    let Options {
        handoff,
        renew,
        forward,
        reuse,
        warmup,
    } = options;
    loop {
        if vm.state.c_microtasks_len != 0 {
            if vm.roots.microtasks.len() + vm.state.c_microtasks_len as usize
                > vm.roots.microtasks.capacity()
            {
                break;
            }
            flush_reserved_jobs(vm).map_err(|_| VmError::OutOfMemory)?;
        }
        let Some(mut next) = next_verified_job(vm, false, warmup) else {
            break;
        };
        let mod_id = next.mod_id;
        vm.sync_heap_from_state();
        vm.sync_state_from_heap();
        vm.state.vm_ptr = (vm as *mut Vm).cast();
        vm.charge_fuel(1)?;
        let mut job = vm.roots.microtasks.pop_front().unwrap();
        vm.roots.rust_microtasks_len = vm.roots.microtasks.len() as u32;
        let mut scope = vm.root_scope();
        let callback = scope.root(job.callback);
        let arg = scope.root(job.arg);
        let vm = scope.vm();
        let depth = vm.roots.handles.len();
        let prev_entry_fp = vm.state.entry_fp;
        let prev_fp = vm.state.fp;
        let prev_ip = vm.state.cur_ip;
        let prev_pause = vm.allow_pause_active;
        let generation = vm.shapes.shape_generation;
        // Bound the delay before the outer exit can reclaim retired JIT slabs.
        let mut left = if renew {
            128
        } else if handoff {
            32
        } else {
            1
        };
        let mut budget = vm.take_fuel_slice();
        let status = loop {
            let vm = scope.vm();
            let VerifiedJob {
                fn_id,
                nregs,
                code,
                ics,
                native,
                #[cfg(feature = "jit")]
                count_down,
                ..
            } = next;
            // Only a charged, dequeued job counts. No guest code ran since
            // validation, and even a direct resolution consumes this call.
            #[cfg(feature = "jit")]
            if count_down {
                vm.modules[mod_id as usize].jit_hotness[fn_id as usize] -= 1;
            }
            // @ref LLP 0032.002#2.4 — a direct resolver with no allocation
            // or barrier can leave the preceding frame installed. Both
            // callback and argument are rooted for this job.
            let mut resolver = if forward && nregs == 5 {
                forward::target(vm, fn_id, job.callback, native.is_some())
            } else {
                None
            };
            let resolved = reuse
                && vm.roots.active_frames == 1
                && forward::try_reuse(vm, &mut resolver, job.arg);
            let status = if resolved {
                DISPATCH_OK
            } else {
                vm.roots.reg_stack[0] = job.arg;
                vm.roots.reg_stack[1..nregs as usize].fill(Value::UNDEFINED);
                let regs = vm.roots.reg_stack.as_mut_ptr().cast();
                vm.roots.frames[0] = crate::abi::CallFrame {
                    saved_ip: core::ptr::null(),
                    saved_regs: core::ptr::null_mut(),
                    saved_ics: core::ptr::null_mut(),
                    regs,
                    closure: job.callback,
                    this_val: Value::UNDEFINED,
                    fn_id,
                    num_regs: nregs,
                    dst_reg: 0,
                    call_len: 0,
                    argc: u32::from(!job.host),
                    mod_id,
                };
                vm.roots.active_frames = 1;
                vm.state.fp = vm.roots.frames.as_mut_ptr();
                vm.state.entry_fp = vm.state.fp;
                vm.state.cur_ip = code;
                vm.state.status = DISPATCH_OK;
                vm.allow_pause_active = true;
                let cage = vm.state.cage_base;
                // Same-module verified code and ICs. The frame and both live values
                // are rooted before the single active C entry (LLP 0015 §4.2).
                if resolver.is_some_and(|p| forward::resolve(vm, p, job.arg)) {
                    vm.state.cur_ip = code.wrapping_add(forward::RETURN_PC);
                    DISPATCH_OK
                } else if let Some(entry) = native {
                    // SAFETY: no guest ran since validating this closure.
                    // A failed resolver has no visible effects.
                    #[cfg(feature = "jit")]
                    unsafe {
                        vm.run_jit_frame(entry)
                    }
                    #[cfg(not(feature = "jit"))]
                    unsafe {
                        #[cfg(all(test, feature = "aot-jobs"))]
                        native_cases::HANDOFFS.set(native_cases::HANDOFFS.get() + 1);
                        vm.run_aot_frame(entry, vm.state.fp, mod_id, fn_id)
                    }
                } else {
                    unsafe { vm.enter_c_dispatch(code, regs, cage, ics, budget) }
                }
            };
            left -= 1;
            // Keep the frame active only on an ordinary return. A change to
            // shape IDs must reach the lifecycle hook before the next entry.
            if status != DISPATCH_OK
                || left == 0
                || vm.active_module != mod_id
                || vm.state.status != DISPATCH_OK
                || vm.state.fp != vm.state.entry_fp
                || vm.shapes.shape_generation != generation
                || vm.roots.handles.len() != depth
                || vm.heap.remembered_overflow
                || vm.roots.microtasks.len() + vm.state.c_microtasks_len as usize
                    > vm.roots.microtasks.capacity()
            {
                break status;
            }
            // The previous handoff already synchronized the cursor. A
            // reused frame can only stage jobs in the fixed-size queue.
            if !resolved {
                vm.sync_heap_from_state();
                // The dispatch heap limit must still fit after any host allocations.
                let room = vm
                    .heap
                    .max_heap_bytes
                    .saturating_sub(vm.heap.charged_bytes());
                if vm.state.nursery_end.saturating_sub(vm.state.nursery_ptr) as usize > room {
                    break status;
                }
            }
            if vm.state.c_microtasks_len != 0 && flush_reserved_jobs(vm).is_err() {
                break DISPATCH_OOM;
            }
            let Some(target) = next_verified_job(vm, true, warmup) else {
                break status;
            };
            // Same one-tick charge as charge_fuel(1). The guards above ruled
            // out finite fuel, an interrupt, or a deadline before dequeueing.
            budget = if renew && !vm.overdraw_slice_active {
                vm.renew_job_slice()
            } else {
                vm.settle_fuel_slice();
                vm.state.fuel_spent = vm.state.fuel_spent.saturating_add(1);
                vm.take_fuel_slice()
            };
            next = target;
            job = vm.roots.microtasks.pop_front().unwrap();
            vm.roots.rust_microtasks_len = vm.roots.microtasks.len() as u32;
            scope.set(callback, job.callback);
            scope.set(arg, job.arg);
        };
        let vm = scope.vm();
        let outcome = vm.finish_entry(
            status,
            true,
            prev_pause,
            0,
            prev_entry_fp,
            prev_fp,
            prev_ip,
            mod_id,
            depth,
        );
        match outcome {
            Ok(RunOutcome::Completed(_)) => (),
            Ok(RunOutcome::OutOfFuel) => {
                return Ok(Some(DrainStepOutcome::PausedFrame(HeapPtr32::NULL)));
            }
            Err(VmError::Thrown(msg)) => {
                let exc = vm.roots.pending_exception;
                clear_throw_status(vm);
                if job.host && report_failure(vm, exc).map_err(|_| VmError::OutOfMemory)? {
                    continue;
                }
                vm.roots.pending_exception = exc;
                return Err(VmError::Thrown(msg));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

#[cfg(test)]
#[test]
fn sync_iterator_values_keep_order_and_fuel() {
    let source = r#"
        const log = [];
        let on = true;
        async function tick() { while (on) { await undefined; log.push('.'); } }
        const late = v => Promise.resolve().then(() => {}).then(() => v);
        async function walk(values) {
            try {
                for await (const v of values) log.push(typeof v === 'object' ? JSON.stringify(v) : v);
            } catch (e) { log.push('!' + e); }
            log.push(';');
        }
        async function work() {
            tick();
            await walk([1, 2.5, 'a', null, { a: 1 }, [2]]);
            await walk([Promise.resolve(3), Promise.resolve({ b: 1.5 }), late(4)]);
            await walk([{ then(r) { r(5); } }, Promise.reject(6), 7]);
            Object.prototype.then = function(r) { delete Object.prototype.then; r({ value: 8 }); };
            await walk([0, 9]);
            on = false;
            let sum = 0;
            const many = async (n) => { for await (const v of Array(n).fill(n)) sum += v; };
            const all = [];
            for (let n = 0; n < 100; n++) all.push(many(n));
            for (const one of all) await one;
            globalThis.answer = log.join('') + sum;
        }
        work();
    "#;
    let bytes = ibex_compile::compile_source(source, &Default::default()).unwrap();
    let run = |grant, ordinary| {
        let mut vm = Vm::new(crate::VmConfig {
            fuel_budget: grant,
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        if ordinary {
            vm.set_deadline(Some(
                std::time::Instant::now() + std::time::Duration::from_secs(3600),
            ));
        }
        vm.load_module(bytes.clone()).unwrap();
        let mut result = vm.run_loaded_module_stepped().unwrap();
        while matches!(result, RunOutcome::OutOfFuel) {
            result = vm.resume_with_fuel(grant).unwrap();
        }
        let (answer, fuel) = (vm.get_global("answer"), vm.fuel_spent());
        (crate::coerce::to_string_val(&mut vm, answer).unwrap(), fuel)
    };
    let batch = run(u64::MAX, false);
    assert_eq!(
        batch.0,
        r#"..1..2.5..a..null..{"a":1}..[2]..;...3..{"b":1.5}..4..;....5..!6;....8..9..;..328350"#
    );
    assert_eq!(batch, run(u64::MAX, true));
    assert_eq!(batch, run(500, false));
}

#[cfg(all(test, feature = "aot-jobs", not(feature = "jit")))]
mod native_cases {
    use super::*;
    use crate::abi::{CallFrame, IbexAotFn, VmState};

    thread_local! {
        pub(super) static HANDOFFS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        static ENTRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    // Each bound entry has a visible effect, even on a forwarding body.
    unsafe extern "C" fn count(state: *mut VmState, frame: *mut CallFrame, out: *mut u64) -> i32 {
        ENTRIES.set(ENTRIES.get() + 1);
        // SAFETY: the dispatcher installed this verified closure's frame.
        unsafe { crate::aot_rt::ibex_aot_dispatch_interpreted(state, frame, (*frame).fn_id, out) }
    }

    #[test]
    fn childless_throw_keeps_the_next_job_queued() {
        let bytes = ibex_compile::compile_source(
            r#"
            globalThis.seen = 0;
            globalThis.job = n => {
                globalThis.seen = globalThis.seen * 10 + n;
                if (n === 2) throw 37;
            };
        "#,
            &Default::default(),
        )
        .unwrap();
        let run = |bind, disable| {
            let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
            vm.load_module(bytes.clone()).unwrap();
            if bind {
                let n = vm.current_module().unwrap().funcs.len();
                vm.bind_verified_entries(&vec![Some(count as IbexAotFn); n])
                    .unwrap();
            }
            if disable {
                vm.set_deadline(Some(std::time::Instant::now() + std::time::Duration::from_secs(3600)));
            }
            assert!(matches!(
                vm.run_loaded_module_stepped().unwrap(),
                RunOutcome::Completed(_)
            ));
            let handles = vm.roots.handles.len();
            for n in 1..=3 {
                let callback = vm.get_global("job");
                vm.enqueue_microtask(MicrotaskJob {
                    callback,
                    arg: Value::from_f64(f64::from(n)),
                    child: HeapPtr32::NULL,
                    is_reject: false,
                    host: false,
                })
                .unwrap();
            }
            if bind && !disable && !vm.heap.gc_stress {
                assert!(next_verified_job(&mut vm, false, false).is_some());
                vm.nested_rust_depth = Vm::SPREAD_STACK_GUARD.1;
                assert!(next_verified_job(&mut vm, false, false).is_none());
                vm.nested_rust_depth = 0;
            }
            HANDOFFS.set(0);
            ENTRIES.set(0);
            let Err(VmError::Thrown(message)) = drain_microtasks_stepped(&mut vm, true) else {
                panic!("the second callback must throw");
            };
            let spent = vm.fuel_spent();
            assert_eq!(vm.roots.pending_exception.as_f64(), Some(37.0));
            assert_eq!(vm.get_global("seen").as_f64(), Some(12.0));
            assert_eq!(vm.roots.handles.len(), handles);
            assert_eq!(vm.roots.microtasks.len(), 1);
            assert_eq!(vm.roots.active_frames, 0);
            assert_eq!(vm.state.aot_depth, 0);
            assert_eq!(ENTRIES.get(), if bind { 2 } else { 0 });
            if bind && !disable && !vm.heap.gc_stress {
                assert_eq!(HANDOFFS.get(), 2);
            }
            clear_throw_status(&mut vm);
            assert!(matches!(
                drain_microtasks_stepped(&mut vm, true),
                Ok(DrainStepOutcome::Done)
            ));
            assert!(!vm.has_pending_microtasks());
            assert_eq!(vm.roots.handles.len(), handles);
            assert_eq!(vm.get_global("seen").as_f64(), Some(123.0));
            (message, spent, vm.fuel_spent())
        };
        let native = run(true, false);
        assert_eq!(native, run(true, true));
        assert_eq!(native, run(false, false));
    }

    #[cfg(not(feature = "aot-census"))]
    unsafe extern "C" fn dispatch(
        state: *mut VmState,
        frame: *mut CallFrame,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: dispatch the actual verified bytecode on its active frame.
        unsafe { crate::aot_rt::ibex_aot_dispatch_interpreted(state, frame, (*frame).fn_id, out) }
    }

    #[cfg(not(feature = "aot-census"))]
    #[test]
    fn host_replacement_revokes_both_await_proofs() {
        use crate::abi::aot_kind::{AOT_AWAIT_EXECUTOR, AOT_FORWARD_JOB};
        let bytes = ibex_compile::compile_source(
            r#"
            async function relay(x) { return await x; }
            async function check() {
                let pending, seen = 0;
                const gate = new Promise(resolve => { pending = resolve; });
                const p = relay(gate);
                pending(12);
                const a = await p;
                const v = {};
                const late = relay(Promise.resolve(v));
                Object.defineProperty(v, "then", { get() { seen++; throw 7; } });
                const b = await late.catch(e => e);
                globalThis.answer = a + b + seen + await relay(2);
            }
            check();
        "#,
            &Default::default(),
        )
        .unwrap();
        let image = crate::VerifiedModule::from_bytes(bytes).unwrap();
        let run = |rebind: bool| {
            let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
            vm.load_verified_module(&image).unwrap();
            let n = vm.current_module().unwrap().funcs.len();
            let mut selected = vec![None; n];
            for (id, entry) in selected.iter_mut().enumerate() {
                vm.bind_preverified_aot_func(id as u32, dispatch).unwrap();
                let f = &vm.current_module().unwrap().funcs[id];
                if matches!(f.pad0, AOT_FORWARD_JOB | AOT_AWAIT_EXECUTOR) {
                    *entry = Some(count as IbexAotFn);
                } else {
                    *entry = Some(dispatch as IbexAotFn);
                }
            }
            for kind in [AOT_FORWARD_JOB, AOT_AWAIT_EXECUTOR] {
                assert!(
                    vm.current_module()
                        .unwrap()
                        .funcs
                        .iter()
                        .any(|f| f.pad0 == kind)
                );
            }
            if rebind {
                vm.bind_verified_entries(&selected).unwrap();
                assert!(
                    vm.current_module()
                        .unwrap()
                        .funcs
                        .iter()
                        .all(|f| !matches!(f.pad0, AOT_FORWARD_JOB | AOT_AWAIT_EXECUTOR))
                );
            }
            ENTRIES.set(0);
            assert!(matches!(
                vm.run_loaded_module_stepped().unwrap(),
                RunOutcome::Completed(_)
            ));
            assert_eq!(vm.get_global("answer").as_f64(), Some(22.0));
            assert_eq!(vm.state.aot_depth, 0);
            assert!(!vm.has_pending_microtasks());
            assert_eq!(ENTRIES.get(), if rebind { 6 } else { 0 });
            vm.fuel_spent()
        };
        assert_eq!(run(true), run(false));
    }

    #[test]
    fn native_jobs_keep_the_entry_and_the_queue() {
        let source = r#"
            async function forward(n) { return await n; }
            async function work() {
                let sum = 0;
                for (let n = 1; n <= 140; n++) sum += await forward(n);
                let order = 0;
                let first = forward(1);
                first.then(n => { order = 10 * order + n; });
                Promise.resolve(2).then(n => { order = 10 * order + n; });
                await first;
                let v = await Promise.resolve(0).then(() => { throw 17; }).catch(e => e);
                globalThis.answer = sum + v + order;
            }
            work();
        "#;
        let bytes = ibex_compile::compile_source(source, &Default::default()).unwrap();
        for grant in [7, u64::MAX] {
            let run = |bind, disable| {
                let mut vm = Vm::new(crate::VmConfig {
                    fuel_budget: grant,
                    ..Default::default()
                })
                .unwrap();
                if disable {
                    vm.set_deadline(Some(std::time::Instant::now() + std::time::Duration::from_secs(3600)));
                }
                vm.load_module(bytes.clone()).unwrap();
                if bind {
                    let n = vm.current_module().unwrap().funcs.len();
                    vm.bind_verified_entries(&vec![Some(count as IbexAotFn); n])
                        .unwrap();
                }
                HANDOFFS.set(0);
                ENTRIES.set(0);
                let mut result = vm.run_loaded_module_stepped().unwrap();
                let mut stops = Vec::new();
                while matches!(result, RunOutcome::OutOfFuel) {
                    stops.push(vm.fuel_spent());
                    assert!(stops.len() < 4096);
                    result = vm.resume_with_fuel(grant).unwrap();
                }
                assert!(matches!(result, RunOutcome::Completed(_)));
                assert_eq!(vm.state.aot_depth, 0);
                assert!(!vm.has_pending_microtasks());
                assert_eq!(vm.get_global("answer").as_f64(), Some(9908.0));
                let enabled = bind && !disable && grant == u64::MAX && !vm.heap.gc_stress;
                if enabled {
                    assert!(HANDOFFS.get() > 128);
                } else {
                    assert_eq!(HANDOFFS.get(), 0);
                }
                ((stops, vm.fuel_spent()), ENTRIES.get())
            };
            let trial = run(true, false);
            assert!(trial.1 > 0);
            assert_eq!(trial, run(true, true));
            assert_eq!(trial.0, run(false, false).0);
        }
    }
}
