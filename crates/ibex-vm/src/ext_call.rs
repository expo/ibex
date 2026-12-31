//! Direct C-ABI external-native embedder hook, external fixed-address root slabs,
//! and external-native `.length` allocators.
//!
//! @ref LLP 0007.001#5 -- direct external-native hook, external root slabs, and .length allocators

use crate::abi::{DISPATCH_OOM, VmState};
use crate::vm::Vm;
use ibex_heap::OutOfMemory;
use ibex_value::{HeapPtr32, Value};

/// Direct C-ABI fast hook for `BuiltinId::InvokeExternalNative`.
///
/// Called from C dispatch when installed via [`Vm::set_fast_ext_call`], `fast_ext_guards == 0`,
/// and `(bound_cap >> 16) == fast_ext_mod_id`.
/// Arguments: `(ctx, state, bound_cap, this_raw, args_ptr, argc, out_status)`.
/// See [`Vm::set_fast_ext_call`] for the safety, entry/settle, GC-rooting, and bailout contract.
///
/// @ref LLP 0007.001#5 -- direct C-ABI external-native hook
pub type IbexFastExtFn = unsafe extern "C" fn(
    *mut core::ffi::c_void,
    *mut VmState,
    u32,
    u64,
    *const u64,
    u32,
    *mut i32,
) -> u64;

const _: () = {
    assert!(core::mem::offset_of!(VmState, vm_ptr) == 0);
};

unsafe extern "C" {
    fn ibex_vm_state_sizeof() -> usize;
    fn ibex_vm_state_off_fast_ext_fn() -> usize;
    fn ibex_vm_state_off_fast_ext_guards() -> usize;
    fn ibex_vm_state_off_fast_ext_mod_id() -> usize;
}

/// Returns `(sizeof(VmState), offsetof(fast_ext_fn), offsetof(fast_ext_guards), offsetof(fast_ext_mod_id))`
/// from the compiled C `dispatch.c` translation unit (for `tests/c_abi_parity.rs`).
#[doc(hidden)]
pub fn c_vm_state_tail_layout() -> (usize, usize, usize, usize) {
    unsafe {
        (
            ibex_vm_state_sizeof(),
            ibex_vm_state_off_fast_ext_fn(),
            ibex_vm_state_off_fast_ext_guards(),
            ibex_vm_state_off_fast_ext_mod_id(),
        )
    }
}

fn alloc_external_native_inner(
    vm: &mut Vm,
    name: &str,
    packed: u32,
    length: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    let ptr = crate::object::alloc_native_fn(
        vm,
        crate::builtin_ids::BuiltinId::InvokeExternalNative as u32,
        name,
        packed,
    )?;
    if length != 0 {
        unsafe {
            let cell = vm.heap.ptr_to_raw(ptr) as *mut ibex_heap::NativeFnCell;
            (*cell).header = ibex_heap::CellHeader::new(
                ibex_heap::CellKind::NativeFn,
                (*cell).header.flags(),
                length,
                (*cell).header.extra,
            );
        }
    }
    Ok(ptr)
}

/// Allocate a `NativeFnCell` backed by a registered [`crate::builtins::ExternalNativeFn`] dispatcher and `op_id`.
pub fn alloc_external_native_fn(
    vm: &mut Vm,
    name: &str,
    mod_id: u16,
    op_id: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    alloc_external_native_fn_with_length(vm, name, mod_id, op_id, 0)
}

/// Allocate a `NativeFnCell` backed by a registered [`crate::builtins::ExternalNativeFn`] with implicit `.length`.
pub fn alloc_external_native_fn_with_length(
    vm: &mut Vm,
    name: &str,
    mod_id: u16,
    op_id: u16,
    length: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    let packed = ((mod_id as u32) << 16) | ((op_id & 0x7FFF) as u32);
    alloc_external_native_inner(vm, name, packed, length)
}

/// Allocate a non-constructor `NativeFnCell` backed by a registered [`crate::builtins::ExternalNativeFn`]
/// dispatcher (`isConstructor(fn) === false`, throws `TypeError` on `new` / `Reflect.construct`).
pub fn alloc_external_native_method(
    vm: &mut Vm,
    name: &str,
    mod_id: u16,
    op_id: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    alloc_external_native_method_with_length(vm, name, mod_id, op_id, 0)
}

/// Allocate a non-constructor `NativeFnCell` backed by a registered [`crate::builtins::ExternalNativeFn`]
/// dispatcher with implicit `.length`.
pub fn alloc_external_native_method_with_length(
    vm: &mut Vm,
    name: &str,
    mod_id: u16,
    op_id: u16,
    length: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    let packed = ((mod_id as u32) << 16) | 0x8000 | ((op_id & 0x7FFF) as u32);
    alloc_external_native_inner(vm, name, packed, length)
}

impl Vm {
    /// Install or clear an optional direct C-ABI external-native fast call hook for dispatcher `mod_id`.
    ///
    /// When installed (`func.is_some()`), `fast_ext_guards == 0`, and `(bound_cap >> 16) == mod_id`,
    /// C dispatch invokes `func` directly for `BuiltinId::InvokeExternalNative` instead of crossing
    /// Rust `ibex_slow_call_external_native`. Functions belonging to any other registered `mod_id`
    /// always take the standard Rust slow path.
    ///
    /// `bound_cap` packs `(mod_id << 16) | 0x8000 (non-constructor bit) | op_id (0..=0x7FFF)`.
    /// Both `Vm::from_template` and `Vm::reset_from_template` clear the hook alongside external
    /// root slabs so a hook cannot outlive the slabs or dispatcher table it depends on.
    ///
    /// @ref LLP 0007.001#5 -- direct external-native fast hook
    ///
    /// # Safety
    /// - When `func.is_some()`, `ctx` must remain valid for any reads or writes `func` performs
    ///   (without violating Rust aliasing rules) until the hook is replaced, cleared, reset via
    ///   `reset_from_template`, or the `Vm` is dropped.
    /// - `this_raw` and `args[0..argc]` are unrooted raw NaN-boxed `Value` bits; any hook that
    ///   allocates on the GC heap or re-enters JS must root them first.
    /// - On handled return (`*out_status == 0`), any hook that accesses `Vm` or `Heap` must start
    ///   with `let depth = vm.enter_fast_ext_call()` (syncing `heap.nursery_ptr = state.nursery_ptr`
    ///   and saving the handle root depth) and finish with `vm.settle_fast_ext_call(depth, res)`.
    /// - On bailout (`*out_status != 0`), C dispatch falls through to
    ///   `ibex_slow_call_external_native` with the original unrooted C arguments, so the hook must
    ///   not have triggered GC, mutated JS/VM state, or modified `VmState::status`.
    pub unsafe fn set_fast_ext_call(
        &mut self,
        mod_id: u16,
        func: Option<IbexFastExtFn>,
        ctx: *mut core::ffi::c_void,
    ) {
        self.state.fast_ext_fn = func;
        self.state.fast_ext_ctx = ctx;
        self.state.fast_ext_mod_id = if func.is_some() { mod_id as u32 } else { u32::MAX };
        self.refresh_fast_ext_guards();
    }

    /// Synchronize `heap.nursery_ptr` from `VmState` on entry to an `IbexFastExtFn` hook and return
    /// the saved handle-root depth to pass to [`Self::settle_fast_ext_call`].
    #[inline(always)]
    pub fn enter_fast_ext_call(&mut self) -> usize {
        self.heap.nursery_ptr = self.state.nursery_ptr;
        #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
        self.heap.prefault_nursery();
        self.roots.handles.len()
    }

    /// Complete an `IbexFastExtFn` call with the same epilogue invariants as the Rust slow path:
    /// syncs pending atom/shape/symbol aux bytes, enforces handle-root balance, polls deadlines
    /// and interrupt aborts, clamps `nursery_end` and latches `fast_ext_guards = 1` on
    /// `remembered_overflow`, and settles throws/OOM/budget.
    #[inline]
    pub fn settle_fast_ext_call(
        &mut self,
        root_depth_before: usize,
        res: Result<Value, Value>,
    ) -> u64 {
        if self.heap.is_poisoned()
            || self.roots.atoms.is_oom()
            || self.sync_atom_aux_bytes().is_err()
        {
            self.state.status = DISPATCH_OOM;
            self.state.fast_ext_guards = 1;
            if self.roots.handles.len() > root_depth_before {
                self.roots.handles.truncate(root_depth_before);
            }
            return Value::UNDEFINED.raw();
        }
        let after = self.roots.handles.len();
        if after != root_depth_before {
            debug_assert_eq!(
                after, root_depth_before,
                "IbexFastExtFn leaked GC roots (before={root_depth_before}, after={after})"
            );
            if after > root_depth_before {
                self.roots.handles.truncate(root_depth_before);
            }
        }
        let res = if self.check_deadline() || self.check_interrupt_abort() {
            self.mark_budget_exceeded();
            Err(Value::UNDEFINED)
        } else {
            res
        };
        if self.heap.remembered_overflow {
            self.state.nursery_end = self.state.nursery_ptr;
            self.state.fast_ext_guards = 1;
        }
        self.state.date_now_system = u32::from(matches!(self.host_env.clock, crate::host::HostClock::System));
        crate::slow::settle_slow_call(self, res)
    }

    /// Recompute `VmState::fast_ext_guards`: non-zero forces the full Rust external-native path
    /// whenever profiling, preemption, interrupts, GC stress, OOM, finite fuel, or detailed
    /// slow-stats tracking are active.
    #[inline(always)]
    pub(crate) fn refresh_fast_ext_guards(&mut self) {
        self.state.date_now_system = u32::from(matches!(self.host_env.clock, crate::host::HostClock::System));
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
            || self.state.fuel_remaining_u64 != u64::MAX;
        self.state.fast_ext_guards = u32::from(blocked);
    }

    /// Register a fixed-address external slab of `Value` slots (`count` entries at byte `stride`)
    /// to be traced and updated in place on every minor and major GC. Returns a strictly monotonic
    /// handle ID (preserved across `reset_from_template`) for [`Self::unregister_ext_root_slab`].
    ///
    /// @ref LLP 0007.001#5 -- external root slabs
    ///
    /// # Safety
    /// Every slot at `base + i * stride` for `0 <= i < count` must remain valid, aligned for
    /// `Value`, and initialized to a valid `Value` (for example `Value::UNDEFINED`) until
    /// unregistered via [`Self::unregister_ext_root_slab`], [`Self::clear_ext_root_slabs`],
    /// `reset_from_template`, or VM drop. `count * stride` must not overflow `isize::MAX`.
    pub unsafe fn register_ext_root_slab(
        &mut self,
        base: *mut Value,
        count: usize,
        stride: usize,
    ) -> u64 {
        debug_assert!(
            count == 0
                || (!base.is_null()
                    && (base as usize).is_multiple_of(core::mem::align_of::<Value>()))
        );
        debug_assert!(
            count <= 1
                || (stride >= core::mem::size_of::<Value>()
                    && stride.is_multiple_of(core::mem::align_of::<Value>()))
        );
        let id = self.roots.next_ext_root_slab_id;
        self.roots.next_ext_root_slab_id = self.roots.next_ext_root_slab_id.wrapping_add(1);
        self.roots.ext_root_slabs.push((id, base, count, stride));
        id
    }

    /// Unregister a single external root slab by the handle returned from
    /// [`Self::register_ext_root_slab`]. Returns `true` if the slab was found and removed.
    pub fn unregister_ext_root_slab(&mut self, id: u64) -> bool {
        if let Some(pos) = self.roots.ext_root_slabs.iter().position(|&(sid, ..)| sid == id) {
            self.roots.ext_root_slabs.swap_remove(pos);
            true
        } else {
            false
        }
    }

    /// Unregister all external host root slabs (must be called before freeing slab memory).
    pub fn clear_ext_root_slabs(&mut self) {
        self.roots.ext_root_slabs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::register_external_native;
    use crate::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink};
    use crate::vm::{MicrotaskJob, VmConfig, VmError};
    use crate::InterruptHandle;
    use ibex_compile::{CompileOptions, compile_source};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn fast_ext_call_hook_dispatch_bailout_throw_oom_and_guards() {
        static SLOW_CALLS: AtomicUsize = AtomicUsize::new(0);
        static OTHER_MOD_CALLS: AtomicUsize = AtomicUsize::new(0);

        struct HookCounters {
            fast_calls: AtomicUsize,
            expected_mod_id: u16,
        }

        struct DummyProfiler {
            #[cfg(feature = "pgo-calls")]
            calls_only_flag: bool,
        }
        impl ProfilerSink for DummyProfiler {
            #[cfg(feature = "pgo-calls")]
            fn calls_only(&self) -> bool {
                self.calls_only_flag
            }
            fn on_js_boundary(&mut self, _vm: &Vm, _kind: JsBoundaryKind, _now: Instant, _f: u64) {}
            fn on_native_enter(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
            fn on_native_exit(&mut self, _vm: &Vm, _c: NativeCallee, _now: Instant, _f: u64) {}
            fn as_any(&self) -> &dyn core::any::Any {
                self
            }
            fn into_any(self: Box<Self>) -> Box<dyn core::any::Any> {
                self
            }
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
                    if vm.take_external_new_target().is_some() {
                        let proto = vm.roots.intrinsics.object_proto;
                        let obj = crate::object::alloc_object_with_proto(vm, proto, 2)
                            .map_err(|_| vm.make_range_error("oom"))?;
                        let r = vm.push_root(Value::from_object(obj));
                        let a = vm.roots.atoms.intern("v");
                        let live = vm.root_at(r).as_ptr().unwrap();
                        crate::object::put_own_prop_unchecked(vm, live, a, Value::from_f64(x + 20.0))
                            .map_err(|_| vm.make_range_error("oom"))?;
                        let out = vm.root_at(r);
                        vm.pop_roots(r);
                        return Ok(out);
                    }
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

        fn other_mod_ext(
            _vm: &mut Vm,
            _this: Value,
            args: &[Value],
            _op_id: u16,
        ) -> Result<Value, Value> {
            OTHER_MOD_CALLS.fetch_add(1, Ordering::Relaxed);
            let x = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
            Ok(Value::from_f64(x + 500.0))
        }

        unsafe extern "C" fn fast_ext(
            ctx: *mut core::ffi::c_void,
            state: *mut VmState,
            bound_cap: u32,
            _this_raw: u64,
            args_ptr: *const u64,
            argc: u32,
            out_status: *mut i32,
        ) -> u64 {
            let counters = unsafe { &*(ctx as *const HookCounters) };
            assert_eq!((bound_cap >> 16) as u16, counters.expected_mod_id);
            let op_id = (bound_cap & 0x7FFF) as u16;
            if op_id == 2 {
                unsafe {
                    *out_status = 1;
                }
                return Value::UNDEFINED.raw();
            }
            counters.fast_calls.fetch_add(1, Ordering::Relaxed);
            let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
            let depth = vm.enter_fast_ext_call();
            let res: Result<Value, Value> = match op_id {
                1 => {
                    let x = if argc > 0 && !args_ptr.is_null() {
                        Value(unsafe { *args_ptr }).as_f64().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let _ = vm.alloc_ascii_fast(b"fast_alloc");
                    Ok(Value::from_f64(x + 100.0))
                }
                3 => Err(vm.make_type_error("fast_boom")),
                4 => {
                    vm.heap.latch_oom();
                    Ok(Value::UNDEFINED)
                }
                5 => {
                    let arg0 = if argc > 0 && !args_ptr.is_null() {
                        Value(unsafe { *args_ptr })
                    } else {
                        Value::UNDEFINED
                    };
                    let arg1 = if argc > 1 && !args_ptr.is_null() {
                        Value(unsafe { *args_ptr.add(1) })
                    } else {
                        Value::UNDEFINED
                    };
                    let r0 = vm.push_root(arg0);
                    let r1 = vm.push_root(arg1);
                    let a_atom = vm.roots.atoms.intern("a");
                    // Reading property on freshly C-allocated `{ a: 21 }` exercises debug ptr_to_raw sync.
                    let a_val = crate::object::get_prop_by_atom(vm, vm.root_at(r0), a_atom);
                    // Trigger minor GC inside the hook and reload rooted handles.
                    vm.sync_heap_from_state();
                    let _ = vm.heap.collect_minor(&mut vm.roots);
                    vm.sync_state_from_heap();
                    let cb = vm.root_at(r1);
                    let out = vm.call_value(cb, Value::UNDEFINED, &[a_val]);
                    vm.pop_roots(r0);
                    out
                }
                6 => {
                    vm.heap.remembered_overflow = true;
                    Ok(Value::from_f64(777.0))
                }
                _ => Ok(Value::UNDEFINED),
            };
            vm.settle_fast_ext_call(depth, res)
        }

        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;
        let mod_id = register_external_native(&mut vm, slow_ext);
        let other_mod_id = register_external_native(&mut vm, other_mod_ext);
        assert_ne!(mod_id, other_mod_id);
        for (name, mid, op, len, is_method) in [
            ("extFast", mod_id, 1u16, 1u16, false),
            ("extBail", mod_id, 2u16, 2u16, false),
            ("extThrow", mod_id, 3u16, 0u16, false),
            ("extOom", mod_id, 4u16, 0u16, false),
            ("extGcReenter", mod_id, 5u16, 2u16, false),
            ("extOverflow", mod_id, 6u16, 0u16, false),
            ("extMethod", mod_id, 1u16, 3u16, true),
            ("otherModFn", other_mod_id, 1u16, 1u16, false),
        ] {
            let fn_ptr = if is_method {
                alloc_external_native_method_with_length(&mut vm, name, mid, op, len).unwrap()
            } else {
                alloc_external_native_fn_with_length(&mut vm, name, mid, op, len).unwrap()
            };
            let r = vm.push_root(Value::from_object(fn_ptr));
            let atom = vm.roots.atoms.intern(name);
            let global = vm.roots.intrinsics.global_obj;
            let v = vm.root_at(r);
            crate::object::put_own_prop_unchecked(&mut vm, global, atom, v).unwrap();
            vm.pop_roots(r);
        }
        let tmpl = vm.capture_realm_template().unwrap();

        let counters = Box::new(HookCounters {
            fast_calls: AtomicUsize::new(0),
            expected_mod_id: mod_id,
        });
        let counters_ptr = &*counters as *const HookCounters as *mut core::ffi::c_void;
        unsafe { vm.set_fast_ext_call(mod_id, Some(fast_ext), counters_ptr) };
        SLOW_CALLS.store(0, Ordering::Relaxed);
        OTHER_MOD_CALLS.store(0, Ordering::Relaxed);

        // 1. Direct fast hit, bailout, caught throw, dual-mod_id isolation, method .length & non-ctor,
        //    fresh C-allocated `{ a: 21 }` read + GC + JS re-entry, and microtask invocation.
        let ibc = compile_source(
            "let caught = '', ctorErr = false, mtRes = 0;
             try { extThrow(); } catch (e) { caught = e.message; }
             try { new extMethod(); } catch (e) { ctorErr = e instanceof TypeError; }
             const reenter = extGcReenter({ a: 21 }, (v) => v * 2);
             Promise.resolve().then(() => { mtRes = extFast(8); });
             [extFast(5), extBail(5), otherModFn(5), extMethod(5), caught, ctorErr,
              extFast.length, extBail.length, extMethod.length, reenter].join('|');",
            &CompileOptions::default(),
        )
        .unwrap();
        let out = vm.run_module(ibc).unwrap();
        assert_eq!(vm.format_value(out), "105|15|505|105|fast_boom|true|1|2|3|42");
        assert_eq!(OTHER_MOD_CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(SLOW_CALLS.load(Ordering::Relaxed), 1); // only extBail
        assert_eq!(counters.fast_calls.load(Ordering::Relaxed), 5);

        // 2. Uncaught throw from fast hook surfaces as VmError::Thrown.
        let ibc_throw = compile_source("extThrow();", &CompileOptions::default()).unwrap();
        let err = vm.run_module(ibc_throw).unwrap_err();
        assert!(matches!(err, VmError::Thrown(ref m) if m.contains("fast_boom")), "got {err:?}");

        // 3. Plain calls inside constructors (`new C`, `super()`, `Reflect.construct`) keep using
        //    the fast hook, while `new extFast(3)` still enters the slow construct path.
        let before_f = counters.fast_calls.load(Ordering::Relaxed);
        let before_s = SLOW_CALLS.load(Ordering::Relaxed);
        let ibc_ctor = compile_source(
            "class Base { constructor() { this.b = extFast(1); } }
             class Sub extends Base { constructor() { super(); this.s = extFast(2); } }
             const sub = new Sub();
             const refc = Reflect.construct(Base, []);
             const extInst = new extFast(3);
             [sub.b, sub.s, refc.b, extInst.v, extFast(4)].join('|');",
            &CompileOptions::default(),
        )
        .unwrap();
        let out_ctor = vm.run_module(ibc_ctor).unwrap();
        assert_eq!(vm.format_value(out_ctor), "101|102|101|23|104");
        assert_eq!(counters.fast_calls.load(Ordering::Relaxed) - before_f, 4);
        assert_eq!(SLOW_CALLS.load(Ordering::Relaxed) - before_s, 1); // only `new extFast(3)`

        // 4. Guard fallbacks: fuel, deadline, preempt, interrupt, profiler, call_observer,
        //    gc_stress, slow_stats.detail, remembered_overflow (plus mid-turn major-GC re-enable),
        //    and heap/atom OOM.
        let run_once = |vm: &mut Vm, counters: &HookCounters| -> (String, usize, usize) {
            let before_f = counters.fast_calls.load(Ordering::Relaxed);
            let before_s = SLOW_CALLS.load(Ordering::Relaxed);
            let ibc = compile_source("extFast(7);", &CompileOptions::default()).unwrap();
            let val = vm.run_module(ibc).unwrap();
            (
                vm.format_value(val),
                counters.fast_calls.load(Ordering::Relaxed) - before_f,
                SLOW_CALLS.load(Ordering::Relaxed) - before_s,
            )
        };

        vm.set_fuel_budget(100_000);
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.set_fuel_budget(u64::MAX);
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.set_deadline(Some(Instant::now() + Duration::from_secs(60)));
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.set_deadline(None);
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.set_preempt_check(Some(Box::new(|| false)));
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.set_preempt_check(None);
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.set_interrupt_handle(Some(InterruptHandle::new()));
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.set_interrupt_handle(None);
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.set_profiler(Some(Box::new(DummyProfiler {
            #[cfg(feature = "pgo-calls")]
            calls_only_flag: false,
        })));
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        let _ = vm.take_profiler();
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        #[cfg(feature = "pgo-calls")]
        {
            vm.set_profiler(Some(Box::new(DummyProfiler {
                calls_only_flag: true,
            })));
            assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
            let _ = vm.take_profiler();
            assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));
        }

        vm.heap.gc_stress = true;
        vm.state.gc_stress = 1;
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.slow_stats.detail = true;
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));
        vm.slow_stats.detail = false;
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        // remembered_overflow inside a fast hook clamps nursery_end and latches fast_ext_guards = 1
        // mid-turn; once the escalated major GC clears remembered_overflow, after_gc_caches
        // re-enables the fast hook within the same turn.
        let before_f = counters.fast_calls.load(Ordering::Relaxed);
        let before_s = SLOW_CALLS.load(Ordering::Relaxed);
        let major_before = vm.heap.major_gcs;
        let ibc_ovf = compile_source(
            "const r0 = extOverflow();
             const r1 = extFast(3);
             globalThis.__keep = { a: 1, b: 2 };
             const r2 = extFast(4);
             [r0, r1, r2, globalThis.__keep.a].join('|');",
            &CompileOptions::default(),
        )
        .unwrap();
        let out_ovf = vm.run_module(ibc_ovf).unwrap();
        assert_eq!(vm.format_value(out_ovf), "777|13|104|1");
        assert_eq!(counters.fast_calls.load(Ordering::Relaxed) - before_f, 2); // extOverflow + r2
        assert_eq!(SLOW_CALLS.load(Ordering::Relaxed) - before_s, 1); // r1
        assert!(vm.heap.major_gcs > major_before);

        // Without a trailing allocation, nursery_end remains clamped and guard stays 1.
        let ibc_ovf_only = compile_source("extOverflow();", &CompileOptions::default()).unwrap();
        let out_ovf_only = vm.run_module(ibc_ovf_only).unwrap();
        assert_eq!(vm.format_value(out_ovf_only), "777");
        assert_eq!(vm.state.nursery_end, vm.state.nursery_ptr);
        assert_eq!(vm.state.fast_ext_guards, 1);
        vm.heap.remembered_overflow = false;
        vm.sync_state_from_heap();

        // 5. OOM latched in fast hook cannot be caught by JS try/catch and latches guard = 1.
        let ibc_oom = compile_source(
            "try { extOom(); } catch (e) { 'caught'; }",
            &CompileOptions::default(),
        )
        .unwrap();
        let oom_err = vm.run_module(ibc_oom).unwrap_err();
        assert!(matches!(oom_err, VmError::OutOfMemory), "got {oom_err:?}");
        assert_eq!(vm.state.fast_ext_guards, 1);

        // 6. Both reset_from_template and Vm::from_template clear fast_ext_fn alongside slabs;
        //    reinstalling via set_fast_ext_call restores the fast hook, and atom OOM blocks it.
        vm.reset_from_template(&tmpl).unwrap();
        assert!(vm.state.fast_ext_fn.is_none());
        assert_eq!(vm.state.fast_ext_mod_id, u32::MAX);
        assert_eq!(run_once(&mut vm, &counters), ("17".into(), 0, 1));

        unsafe { vm.set_fast_ext_call(mod_id, Some(fast_ext), counters_ptr) };
        assert_eq!(run_once(&mut vm, &counters), ("107".into(), 1, 0));

        vm.roots.atoms.oom = true;
        vm.refresh_fast_ext_guards();
        assert_eq!(vm.state.fast_ext_guards, 1);

        let mut vm2 = Vm::from_template(&tmpl, VmConfig::default()).unwrap();
        vm2.heap.gc_stress = false;
        vm2.state.gc_stress = 0;
        assert!(vm2.state.fast_ext_fn.is_none());
        let ibc2 = compile_source("extFast(7);", &CompileOptions::default()).unwrap();
        let out2 = vm2.run_module(ibc2).unwrap();
        assert_eq!(vm2.format_value(out2), "17");
    }

    #[test]
    fn ext_root_slab_gc_relocation_unregister_and_capture_rejection() {
        #[repr(C)]
        struct SlabSlot {
            val: Value,
            tag: u64,
        }

        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let tmpl = vm.capture_realm_template().unwrap();

        let mut slab_a = Box::new([
            SlabSlot { val: Value::UNDEFINED, tag: 1 },
            SlabSlot { val: Value::from_f64(42.0), tag: 2 },
            SlabSlot { val: Value::UNDEFINED, tag: 3 },
        ]);
        let mut slab_b = Box::new([SlabSlot { val: Value::UNDEFINED, tag: 4 }]);

        let s_ptr = vm.alloc_str("slab_rooted_string").unwrap();
        let r_s = vm.push_root(Value::from_string(s_ptr));
        let sb_ptr = vm.alloc_str("slab_b_string").unwrap();
        let r_sb = vm.push_root(Value::from_string(sb_ptr));
        let obj_proto = vm.roots.intrinsics.object_proto;
        let o_ptr = crate::object::alloc_object_with_proto(&mut vm, obj_proto, 4).unwrap();
        let r_o = vm.push_root(Value::from_object(o_ptr));
        let k_atom = vm.roots.atoms.intern("k");
        let v_ptr = vm.alloc_str("hello_slab").unwrap();
        let o_live = vm.root_at(r_o).as_ptr().unwrap();
        crate::object::put_own_prop_unchecked(&mut vm, o_live, k_atom, Value::from_string(v_ptr))
            .unwrap();

        slab_a[0].val = vm.root_at(r_s);
        slab_a[2].val = vm.root_at(r_o);
        slab_b[0].val = vm.root_at(r_sb);
        vm.pop_roots(r_s);

        let id_a = unsafe {
            vm.register_ext_root_slab(
                &raw mut slab_a[0].val,
                slab_a.len(),
                core::mem::size_of::<SlabSlot>(),
            )
        };
        let id_b = unsafe {
            vm.register_ext_root_slab(
                &raw mut slab_b[0].val,
                slab_b.len(),
                core::mem::size_of::<SlabSlot>(),
            )
        };
        assert_ne!(id_a, id_b);

        // Template capture and snapshot save must refuse live external root slabs and name them.
        let tmpl_err = format!("{:?}", vm.capture_realm_template().err().unwrap());
        assert!(tmpl_err.contains("external root slab"), "got {tmpl_err}");
        let snap_err = format!("{:?}", vm.save_snapshot().unwrap_err());
        assert!(snap_err.contains("external root slab"), "got {snap_err}");

        // Unregistering slab_b keeps slab_a traced across minor and major GC.
        assert!(vm.unregister_ext_root_slab(id_b));
        assert!(!vm.unregister_ext_root_slab(id_b));

        let before_s = slab_a[0].val.as_ptr().unwrap();
        let before_o = slab_a[2].val.as_ptr().unwrap();
        let was_nursery_s = vm.heap.is_nursery(before_s);
        let was_nursery_o = vm.heap.is_nursery(before_o);
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        if was_nursery_s {
            assert_ne!(slab_a[0].val.as_ptr().unwrap(), before_s);
        }
        if was_nursery_o {
            assert_ne!(slab_a[2].val.as_ptr().unwrap(), before_o);
        }

        vm.sync_heap_from_state();
        vm.heap.collect_major(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        assert_eq!(vm.format_value(slab_a[0].val), "slab_rooted_string");
        assert_eq!(slab_a[1].val, Value::from_f64(42.0));
        let got_k = crate::object::get_prop_by_atom(&mut vm, slab_a[2].val, k_atom);
        assert_eq!(vm.format_value(got_k), "hello_slab");

        // Unregistering remaining slab allows template capture and snapshot save.
        assert!(vm.unregister_ext_root_slab(id_a));
        assert!(vm.capture_realm_template().is_ok());
        assert!(vm.save_snapshot().is_ok());

        // Slab IDs stay strictly monotonic across reset_from_template: a stale pre-reset ID
        // must never unregister a slab registered after reset.
        let id_pre_reset = unsafe {
            vm.register_ext_root_slab(
                &raw mut slab_a[0].val,
                slab_a.len(),
                core::mem::size_of::<SlabSlot>(),
            )
        };
        assert_eq!(vm.roots.ext_root_slabs.len(), 1);
        vm.reset_from_template(&tmpl).unwrap();
        assert!(vm.roots.ext_root_slabs.is_empty());

        let post_s = vm.alloc_str("post_reset_slab_str").unwrap();
        slab_b[0].val = Value::from_string(post_s);
        let id_post_reset = unsafe {
            vm.register_ext_root_slab(
                &raw mut slab_b[0].val,
                slab_b.len(),
                core::mem::size_of::<SlabSlot>(),
            )
        };
        assert!(id_post_reset > id_pre_reset);
        assert!(
            !vm.unregister_ext_root_slab(id_pre_reset),
            "stale pre-reset slab ID must not remove post-reset slab"
        );
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.heap.collect_major(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        assert_eq!(vm.format_value(slab_b[0].val), "post_reset_slab_str");
        vm.clear_ext_root_slabs();
    }

    #[test]
    fn rust_microtasks_len_and_oom_ptrs_stay_in_sync() {
        static MID_DRAIN_CHECKS: AtomicUsize = AtomicUsize::new(0);
        static SAW_NON_EMPTY_QUEUE: AtomicUsize = AtomicUsize::new(0);

        fn check_mt_len(vm: &mut Vm, _this: Value, _args: &[Value], _op: u16) -> Result<Value, Value> {
            assert_eq!(vm.roots.rust_microtasks_len as usize, vm.roots.microtasks.len());
            MID_DRAIN_CHECKS.fetch_add(1, Ordering::Relaxed);
            if vm.roots.rust_microtasks_len > 0 {
                SAW_NON_EMPTY_QUEUE.fetch_add(1, Ordering::Relaxed);
            }
            Ok(Value::from_f64(vm.roots.rust_microtasks_len as f64))
        }

        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
        assert_eq!(vm.roots.rust_microtasks_len, 0);

        let (heap_oom_p, heap_corrupt_p) = vm.heap.oom_ptrs();
        let atom_oom_p = vm.roots.atoms.oom_ptr();
        unsafe {
            assert!(!*heap_oom_p);
            assert!(!*heap_corrupt_p);
            assert!(!*atom_oom_p);
        }

        for i in 0..3 {
            vm.enqueue_microtask(MicrotaskJob {
                callback: Value::UNDEFINED,
                arg: Value::from_f64(i as f64),
                child: HeapPtr32::NULL,
                is_reject: false,
                host: false,
                is_failure_handler: false,
            })
            .unwrap();
            assert_eq!(vm.roots.rust_microtasks_len as usize, vm.roots.microtasks.len());
        }
        assert_eq!(vm.roots.rust_microtasks_len, 3);
        vm.clear_all_microtasks();
        assert_eq!(vm.roots.rust_microtasks_len, 0);
        assert!(vm.roots.microtasks.is_empty());

        // Check mid-drain sync while sibling Promise microtasks are still queued.
        let mod_id = register_external_native(&mut vm, check_mt_len);
        let f = alloc_external_native_fn(&mut vm, "checkMtLen", mod_id, 0).unwrap();
        let r = vm.push_root(Value::from_object(f));
        let a = vm.roots.atoms.intern("checkMtLen");
        let g = vm.roots.intrinsics.global_obj;
        let v = vm.root_at(r);
        crate::object::put_own_prop_unchecked(&mut vm, g, a, v).unwrap();
        vm.pop_roots(r);

        MID_DRAIN_CHECKS.store(0, Ordering::Relaxed);
        SAW_NON_EMPTY_QUEUE.store(0, Ordering::Relaxed);
        let ibc = compile_source(
            "const p = Promise.resolve(1);
             p.then(() => { checkMtLen(); });
             p.then(() => { checkMtLen(); });
             p.then(() => { checkMtLen(); });",
            &CompileOptions::default(),
        )
        .unwrap();
        vm.run_module(ibc).unwrap();
        assert_eq!(MID_DRAIN_CHECKS.load(Ordering::Relaxed), 3);
        assert!(SAW_NON_EMPTY_QUEUE.load(Ordering::Relaxed) >= 2);
        assert_eq!(vm.roots.rust_microtasks_len, 0);
        assert!(vm.roots.microtasks.is_empty());

        vm.heap.latch_oom();
        unsafe {
            assert!(*heap_oom_p);
            assert!(!*heap_corrupt_p);
        }
    }
}
