use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};
use ibex_jsi::error::{
    IBEX_JSI_ERR_JS, IBEX_JSI_ERR_NATIVE, IBEX_JSI_NUMBER, IBEX_JSI_OK, IbexJsiError, IbexJsiValue,
    ibex_jsi_error_free,
};
use ibex_jsi::handles::IbexJsiHandle;
use ibex_jsi::host_bridge::{
    IbexJsiHandlePushFn, ibex_jsi_host_function_create, ibex_jsi_host_object_create,
    ibex_jsi_object_get_host_data, ibex_jsi_object_is_host,
};
use ibex_jsi::objects::{
    ibex_jsi_array_buffer_create_mutable, ibex_jsi_native_state_get, ibex_jsi_native_state_has,
    ibex_jsi_native_state_set, ibex_jsi_object_create,
};
use ibex_jsi::values::ibex_jsi_propname_from_ascii;
use ibex_jsi::{
    ibex_jsi_eval, ibex_jsi_eval_prepared, ibex_jsi_prepare, ibex_jsi_prepared_free,
    ibex_jsi_release_handles_batch, ibex_jsi_runtime_clone_sink, ibex_jsi_runtime_collect_garbage,
    ibex_jsi_runtime_create, ibex_jsi_runtime_destroy, ibex_jsi_sink_free,
    ibex_jsi_sink_release_handle,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "C" fn noop_fn(
    _user: *mut c_void,
    _this: IbexJsiValue,
    _args: *const IbexJsiValue,
    _count: usize,
    out: *mut IbexJsiValue,
    _err: *mut IbexJsiError,
) {
    unsafe { *out = IbexJsiValue::UNDEFINED };
}

unsafe extern "C" fn ho_get_42(
    _user: *mut c_void,
    _prop: IbexJsiHandle,
    _prop_atom: u32,
    out: *mut IbexJsiValue,
    _err: *mut IbexJsiError,
) {
    unsafe { *out = IbexJsiValue::from_number(42.0) };
}

unsafe extern "C" fn ho_set_noop(
    _user: *mut c_void,
    _prop: IbexJsiHandle,
    _prop_atom: u32,
    _val: IbexJsiValue,
    _err: *mut IbexJsiError,
) {
}

unsafe extern "C" fn ho_keys_noop(
    _user: *mut c_void,
    _ctx: *mut c_void,
    _push: IbexJsiHandlePushFn,
    _err: *mut IbexJsiError,
) {
}

unsafe extern "C" fn count_destroy(p: *mut c_void) {
    let counter = unsafe { &*(p as *const AtomicUsize) };
    counter.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn host_objects_exceed_4096_released_and_live() {
    let drops = AtomicUsize::new(0);
    let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        assert!(!rt.is_null());
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // 1. 12,000 short-lived HostObjects released immediately via sink (well past 4,096).
        const RELEASED_COUNT: usize = 12_000;
        for i in 0..RELEASED_COUNT {
            let mut h = 0;
            let st = ibex_jsi_host_object_create(
                rt,
                counter_ptr,
                Some(ho_get_42),
                Some(ho_set_noop),
                Some(ho_keys_noop),
                Some(count_destroy),
                &mut h,
                &mut err,
            );
            assert_eq!(st, IBEX_JSI_OK, "host_object_create failed at iteration {i}");
            ibex_jsi_sink_release_handle(sink, h);
        }
        // Geometric weak sweep must have reclaimed dead HostObjects during the loop.
        assert!(
            drops.load(Ordering::SeqCst) >= 4_096,
            "expected dead HostObjects to be reclaimed during loop, got {} drops",
            drops.load(Ordering::SeqCst)
        );
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(drops.load(Ordering::SeqCst), RELEASED_COUNT);

        // 2. 6,000 simultaneously live HostObjects (well past 4,096).
        const LIVE_COUNT: usize = 6_000;
        let mut live = Vec::with_capacity(LIVE_COUNT);
        for i in 0..LIVE_COUNT {
            let mut h = 0;
            let st = ibex_jsi_host_object_create(
                rt,
                counter_ptr,
                Some(ho_get_42),
                Some(ho_set_noop),
                Some(ho_keys_noop),
                Some(count_destroy),
                &mut h,
                &mut err,
            );
            assert_eq!(st, IBEX_JSI_OK, "live host_object_create failed at {i}");
            live.push(h);
        }
        for &h in &[live[0], live[LIVE_COUNT / 2], live[LIVE_COUNT - 1]] {
            assert!(ibex_jsi_object_is_host(rt, h));
            assert_eq!(ibex_jsi_object_get_host_data(rt, h), counter_ptr);
        }
        ibex_jsi_release_handles_batch(rt, live.as_ptr(), live.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }

    assert_eq!(drops.load(Ordering::SeqCst), 12_000 + 6_000);
}

#[test]
fn native_states_exceed_4096_released_and_live() {
    let drops = AtomicUsize::new(0);
    let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        assert!(!rt.is_null());
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // 1. 20,000 short-lived objects + NativeState released immediately via sink
        //    (exceeds the 16,384 tenured cap GC floor even under IBEX_GC_STRESS=1).
        const RELEASED_COUNT: usize = 20_000;
        for i in 0..RELEASED_COUNT {
            let mut obj_h = 0;
            assert_eq!(
                ibex_jsi_object_create(rt, &mut obj_h, &mut err),
                IBEX_JSI_OK,
                "object_create failed at {i}"
            );
            assert_eq!(
                ibex_jsi_native_state_set(rt, obj_h, counter_ptr, Some(count_destroy), &mut err),
                IBEX_JSI_OK,
                "native_state_set failed at {i}"
            );
            ibex_jsi_sink_release_handle(sink, obj_h);
        }
        assert!(
            drops.load(Ordering::SeqCst) >= 4_096,
            "expected dead NativeStates to be reclaimed during loop, got {} drops",
            drops.load(Ordering::SeqCst)
        );
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(drops.load(Ordering::SeqCst), RELEASED_COUNT);

        // 2. 6,000 simultaneously live objects with NativeState.
        const LIVE_COUNT: usize = 6_000;
        let mut live = Vec::with_capacity(LIVE_COUNT);
        for i in 0..LIVE_COUNT {
            let mut obj_h = 0;
            assert_eq!(ibex_jsi_object_create(rt, &mut obj_h, &mut err), IBEX_JSI_OK);
            assert_eq!(
                ibex_jsi_native_state_set(rt, obj_h, counter_ptr, Some(count_destroy), &mut err),
                IBEX_JSI_OK,
                "live native_state_set failed at {i}"
            );
            live.push(obj_h);
        }
        for &h in &[live[0], live[LIVE_COUNT / 2], live[LIVE_COUNT - 1]] {
            assert!(ibex_jsi_native_state_has(rt, h));
            assert_eq!(ibex_jsi_native_state_get(rt, h), counter_ptr);
        }
        // Replacing with null destroys old state while keeping hasNativeState == true (JSI spec).
        let before_null = drops.load(Ordering::SeqCst);
        assert_eq!(
            ibex_jsi_native_state_set(rt, live[0], ptr::null_mut(), None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(drops.load(Ordering::SeqCst), before_null + 1);
        assert!(ibex_jsi_native_state_has(rt, live[0]));
        assert!(ibex_jsi_native_state_get(rt, live[0]).is_null());

        ibex_jsi_release_handles_batch(rt, live.as_ptr(), live.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }

    assert_eq!(drops.load(Ordering::SeqCst), 20_000 + 6_000);
}

#[test]
fn host_functions_reclaimed_past_4096() {
    let drops = AtomicUsize::new(0);
    let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        assert!(!rt.is_null());
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;
        let mut name_h = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"f".as_ptr(), 1, &mut name_h, &mut err),
            IBEX_JSI_OK
        );

        const COUNT: usize = 10_000;
        for i in 0..COUNT {
            let mut fn_h = 0;
            let st = ibex_jsi_host_function_create(
                rt,
                name_h,
                0,
                counter_ptr,
                Some(noop_fn),
                Some(count_destroy),
                &mut fn_h,
                &mut err,
            );
            assert_eq!(st, IBEX_JSI_OK, "host_function_create failed at {i}");
            ibex_jsi_sink_release_handle(sink, fn_h);
        }
        assert!(
            drops.load(Ordering::SeqCst) >= 4_096,
            "expected HostFunctions to be reclaimed during loop, got {}",
            drops.load(Ordering::SeqCst)
        );
        ibex_jsi_sink_release_handle(sink, name_h);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }

    assert_eq!(drops.load(Ordering::SeqCst), 10_000);
}

#[test]
fn failed_creation_never_invokes_destroy_fn() {
    let drops = AtomicUsize::new(0);
    let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        assert!(!rt.is_null());
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // 1. native_state_set on invalid handle and on HostObject must NOT call destroy_fn.
        assert_eq!(
            ibex_jsi_native_state_set(rt, 0, counter_ptr, Some(count_destroy), &mut err),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        let mut ho_h = 0;
        assert_eq!(
            ibex_jsi_host_object_create(
                rt,
                ptr::null_mut(),
                Some(ho_get_42),
                Some(ho_set_noop),
                Some(ho_keys_noop),
                None,
                &mut ho_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_native_state_set(rt, ho_h, counter_ptr, Some(count_destroy), &mut err),
            IBEX_JSI_ERR_JS
        );
        if err.js_error.kind >= ibex_jsi::error::IBEX_JSI_SYMBOL {
            ibex_jsi_sink_release_handle(sink, err.js_error.data.handle);
        }
        ibex_jsi_error_free(&mut err);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        // 2. Exhaust CapTable ceiling on purpose and verify failed attach_host_data leaves
        // caller owning state_ptr (no double-free when C++ frees on error).
        (*rt).vm_mut().set_max_caps(2);
        let mut o1 = 0;
        let mut o2 = 0;
        let mut o3 = 0;
        assert_eq!(ibex_jsi_object_create(rt, &mut o1, &mut err), IBEX_JSI_OK);
        assert_eq!(ibex_jsi_object_create(rt, &mut o2, &mut err), IBEX_JSI_OK);
        assert_eq!(ibex_jsi_object_create(rt, &mut o3, &mut err), IBEX_JSI_OK);
        assert_eq!(
            ibex_jsi_native_state_set(rt, o1, ptr::null_mut(), None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_native_state_set(rt, o2, ptr::null_mut(), None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_native_state_set(rt, o3, counter_ptr, Some(count_destroy), &mut err),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "failed native_state_set must NOT invoke destroy_fn"
        );

        // 3. Invalid-arg failures for host_object_create, host_function_create, array_buffer.
        assert_eq!(
            ibex_jsi_host_object_create(
                rt,
                counter_ptr,
                None,
                Some(ho_set_noop),
                Some(ho_keys_noop),
                Some(count_destroy),
                &mut ho_h,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                0,
                0,
                counter_ptr,
                None,
                Some(count_destroy),
                &mut o1,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        let mut ab_h = 0;
        assert_eq!(
            ibex_jsi_array_buffer_create_mutable(
                rt,
                ptr::null_mut(),
                16,
                counter_ptr,
                Some(count_destroy),
                &mut ab_h,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        // 4. Poisoned heap OOM failures for host_object_create and host_function_create must
        // NEVER invoke destroy_fn (including after runtime teardown).
        (*rt).vm_mut().heap.poison();
        let mut bad_h = 0;
        assert_ne!(
            ibex_jsi_host_object_create(
                rt,
                counter_ptr,
                Some(ho_get_42),
                Some(ho_set_noop),
                Some(ho_keys_noop),
                Some(count_destroy),
                &mut bad_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        ibex_jsi_error_free(&mut err);
        assert_ne!(
            ibex_jsi_host_function_create(
                rt,
                0,
                0,
                counter_ptr,
                Some(noop_fn),
                Some(count_destroy),
                &mut bad_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        for h in [ho_h, o1, o2, o3] {
            ibex_jsi_sink_release_handle(sink, h);
        }
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }

    assert_eq!(
        drops.load(Ordering::SeqCst),
        0,
        "delayed destroy_fn fired during teardown after failed creation"
    );
}

#[test]
fn prepared_ibc_runs_repeatedly_and_across_runtimes() {
    let mut mb = ModuleBuilder::new();
    let name = mb.intern_string("main");
    let mut em = Emitter::new();
    em.emit_u8_i32(Opcode::LoadI32, 0, 99);
    em.emit_u8(Opcode::Ret, 0);
    let fid = mb.add_function(FuncBuild {
        name_str: name,
        num_regs: 2,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: em.finish(),
        handlers: vec![],
    });
    mb.set_entry(fid as u32);
    let ibc = mb.finish();

    unsafe {
        let rt1 = ibex_jsi_runtime_create(0);
        let rt2 = ibex_jsi_runtime_create(0);
        assert!(!rt1.is_null() && !rt2.is_null());
        let mut err = IbexJsiError::EMPTY;
        let mut out = IbexJsiValue::UNDEFINED;

        let prep = ibex_jsi_prepare(rt1, ibc.as_ptr(), ibc.len(), ptr::null(), 0, &mut err);
        assert!(!prep.is_null());

        for _ in 0..5 {
            assert_eq!(ibex_jsi_eval_prepared(rt1, prep, &mut out, &mut err), IBEX_JSI_OK);
            assert_eq!(out.kind, IBEX_JSI_NUMBER);
            assert_eq!(out.data.number, 99.0);
        }
        assert_eq!(ibex_jsi_eval_prepared(rt2, prep, &mut out, &mut err), IBEX_JSI_OK);
        assert_eq!(out.kind, IBEX_JSI_NUMBER);
        assert_eq!(out.data.number, 99.0);

        // Direct eval of precompiled .ibc also works without the compiler feature.
        assert_eq!(
            ibex_jsi_eval(rt1, ibc.as_ptr(), ibc.len(), ptr::null(), 0, &mut out, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(out.data.number, 99.0);

        #[cfg(not(feature = "compiler"))]
        {
            let src = b"1 + 1";
            assert_eq!(
                ibex_jsi_eval(rt1, src.as_ptr(), src.len(), ptr::null(), 0, &mut out, &mut err),
                IBEX_JSI_ERR_NATIVE
            );
            ibex_jsi_error_free(&mut err);
        }

        ibex_jsi_prepared_free(prep);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt1);
        ibex_jsi_runtime_destroy(rt2);
    }
}

#[cfg(feature = "compiler")]
unsafe fn eval_handle(
    rt: *mut ibex_jsi::handles::IbexJsiRuntime,
    src: &str,
) -> IbexJsiHandle {
    let mut out = IbexJsiValue::UNDEFINED;
    let mut err = IbexJsiError::EMPTY;
    let st = unsafe {
        ibex_jsi_eval(
            rt,
            src.as_ptr(),
            src.len(),
            ptr::null(),
            0,
            &mut out,
            &mut err,
        )
    };
    assert_eq!(st, IBEX_JSI_OK, "eval failed for: {src}");
    assert_eq!(out.kind, ibex_jsi::error::IBEX_JSI_OBJECT);
    unsafe { out.data.handle }
}

#[cfg(feature = "compiler")]
unsafe fn clear_js_err(
    sink: *mut ibex_jsi::handles::IbexJsiHandleSink,
    err: &mut IbexJsiError,
) {
    if err.js_error.kind >= ibex_jsi::error::IBEX_JSI_SYMBOL {
        unsafe { ibex_jsi_sink_release_handle(sink, err.js_error.data.handle) };
    }
    unsafe { ibex_jsi_error_free(err) };
}

#[cfg(feature = "compiler")]
#[test]
fn array_push_and_set_enforce_freeze_seal_non_extensible_and_readonly_length() {
    use ibex_jsi::objects::{
        ibex_jsi_array_get, ibex_jsi_array_push, ibex_jsi_array_set, ibex_jsi_array_size,
    };

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;
        let push_elem = [IbexJsiValue::from_number(3.0)];

        let cases = [
            ("frozen", "globalThis.__a = Object.freeze([1, 2]); globalThis.__a", false),
            ("sealed", "globalThis.__a = Object.seal([1, 2]); globalThis.__a", true),
            (
                "non-extensible",
                "globalThis.__a = Object.preventExtensions([1, 2]); globalThis.__a",
                true,
            ),
            (
                "readonly-length",
                "globalThis.__a = [1, 2]; Object.defineProperty(globalThis.__a, 'length', { writable: false }); globalThis.__a",
                true,
            ),
        ];

        for (label, expr, existing_writable) in cases {
            let arr_h = eval_handle(rt, expr);
            let mut out_len = 999usize;

            // Pushing a new element MUST throw JS TypeError and leave length == 2.
            let st = ibex_jsi_array_push(
                rt,
                arr_h,
                push_elem.as_ptr(),
                push_elem.len(),
                &mut out_len,
                &mut err,
            );
            assert_eq!(st, IBEX_JSI_ERR_JS, "{label}: push(3) should throw TypeError");
            clear_js_err(sink, &mut err);

            let mut cur_len = 0usize;
            assert_eq!(ibex_jsi_array_size(rt, arr_h, &mut cur_len, &mut err), IBEX_JSI_OK);
            assert_eq!(cur_len, 2, "{label}: length changed after rejected push");

            // Appending via array_set(arr, 2, 3) MUST also throw JS TypeError.
            let st_append =
                ibex_jsi_array_set(rt, arr_h, 2, IbexJsiValue::from_number(3.0), &mut err);
            assert_eq!(
                st_append, IBEX_JSI_ERR_JS,
                "{label}: array_set(2, 3) should throw TypeError"
            );
            clear_js_err(sink, &mut err);
            assert_eq!(ibex_jsi_array_size(rt, arr_h, &mut cur_len, &mut err), IBEX_JSI_OK);
            assert_eq!(cur_len, 2, "{label}: length changed after rejected array_set");

            // 0-arg push on readonly-length / frozen array MUST also throw (Set(O, "length", 2)).
            if label == "frozen" || label == "readonly-length" {
                let st0 = ibex_jsi_array_push(rt, arr_h, ptr::null(), 0, &mut out_len, &mut err);
                assert_eq!(
                    st0, IBEX_JSI_ERR_JS,
                    "{label}: 0-arg push() should throw on non-writable length"
                );
                clear_js_err(sink, &mut err);
            }

            // Writing an existing element (index 0): rejected on frozen, allowed otherwise.
            let st_existing =
                ibex_jsi_array_set(rt, arr_h, 0, IbexJsiValue::from_number(99.0), &mut err);
            if existing_writable {
                assert_eq!(
                    st_existing, IBEX_JSI_OK,
                    "{label}: array_set(0, 99) should succeed"
                );
                let mut got = IbexJsiValue::UNDEFINED;
                assert_eq!(ibex_jsi_array_get(rt, arr_h, 0, &mut got, &mut err), IBEX_JSI_OK);
                assert_eq!(got.data.number, 99.0);
            } else {
                assert_eq!(
                    st_existing, IBEX_JSI_ERR_JS,
                    "{label}: array_set(0, 99) should throw TypeError"
                );
                clear_js_err(sink, &mut err);
            }

            ibex_jsi_sink_release_handle(sink, arr_h);
        }

        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn native_state_rejected_on_frozen_object_preserving_existing_state() {
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // 1. Fresh frozen object rejects setNativeState without invoking destroy_fn.
        let frozen_h = eval_handle(rt, "Object.freeze({})");
        let drops = Box::into_raw(Box::new(AtomicUsize::new(0)));
        let st = ibex_jsi_native_state_set(rt, frozen_h, drops.cast(), Some(count_destroy), &mut err);
        assert_eq!(st, IBEX_JSI_ERR_JS);
        clear_js_err(sink, &mut err);
        assert_eq!((*drops).load(Ordering::SeqCst), 0);
        assert!(!ibex_jsi_native_state_has(rt, frozen_h));
        ibex_jsi_sink_release_handle(sink, frozen_h);
        drop(Box::from_raw(drops));

        // 2. Object with existing native state frozen afterward rejects replace & unset and keeps original.
        let obj_h = eval_handle(rt, "globalThis.__frozenNs = {}; globalThis.__frozenNs");
        let orig = Box::into_raw(Box::new(AtomicUsize::new(0)));
        let repl = Box::into_raw(Box::new(AtomicUsize::new(0)));
        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, orig.cast(), Some(count_destroy), &mut err),
            IBEX_JSI_OK
        );
        let freeze_ret = eval_handle(rt, "Object.freeze(globalThis.__frozenNs)");
        ibex_jsi_sink_release_handle(sink, freeze_ret);

        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, repl.cast(), Some(count_destroy), &mut err),
            IBEX_JSI_ERR_JS
        );
        clear_js_err(sink, &mut err);
        assert_eq!((*repl).load(Ordering::SeqCst), 0);
        assert_eq!(ibex_jsi_native_state_get(rt, obj_h), orig.cast());

        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, ptr::null_mut(), None, &mut err),
            IBEX_JSI_ERR_JS
        );
        clear_js_err(sink, &mut err);
        assert!(ibex_jsi_native_state_has(rt, obj_h));
        assert_eq!(ibex_jsi_native_state_get(rt, obj_h), orig.cast());

        ibex_jsi_sink_release_handle(sink, obj_h);
        drop(Box::from_raw(repl));
        ibex_jsi_runtime_destroy(rt);
        assert_eq!((*orig).load(Ordering::SeqCst), 1);
        drop(Box::from_raw(orig));
        ibex_jsi_sink_free(sink);
    }
}

#[test]
fn host_root_generation_high_bit_never_collides_with_slab_bit() {
    use ibex_jsi::handles::{SLAB_HANDLE_BIT, pack_root};

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let rt_ref = &*rt;
        let mut err = IbexJsiError::EMPTY;
        let mut obj = 0u64;
        assert_eq!(ibex_jsi_object_create(rt, &mut obj, &mut err), IBEX_JSI_OK);
        let h_idx = ((obj & 0xFFFF_FFFF) as usize) - 1;
        // Simulate a slot whose HostRootSlot::generation has wrapped into bit 31 (1 << 31).
        let root_high = {
            let vm = rt_ref.vm_mut();
            vm.roots.host_roots[h_idx].generation = 1u32 << 31;
            ibex_vm::HostRoot {
                index: h_idx as u32,
                generation: 1u32 << 31,
                turn_id: 0,
            }
        };
        let packed = pack_root(root_high);
        assert_eq!(packed & SLAB_HANDLE_BIT, 0, "packed handle must never set SLAB_HANDLE_BIT");
        assert!(rt_ref.read_handle(packed).is_some(), "read_handle must resolve generation >= 2^31");
        rt_ref.release_handle_immediate(packed);
        assert!(rt_ref.read_handle(packed).is_none(), "released handle must no longer resolve");
        ibex_jsi_runtime_destroy(rt);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn non_canonical_nan_in_packed_double_array_stays_canonical_across_map_and_sort() {
    use ibex_jsi::objects::{ibex_jsi_array_push, ibex_jsi_array_set};

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // Crafted signaling/tagged NaN payload matching an Ibex PTAG_OBJECT pointer (0xfffe...).
        let forged_nan = f64::from_bits(0xfffe_0000_0000_0008u64);
        let arr_h = eval_handle(rt, "globalThis.__nanArr = [1.5, 2.5]; globalThis.__nanArr");
        assert_eq!(
            ibex_jsi_array_set(rt, arr_h, 0, IbexJsiValue::from_number(forged_nan), &mut err),
            IBEX_JSI_OK
        );
        let push_vals = [IbexJsiValue::from_number(forged_nan)];
        let mut out_len = 0usize;
        assert_eq!(
            ibex_jsi_array_push(rt, arr_h, push_vals.as_ptr(), 1, &mut out_len, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(out_len, 3);

        let check_src = r#"
            const types = globalThis.__nanArr.map(x => typeof x + ':' + Number.isNaN(x));
            const sorted = globalThis.__nanArr.slice().sort();
            const ok = types[0] === 'number:true'
                && types[1] === 'number:false'
                && types[2] === 'number:true'
                && sorted.length === 3
                && typeof sorted[0] === 'number'
                && typeof sorted[1] === 'number'
                && typeof sorted[2] === 'number';
            if (!ok) throw new Error('unexpected types: ' + JSON.stringify(types));
            ({})
        "#;
        let ok_h = eval_handle(rt, check_src);
        ibex_jsi_sink_release_handle(sink, ok_h);
        ibex_jsi_sink_release_handle(sink, arr_h);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn fast_create_error_roots_message_across_global_getter_gc() {
    use ibex_jsi::fast::ibex_jsi_fast_string_from_utf8;
    use ibex_jsi::host_bridge::ibex_jsi_fast_create_error_raw;

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // Install a getter on globalThis.URIError that allocates heavily to force nursery GC.
        let setup = r#"
            const OrigURI = globalThis.URIError;
            Object.defineProperty(globalThis, 'URIError', {
                configurable: true,
                get() {
                    let s = '';
                    for (let i = 0; i < 500; i++) s = { x: i, y: 'alloc_' + i };
                    return OrigURI;
                }
            });
            ({})
        "#;
        let setup_h = eval_handle(rt, setup);
        ibex_jsi_sink_release_handle(sink, setup_h);

        let msg = b"uri_error_message_survives_gc";
        let mut msg_raw = 0u64;
        assert_eq!(
            ibex_jsi_fast_string_from_utf8(rt, msg.as_ptr(), msg.len(), &mut msg_raw, &mut err),
            IBEX_JSI_OK
        );
        let mut out_raw = 0u64;
        assert_eq!(
            ibex_jsi_fast_create_error_raw(rt, 6, msg_raw, &mut out_raw, &mut err),
            IBEX_JSI_OK
        );
        // Pin out_raw and check its message property matches verbatim.
        let err_h = (&*rt).pin_value(ibex_value::Value(out_raw));
        let mut prop_h = 0u64;
        let name = b"message";
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, name.as_ptr().cast(), name.len(), &mut prop_h, &mut err),
            IBEX_JSI_OK
        );
        let mut got = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi::objects::ibex_jsi_object_get_prop(rt, err_h, prop_h, &mut got, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(got.kind, ibex_jsi::error::IBEX_JSI_STRING);
        let got_bytes = ibex_jsi::values::ibex_jsi_string_utf8(rt, got.data.handle);
        let slice = std::slice::from_raw_parts(got_bytes.data, got_bytes.len);
        assert_eq!(slice, msg);
        ibex_jsi::error::ibex_jsi_bytes_free(got_bytes);

        ibex_jsi_sink_release_handle(sink, got.data.handle);
        ibex_jsi_sink_release_handle(sink, prop_h);
        ibex_jsi_sink_release_handle(sink, err_h);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn fallback_native_state_lookup_and_replace_on_non_plain_objects() {
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        let drops = AtomicUsize::new(0);
        let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

        let mut fns = Vec::new();
        for i in 0..64 {
            let h = eval_handle(rt, &format!("(function f{i}() {{ return {i}; }})"));
            assert!(!ibex_jsi_native_state_has(rt, h));
            assert_eq!(
                ibex_jsi_native_state_set(rt, h, counter_ptr, Some(count_destroy), &mut err),
                IBEX_JSI_OK
            );
            assert!(ibex_jsi_native_state_has(rt, h));
            assert_eq!(ibex_jsi_native_state_get(rt, h), counter_ptr);
            fns.push(h);
        }

        // Force a major GC to move cells and exercise lazy index rebuild.
        ibex_jsi_runtime_collect_garbage(rt);
        for &h in &fns {
            assert!(ibex_jsi_native_state_has(rt, h));
            assert_eq!(ibex_jsi_native_state_get(rt, h), counter_ptr);
        }

        // Plain object miss returns false immediately without hitting fallback entries.
        let mut plain_h = 0u64;
        assert_eq!(ibex_jsi_object_create(rt, &mut plain_h, &mut err), IBEX_JSI_OK);
        assert!(!ibex_jsi_native_state_has(rt, plain_h));
        assert!(ibex_jsi_native_state_get(rt, plain_h).is_null());
        ibex_jsi_sink_release_handle(sink, plain_h);

        for h in fns {
            ibex_jsi_sink_release_handle(sink, h);
        }
        ibex_jsi_runtime_destroy(rt);
        assert_eq!(drops.load(Ordering::SeqCst), 64);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn endless_native_recursion_throws_range_error_on_small_and_large_stacks() {
    use ibex_jsi::error::{
        IBEX_JSI_BORROWED_FLAG, IBEX_JSI_OBJECT, IBEX_JSI_STRING, ibex_jsi_bytes_free,
    };
    use ibex_jsi::handles::IbexJsiRuntime;
    use ibex_jsi::host_bridge::ibex_jsi_function_call;
    use ibex_jsi::ibex_jsi_global;
    use ibex_jsi::objects::ibex_jsi_object_set_prop;
    use ibex_jsi::values::ibex_jsi_string_utf8;

    // React Native iOS JS threads use 1 MiB; debug frames are several times larger.
    const SMALL_STACK: usize = if cfg!(debug_assertions) {
        4 << 20
    } else {
        1 << 20
    };

    unsafe extern "C" fn host_call_arg(
        user_data: *mut c_void,
        _this: IbexJsiValue,
        args: *const IbexJsiValue,
        argc: usize,
        out_res: *mut IbexJsiValue,
        out_err: *mut IbexJsiError,
    ) {
        let rt = user_data.cast::<IbexJsiRuntime>();
        let arg0 = if argc > 0 && !args.is_null() {
            unsafe { *args }
        } else {
            IbexJsiValue::UNDEFINED
        };
        let is_borrowed = (arg0.kind & IBEX_JSI_BORROWED_FLAG) != 0;
        let base_kind = arg0.kind & !IBEX_JSI_BORROWED_FLAG;
        let fn_h = if base_kind == IBEX_JSI_OBJECT {
            unsafe { arg0.data.handle }
        } else {
            0
        };
        let mut call_err = IbexJsiError::EMPTY;
        let mut ret = IbexJsiValue::UNDEFINED;
        let st = unsafe {
            ibex_jsi_function_call(rt, fn_h, IbexJsiValue::UNDEFINED, &arg0, 1, &mut ret, &mut call_err)
        };
        if fn_h != 0 && !is_borrowed {
            let sink = unsafe { ibex_jsi_runtime_clone_sink(rt) };
            unsafe { ibex_jsi_sink_release_handle(sink, fn_h) };
            unsafe { ibex_jsi_sink_free(sink) };
        }
        if st != IBEX_JSI_OK {
            unsafe { *out_err = call_err };
        } else {
            unsafe { *out_res = ret };
        }
    }

    struct SendRt(*mut IbexJsiRuntime);
    unsafe impl Send for SendRt {}

    for stack in [SMALL_STACK, 16 << 20] {
        // Create runtime on caller thread and run JS on a dedicated thread, as React Native does.
        let rt = unsafe { ibex_jsi_runtime_create(0) };
        let send_rt = SendRt(rt);
        let result = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || unsafe {
                let rt = { send_rt }.0;
                let sink = ibex_jsi_runtime_clone_sink(rt);
                let mut err = IbexJsiError::EMPTY;
                let mut fn_h = 0u64;
                let name = b"hostCall";
                let mut name_h = 0u64;
                assert_eq!(
                    ibex_jsi_propname_from_ascii(
                        rt,
                        name.as_ptr().cast(),
                        name.len(),
                        &mut name_h,
                        &mut err,
                    ),
                    IBEX_JSI_OK
                );
                assert_ne!(name_h, 0);
                assert_eq!(
                    ibex_jsi_host_function_create(
                        rt,
                        name_h,
                        1,
                        rt.cast(),
                        Some(host_call_arg),
                        None,
                        &mut fn_h,
                        &mut err,
                    ),
                    IBEX_JSI_OK
                );
                let global_h = ibex_jsi_global(rt);
                assert_eq!(
                    ibex_jsi_object_set_prop(
                        rt,
                        global_h,
                        name_h,
                        IbexJsiValue::from_handle(IBEX_JSI_OBJECT, fn_h),
                        &mut err,
                    ),
                    IBEX_JSI_OK
                );
                ibex_jsi_sink_release_handle(sink, name_h);
                ibex_jsi_sink_release_handle(sink, fn_h);
                ibex_jsi_sink_release_handle(sink, global_h);

                let script = br#"
                    const ways = {
                        hostFn: function r() { return hostCall(r); },
                        toJSON: function r() { return JSON.stringify({ toJSON: r }); },
                        map: function r() { return [1].map(r); },
                    };
                    const bad = [];
                    for (const k in ways) {
                        for (let i = 0; i < 2; i++) {
                            let errName = "none";
                            try { ways[k](); } catch (e) { errName = e && e.name ? e.name : String(e); }
                            if (errName !== "RangeError") bad.push(k + ":" + errName);
                        }
                    }
                    if ([3, 1, 2].sort((a, b) => a - b).join(",") !== "1,2,3") bad.push("after");
                    bad.join(";") || "ok";
                "#;
                let mut out = IbexJsiValue::UNDEFINED;
                assert_eq!(
                    ibex_jsi_eval(rt, script.as_ptr(), script.len(), ptr::null(), 0, &mut out, &mut err),
                    IBEX_JSI_OK
                );
                assert_eq!(out.kind, IBEX_JSI_STRING);
                let bytes = ibex_jsi_string_utf8(rt, out.data.handle);
                let s = std::str::from_utf8(std::slice::from_raw_parts(bytes.data, bytes.len))
                    .unwrap()
                    .to_owned();
                ibex_jsi_bytes_free(bytes);
                ibex_jsi_sink_release_handle(sink, out.data.handle);
                ibex_jsi_error_free(&mut err);
                ibex_jsi_runtime_destroy(rt);
                ibex_jsi_sink_free(sink);
                s
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(result, "ok", "failed at stack size {stack}");
    }
}

#[test]
fn normal_major_gc_below_threshold_does_not_ratchet_weak_sweep_threshold() {
    let drops = AtomicUsize::new(0);
    let counter_ptr = (&drops as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // Create 2,500 short-lived HostObjects (in [threshold/2, threshold) where threshold = 4,096).
        for _ in 0..2_500 {
            let mut h = 0u64;
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    counter_ptr,
                    Some(ho_get_42),
                    Some(ho_set_noop),
                    Some(ho_keys_noop),
                    Some(count_destroy),
                    &mut h,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_sink_release_handle(sink, h);
        }

        // Trigger a normal major GC (which traces WeakRef targets strongly) followed by drain.
        // weak_sweep_threshold must stay at 4,096 instead of ratcheting to 5,000.
        (&*rt).vm_mut().collect_major().unwrap();
        (&*rt).drain_released_handles();
        assert_eq!((&*rt).weak_sweep_threshold.get(), 4_096);

        // Create 1,700 more (total 4,200 >= 4,096): geometric sweep must fire and reclaim dead entries.
        for _ in 0..1_700 {
            let mut h = 0u64;
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    counter_ptr,
                    Some(ho_get_42),
                    Some(ho_set_noop),
                    Some(ho_keys_noop),
                    Some(count_destroy),
                    &mut h,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_sink_release_handle(sink, h);
        }
        assert!(
            drops.load(Ordering::SeqCst) >= 4_000,
            "expected dead HostObjects to be swept at threshold 4,096, got {} drops",
            drops.load(Ordering::SeqCst)
        );
        assert_eq!((&*rt).weak_sweep_threshold.get(), 4_096);

        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        assert_eq!(drops.load(Ordering::SeqCst), 4_200);
        ibex_jsi_sink_free(sink);
    }
}

#[test]
fn native_stack_fallback_depth_limit_when_reserve_zero() {
    use ibex_jsi::error::{IBEX_JSI_OBJECT, IBEX_JSI_STRING, ibex_jsi_bytes_free};
    use ibex_jsi::handles::IbexJsiRuntime;
    use ibex_jsi::host_bridge::ibex_jsi_function_call;
    use ibex_jsi::objects::ibex_jsi_object_get_prop;
    use ibex_jsi::values::ibex_jsi_string_utf8;

    struct FallbackCtx {
        rt: *mut IbexJsiRuntime,
        fn_h: IbexJsiHandle,
        calls: AtomicUsize,
    }

    unsafe extern "C" fn recurse_without_reserve(
        user_data: *mut c_void,
        _this: IbexJsiValue,
        _args: *const IbexJsiValue,
        _argc: usize,
        out_res: *mut IbexJsiValue,
        out_err: *mut IbexJsiError,
    ) {
        let ctx = unsafe { &*user_data.cast::<FallbackCtx>() };
        let n = ctx.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            // Simulate an unknown/alternate stack while inside an active native frame so
            // check_native_stack takes the native_reserve == 0 fallback ceiling.
            unsafe { (*ctx.rt).vm_mut().state.native_reserve = 0 };
        }
        let mut ret = IbexJsiValue::UNDEFINED;
        let mut call_err = IbexJsiError::EMPTY;
        let st = unsafe {
            ibex_jsi_function_call(
                ctx.rt,
                ctx.fn_h,
                IbexJsiValue::UNDEFINED,
                ptr::null(),
                0,
                &mut ret,
                &mut call_err,
            )
        };
        if st != IBEX_JSI_OK {
            unsafe { *out_err = call_err };
        } else {
            unsafe { *out_res = ret };
        }
    }

    let expected_limit = if cfg!(debug_assertions) { 32 } else { 64 };
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        let mut ctx = Box::new(FallbackCtx {
            rt,
            fn_h: 0,
            calls: AtomicUsize::new(0),
        });
        let name = b"fallbackRec";
        let mut name_h = 0u64;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, name.as_ptr().cast(), name.len(), &mut name_h, &mut err),
            IBEX_JSI_OK
        );
        let mut fn_h = 0u64;
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                name_h,
                0,
                (&mut *ctx as *mut FallbackCtx).cast(),
                Some(recurse_without_reserve),
                None,
                &mut fn_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        ctx.fn_h = fn_h;

        let mut ret = IbexJsiValue::UNDEFINED;
        let st = ibex_jsi_function_call(
            rt,
            fn_h,
            IbexJsiValue::UNDEFINED,
            ptr::null(),
            0,
            &mut ret,
            &mut err,
        );
        assert_eq!(st, IBEX_JSI_ERR_JS);
        assert_eq!(ctx.calls.load(Ordering::SeqCst), expected_limit);
        assert_eq!(err.js_error.kind, IBEX_JSI_OBJECT);

        let err_prop = b"name";
        let mut err_prop_h = 0u64;
        assert_eq!(
            ibex_jsi_propname_from_ascii(
                rt,
                err_prop.as_ptr().cast(),
                err_prop.len(),
                &mut err_prop_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        let mut err_name_val = IbexJsiValue::UNDEFINED;
        let mut prop_err = IbexJsiError::EMPTY;
        assert_eq!(
            ibex_jsi_object_get_prop(
                rt,
                err.js_error.data.handle,
                err_prop_h,
                &mut err_name_val,
                &mut prop_err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(err_name_val.kind, IBEX_JSI_STRING);
        let got = ibex_jsi_string_utf8(rt, err_name_val.data.handle);
        assert_eq!(std::slice::from_raw_parts(got.data, got.len), b"RangeError");
        ibex_jsi_bytes_free(got);

        ibex_jsi_sink_release_handle(sink, err_name_val.data.handle);
        ibex_jsi_sink_release_handle(sink, err_prop_h);
        ibex_jsi_sink_release_handle(sink, name_h);
        ibex_jsi_sink_release_handle(sink, fn_h);
        ibex_jsi_error_free(&mut prop_err);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn zero_copy_eval_buffer_partial_chunk_throw_and_invalid_args() {
    use ibex_jsi::{ibex_jsi_eval_buffer, ibex_jsi_prepare_buffer};

    struct BufCtx {
        data: Box<[u8]>,
        drops: *const AtomicUsize,
    }
    unsafe extern "C" fn drop_buf(ctx: *mut c_void) {
        let b = unsafe { Box::from_raw(ctx.cast::<BufCtx>()) };
        unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
    }

    let opts = ibex_compile::CompileOptions::classic_script();
    let chunk0 = ibex_compile::compile_source("globalThis.__partialChunk0 = 123;", &opts).unwrap();
    let chunk1 = ibex_compile::compile_source("throw new Error('chunk1-boom');", &opts).unwrap();
    let ibxb_throw = ibex_bc::bundle::encode_ibxb(&[chunk0.clone(), chunk1]).unwrap();
    let chunk_ok = ibex_compile::compile_source("globalThis.__partialChunk0 + 7", &opts).unwrap();
    let ibxb_ok = ibex_bc::bundle::encode_ibxb(&[chunk0, chunk_ok]).unwrap();

    let drops_partial = AtomicUsize::new(0);
    let drops_null_data_eval = AtomicUsize::new(0);
    let drops_huge_len_eval = AtomicUsize::new(0);
    let drops_null_data_prep = AtomicUsize::new(0);
    let drops_huge_len_prep = AtomicUsize::new(0);

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let mut err = IbexJsiError::EMPTY;
        let mut out = IbexJsiValue::UNDEFINED;

        // 1. Direct eval_buffer where chunk 0 succeeds and chunk 1 throws: chunk 0's loaded
        //    module retains the external buffer until runtime teardown.
        let c_partial = Box::new(BufCtx {
            data: ibxb_throw.into_boxed_slice(),
            drops: &drops_partial as *const AtomicUsize,
        });
        let (p_partial, l_partial) = (c_partial.data.as_ptr(), c_partial.data.len());
        let st = ibex_jsi_eval_buffer(
            rt,
            p_partial,
            l_partial,
            Some(drop_buf),
            Box::into_raw(c_partial).cast(),
            ptr::null(),
            0,
            &mut out,
            &mut err,
        );
        assert_eq!(st, IBEX_JSI_ERR_JS);
        ibex_jsi_error_free(&mut err);
        assert_eq!(drops_partial.load(Ordering::SeqCst), 0);

        // Verify chunk 0 ran before chunk 1 threw.
        let check = b"globalThis.__partialChunk0";
        assert_eq!(
            ibex_jsi_eval(rt, check.as_ptr(), check.len(), ptr::null(), 0, &mut out, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_NUMBER);
        assert_eq!(out.data.number, 123.0);

        // 2. Invalid arguments (null data + non-zero len, len > isize::MAX) drop immediately.
        let c_nd_eval = Box::new(BufCtx {
            data: Box::new([]),
            drops: &drops_null_data_eval as *const AtomicUsize,
        });
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ptr::null(),
                16,
                Some(drop_buf),
                Box::into_raw(c_nd_eval).cast(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        assert_eq!(drops_null_data_eval.load(Ordering::SeqCst), 1);
        ibex_jsi_error_free(&mut err);

        let dummy = [0u8; 4];
        let c_hl_eval = Box::new(BufCtx {
            data: Box::new([]),
            drops: &drops_huge_len_eval as *const AtomicUsize,
        });
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                dummy.as_ptr(),
                (isize::MAX as usize) + 1,
                Some(drop_buf),
                Box::into_raw(c_hl_eval).cast(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        assert_eq!(drops_huge_len_eval.load(Ordering::SeqCst), 1);
        ibex_jsi_error_free(&mut err);

        let c_nd_prep = Box::new(BufCtx {
            data: Box::new([]),
            drops: &drops_null_data_prep as *const AtomicUsize,
        });
        assert!(
            ibex_jsi_prepare_buffer(
                rt,
                ptr::null(),
                16,
                Some(drop_buf),
                Box::into_raw(c_nd_prep).cast(),
                ptr::null(),
                0,
                &mut err,
            )
            .is_null()
        );
        assert_eq!(drops_null_data_prep.load(Ordering::SeqCst), 1);
        ibex_jsi_error_free(&mut err);

        let c_hl_prep = Box::new(BufCtx {
            data: Box::new([]),
            drops: &drops_huge_len_prep as *const AtomicUsize,
        });
        assert!(
            ibex_jsi_prepare_buffer(
                rt,
                dummy.as_ptr(),
                (isize::MAX as usize) + 1,
                Some(drop_buf),
                Box::into_raw(c_hl_prep).cast(),
                ptr::null(),
                0,
                &mut err,
            )
            .is_null()
        );
        assert_eq!(drops_huge_len_prep.load(Ordering::SeqCst), 1);
        ibex_jsi_error_free(&mut err);

        // 3. drop_fn == None copies safely on valid IBXB and rejects null/oversized args cleanly.
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ibxb_ok.as_ptr(),
                ibxb_ok.len(),
                None,
                ptr::null_mut(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_NUMBER);
        assert_eq!(out.data.number, 130.0);

        let prep_none = ibex_jsi_prepare_buffer(
            rt,
            ibxb_ok.as_ptr(),
            ibxb_ok.len(),
            None,
            ptr::null_mut(),
            ptr::null(),
            0,
            &mut err,
        );
        assert!(!prep_none.is_null());
        assert_eq!(ibex_jsi_eval_prepared(rt, prep_none, &mut out, &mut err), IBEX_JSI_OK);
        assert_eq!(out.kind, IBEX_JSI_NUMBER);
        assert_eq!(out.data.number, 130.0);
        ibex_jsi_prepared_free(prep_none);

        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ptr::null(),
                16,
                None,
                ptr::null_mut(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);
        assert!(
            ibex_jsi_prepare_buffer(
                rt,
                ptr::null(),
                16,
                None,
                ptr::null_mut(),
                ptr::null(),
                0,
                &mut err,
            )
            .is_null()
        );
        ibex_jsi_error_free(&mut err);

        ibex_jsi_runtime_destroy(rt);
    }

    assert_eq!(drops_partial.load(Ordering::SeqCst), 1);
}
