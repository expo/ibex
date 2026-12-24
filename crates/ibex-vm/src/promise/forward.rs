//! @ref LLP 0032.002#2.4 — a verified reaction that only forwards its argument.
use super::*;
use ibex_bc::{FUNC_FLAG_NO_PROTOTYPE, FUNC_FLAG_NON_CONSTRUCTOR, Opcode};
use ibex_heap::{ClosureCell, FLAG_NF_BOUND_PTR, NativeFnCell};

const FORWARD: &[u8] = &[
    Opcode::GetUpvals as u8,
    1,
    0,
    2,
    Opcode::Call1 as u8,
    3,
    1,
    0,
    Opcode::RetUndef as u8,
];

pub(super) const RETURN_PC: usize = FORWARD.len() - 1;

// A catch handler can follow the return. It is unreachable only if
// resolution completes without throwing or entering guest code.
#[inline]
fn is_forward(f: &crate::abi::FuncExecMeta, code: &[u8]) -> bool {
    f.flags == (FUNC_FLAG_NON_CONSTRUCTOR | FUNC_FLAG_NO_PROTOTYPE)
        && f.num_params == 1
        && f.num_upvalues == 2
        && f.num_regs == 5
        && code.starts_with(FORWARD)
}

#[cfg(all(
    feature = "aot-jobs",
    not(any(feature = "jit", feature = "aot-census"))
))]
pub(crate) fn classify_native_forward(f: &mut crate::abi::FuncExecMeta, code: &[u8]) {
    if f.pad0 == 0 && is_forward(f, code) {
        f.pad0 = crate::abi::aot_kind::AOT_FORWARD_JOB;
    }
}

#[inline]
pub(super) fn target(vm: &Vm, id: u32, callback: Value, native: bool) -> Option<HeapPtr32> {
    let m = vm.current_module()?;
    let i = id as usize;
    let f = m.funcs.get(i)?;
    if native {
        // @ref LLP 0037.000#219 — a host callback can implement arbitrary
        // behavior. Only the individual preverified entry permits forwarding.
        if !cfg!(all(
            feature = "aot-jobs",
            not(any(feature = "jit", feature = "aot-census"))
        )) || f.pad0 != crate::abi::aot_kind::AOT_FORWARD_JOB
        {
            return None;
        }
    } else if !is_forward(f, m.view().function_code(m.func_metas.get(i)?)?) {
        return None;
    }
    let raw = vm.heap.ptr_to_raw(callback.as_ptr()?);
    // SAFETY: next_verified_job checked the rooted closure. The live
    // capture count bounds this read and no safepoint has intervened.
    let header = unsafe { *raw.cast::<CellHeader>() };
    if header.kind() != Some(CellKind::Closure) || header.aux() != 2 {
        return None;
    }
    let slot = unsafe { *raw.add(size_of::<ClosureCell>()).cast::<SmallValue>() };
    if slot.tag() != ibex_value::STAG_OBJECT {
        return None;
    }
    let ptr = slot.as_ptr().filter(|p| !p.is_null())?;
    let raw = vm.heap.ptr_to_raw(ptr);
    // SAFETY: the capture is a live object. Check its kind before reading the binding.
    let header = unsafe { *raw.cast::<CellHeader>() };
    if header.kind() != Some(CellKind::NativeFn)
        || header.extra != BuiltinId::PromiseResolveDirect as u32
        || header.flags() & FLAG_NF_BOUND_PTR == 0
    {
        return None;
    }
    let promise = unsafe { (*raw.cast::<NativeFnCell>()).bound_cap };
    (promise != 0).then_some(HeapPtr32::new(promise))
}

// @ref LLP 0032.002#2.4 — leave old targets and promise adoption for
// the prepared frame. They can need a write barrier or a reaction array.
// Once attempted, a miss goes straight to the original bytecode.
#[inline]
pub(super) fn try_reuse(vm: &mut Vm, resolver: &mut Option<HeapPtr32>, arg: Value) -> bool {
    let Some(promise) = resolver.take_if(|p| vm.heap.is_nursery(*p) && !is_promise(vm, arg)) else {
        return false;
    };
    let resolved = resolve(vm, promise, arg);
    #[cfg(test)]
    if resolved {
        REUSED.set(REUSED.get() + 1);
    }
    resolved
}

#[inline]
pub(super) fn resolve(vm: &mut Vm, promise: HeapPtr32, arg: Value) -> bool {
    // Boxing a number can advance the nursery before a queue-capacity miss.
    if arg.is_number() && SmallValue::try_pack_inline(arg).is_err() {
        return false;
    }
    let mut result = 0;
    // SAFETY: the native resolver is bound to this live promise. The C
    // fast path does not collect, reenter, or settle anything on a miss.
    let status = unsafe {
        crate::jit_rt::ibex_try_bound_promise_resolve_fast(
            vm.state.as_ptr(),
            vm.state.cage_base,
            promise.raw(),
            &arg.raw(),
            1,
            &mut result,
        )
    };
    if status != 2 {
        return false;
    }
    // The job tick is already paid. Native resolution consumes no call tick.
    #[cfg(test)]
    HITS.set(HITS.get() + 1);
    vm.state.record_box_floor = 0;
    vm.state.return_val = Value::UNDEFINED;
    true
}

#[cfg(test)]
thread_local! {
    static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn forward_keeps_late_then_lookup_and_fuel() {
    use crate::vm::VmConfig;
    let src = r#"
        async function forward(x) { return await x; }
        async function run() {
            let sum = 0;
            for (let i=0; i<80; ++i) sum += await forward(1);
            let x = {}, hits = 0;
            let out = forward(Promise.resolve(x));
            Object.defineProperty(x, "then", { get() { ++hits; throw 23; } });
            sum += await out.catch(e => e);
            sum += await forward(0.5);
            let order = 0;
            const pending = forward(1);
            pending.then(x => { order = order*10 + x; });
            Promise.resolve(2).then(x => { order = order*10 + x; });
            await pending;
            globalThis.order = order;
            // More reactions than fit in the staging queue force a retry.
            let count = 0;
            const many = forward(3);
            for (let i=0; i<70; ++i) many.then(v => { count += v; });
            await many;
            globalThis.received = count;
            globalThis.answer = sum + hits;
        }
        run();
    "#;
    let code = ibex_compile::compile_source(src, &Default::default()).unwrap();
    for step in [7, u64::MAX] {
        let run = |batch: bool| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                ..VmConfig::default()
            })
            .unwrap();
            #[cfg(feature = "jit")]
            if batch {
                vm.jit_hotness_threshold = 2;
                vm.jit_compile_hook = Some(Box::new(|_, _, _| None));
            }
            #[cfg(not(feature = "jit"))]
            if !batch {
                vm.set_deadline(Some(std::time::Instant::now() + std::time::Duration::from_secs(3600)));
            }
            HITS.set(0);
            REUSED.set(0);
            let mut result = vm.run_module_stepped(code.clone()).unwrap();
            let mut stops = Vec::new();
            while matches!(result, RunOutcome::OutOfFuel) {
                stops.push(vm.fuel_spent());
                result = vm.resume_with_fuel(step).unwrap();
            }
            assert!(matches!(result, RunOutcome::Completed(_)));
            assert_eq!(vm.get_global("answer").as_f64(), Some(104.5));
            assert_eq!(vm.get_global("order").as_f64(), Some(21.0));
            assert_eq!(vm.get_global("received").as_f64(), Some(210.0));
            let enabled = batch && step == u64::MAX && !vm.heap.gc_stress;
            #[cfg(feature = "jit")]
            let enabled = enabled
                && std::env::var_os("IBEX_JIT_NO_STAGED").is_none()
                && std::env::var_os("IBEX_JIT_NO_JOB_RESOLVE").is_none();
            assert_eq!(HITS.get() > 0, enabled);
            let reuse = enabled;
            #[cfg(feature = "jit")]
            let reuse = reuse
                && std::env::var_os("IBEX_JIT_NO_HANDOFF").is_none()
                && std::env::var_os("IBEX_JIT_NO_JOB_REUSE").is_none();
            assert_eq!(REUSED.get() > 0, reuse);
            (stops, vm.fuel_spent())
        };
        assert_eq!(run(true), run(false));
    }
}

#[cfg(feature = "jit")]
#[test]
fn warming_jobs_preserve_compilation_and_retry_positions() {
    use crate::vm::VmConfig;
    use std::{cell::RefCell, rc::Rc};

    let src = r#"
        async function relay(x) { return await x; }
        async function run() {
            let sum = 0;
            for (let i = 1; i <= 38; ++i) {
                globalThis.iteration = i;
                sum += await relay(i);
            }
            globalThis.answer = sum;
        }
        run();
    "#;
    let code = ibex_compile::compile_source(src, &Default::default()).unwrap();
    let run = |fuel_budget| {
        let mut vm = Vm::new(VmConfig {
            fuel_budget,
            ..VmConfig::default()
        })
        .unwrap();
        let probes = Rc::new(RefCell::new(Vec::new()));
        let log = probes.clone();
        vm.jit_hotness_threshold = 5;
        vm.jit_compile_hook = Some(Box::new(move |vm, module, id| {
            let iteration = vm.get_global("iteration").as_f64().unwrap() as u32;
            log.borrow_mut().push((id, iteration));
            // Every probe asks for another sample. No callback ever retires.
            vm.modules[module as usize].jit_hotness[id as usize] = 7;
            None
        }));
        HITS.set(0);
        let result = vm.run_module_stepped(code.clone()).unwrap();
        assert!(matches!(result, RunOutcome::Completed(_)));
        assert_eq!(vm.get_global("answer").as_f64(), Some(741.0));
        let enabled = fuel_budget == u64::MAX
            && !vm.heap.gc_stress
            && std::env::var_os("IBEX_JIT_NO_STAGED").is_none()
            && std::env::var_os("IBEX_JIT_NO_JOB_RESOLVE").is_none()
            && std::env::var_os("IBEX_JIT_NO_JOB_WARMUP").is_none();
        assert_eq!(HITS.get() > 0, enabled);
        let probes = probes.take();
        assert!(probes.iter().any(|&(_, i)| i == 12));
        (probes, vm.fuel_spent())
    };
    // Finite fuel always uses ordinary entry, including during warmup.
    assert_eq!(run(u64::MAX), run(1_000_000));
}
