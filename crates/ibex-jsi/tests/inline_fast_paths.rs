use ibex_jsi::error::{
    IBEX_JSI_ERR_JS, IBEX_JSI_ERR_NATIVE, IBEX_JSI_OK, IbexJsiError, IbexJsiValue,
    ibex_jsi_error_free,
};
use ibex_jsi::fast::{
    ibex_jsi_fast_has_prop_atom_raw, ibex_jsi_fast_uint8_array_create,
    ibex_jsi_fast_uint8_array_create_from_buffer_raw, ibex_jsi_runtime_fast_view,
};
use ibex_jsi::native_state::{
    ibex_jsi_fast_native_state_lookup_raw, ibex_jsi_native_state_set,
};
use ibex_jsi::objects::{ibex_jsi_object_create, ibex_jsi_object_set_prop_atom};
use ibex_jsi::values::ibex_jsi_atom_from_ascii;
use ibex_jsi::{
    ibex_jsi_runtime_clone_sink, ibex_jsi_runtime_collect_garbage, ibex_jsi_runtime_create,
    ibex_jsi_runtime_destroy, ibex_jsi_sink_free, ibex_jsi_sink_release_handle,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "C" fn count_destroy(p: *mut c_void) {
    let counter = unsafe { &*(p as *const AtomicUsize) };
    counter.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn fast_native_state_mirror_and_shape_cache_invariants() {
    let drops_a = AtomicUsize::new(0);
    let drops_b = AtomicUsize::new(0);
    let ptr_a = (&drops_a as *const AtomicUsize).cast_mut().cast::<c_void>();
    let ptr_b = (&drops_b as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let fv = ibex_jsi_runtime_fast_view(rt);
        let mut err = IbexJsiError::EMPTY;

        assert_eq!(*(*fv).fallback_native_state_count_ptr, 0);

        let mut obj_h = 0u64;
        assert_eq!(ibex_jsi_object_create(rt, &mut obj_h, &mut err), IBEX_JSI_OK);

        // 1. Plain object without NativeState caches non-dict shape with slot == u32::MAX.
        let mut out_ptr = ptr::null_mut();
        let mut cache_shape = 0u32;
        let mut cache_slot = 0u32;
        let obj_raw = (&*rt).read_handle(obj_h).unwrap().raw();
        assert!(!ibex_jsi_fast_native_state_lookup_raw(
            rt,
            obj_raw,
            &mut out_ptr,
            &mut cache_shape,
            &mut cache_slot,
        ));
        assert!(out_ptr.is_null());
        assert_ne!(cache_shape, 0);
        assert_eq!(cache_slot, u32::MAX);

        // 2. Attach NativeState, verify fast_native_states mirror and shape cache slot.
        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, ptr_a, Some(count_destroy), &mut err),
            IBEX_JSI_OK
        );
        let obj_raw2 = (&*rt).read_handle(obj_h).unwrap().raw();
        cache_shape = 0;
        cache_slot = u32::MAX;
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            obj_raw2,
            &mut out_ptr,
            &mut cache_shape,
            &mut cache_slot,
        ));
        assert_eq!(out_ptr, ptr_a);
        assert_ne!(cache_shape, 0);
        assert_ne!(cache_slot, u32::MAX);
        assert!(*(*fv).native_state_slots_len_ptr > 0);
        assert!(!(*(*fv).native_state_slots_ptr).is_null());

        // 3. Replace in-place and clear to null; verify mirror stays synchronized.
        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, ptr_b, Some(count_destroy), &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(drops_a.load(Ordering::SeqCst), 1);
        let obj_raw3 = (&*rt).read_handle(obj_h).unwrap().raw();
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            obj_raw3,
            &mut out_ptr,
            ptr::null_mut(),
            ptr::null_mut(),
        ));
        assert_eq!(out_ptr, ptr_b);

        assert_eq!(
            ibex_jsi_native_state_set(rt, obj_h, ptr::null_mut(), None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(drops_b.load(Ordering::SeqCst), 1);
        let obj_raw4 = (&*rt).read_handle(obj_h).unwrap().raw();
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            obj_raw4,
            &mut out_ptr,
            ptr::null_mut(),
            ptr::null_mut(),
        ));
        assert!(out_ptr.is_null());

        // 4. Release object and collect GC: NativeStateBox::drop clears fast mirror entry.
        ibex_jsi_sink_release_handle(sink, obj_h);
        ibex_jsi_runtime_collect_garbage(rt);
        let slots_len = *(*fv).native_state_slots_len_ptr;
        if slots_len > 0 {
            let slots = std::slice::from_raw_parts(
                (*(*fv).native_state_slots_ptr).cast::<ibex_jsi::handles::FastNativeStateEntry>(),
                slots_len,
            );
            for entry in slots {
                assert_eq!(entry.gen_tag, 0);
                assert!(entry.ptr.is_null());
            }
        }

        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

struct ReentrantFallbackCtx {
    rt: *mut ibex_jsi::handles::IbexJsiRuntime,
    target_h: u64,
    payload: *mut c_void,
    ran: AtomicUsize,
}

unsafe extern "C" fn reentrant_fallback_destroy(p: *mut c_void) {
    let ctx = unsafe { &*(p as *const ReentrantFallbackCtx) };
    ctx.ran.fetch_add(1, Ordering::SeqCst);
    let mut err = IbexJsiError::EMPTY;
    let st = unsafe {
        ibex_jsi_native_state_set(ctx.rt, ctx.target_h, ctx.payload, None, &mut err)
    };
    assert_eq!(st, IBEX_JSI_OK);
    unsafe { ibex_jsi_error_free(&mut err) };
}

unsafe extern "C" fn noop_host_fn(
    _ud: *mut c_void,
    _this_val: IbexJsiValue,
    _args: *const IbexJsiValue,
    _arg_count: usize,
    out_result: *mut IbexJsiValue,
    _out_err: *mut IbexJsiError,
) {
    unsafe { *out_result = IbexJsiValue::UNDEFINED };
}

unsafe extern "C" fn noop_ho_get(
    _ud: *mut c_void,
    _prop_name: u64,
    _prop_atom: u32,
    out_result: *mut IbexJsiValue,
    _out_err: *mut IbexJsiError,
) {
    unsafe { *out_result = IbexJsiValue::UNDEFINED };
}

unsafe extern "C" fn noop_ho_set(
    _ud: *mut c_void,
    _prop_name: u64,
    _prop_atom: u32,
    _value: IbexJsiValue,
    _out_err: *mut IbexJsiError,
) {}

unsafe extern "C" fn noop_ho_keys(
    _ud: *mut c_void,
    _list_ctx: *mut c_void,
    _push_handle: unsafe extern "C" fn(*mut c_void, u64),
    _out_err: *mut IbexJsiError,
) {}

#[test]
fn fallback_native_state_count_survives_host_sweeps_and_reentrant_destructor() {
    use ibex_jsi::host_bridge::ibex_jsi_host_function_create;
    use ibex_jsi::host_object::ibex_jsi_host_object_create;

    let marker = AtomicUsize::new(0x1234);
    let marker_ptr = (&marker as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let fv = ibex_jsi_runtime_fast_view(rt);
        let mut err = IbexJsiError::EMPTY;

        // Live HostFunction + live HostObject keep surviving counts > 0 while dead ones sweep.
        let mut fn_dead = 0u64;
        let mut fn_live = 0u64;
        let mut ho_live = 0u64;
        let mut ho_dead = 0u64;
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                0,
                0,
                ptr::null_mut(),
                Some(noop_host_fn),
                None,
                &mut fn_dead,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                0,
                0,
                ptr::null_mut(),
                Some(noop_host_fn),
                None,
                &mut fn_live,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_host_object_create(
                rt,
                ptr::null_mut(),
                Some(noop_ho_get),
                Some(noop_ho_set),
                Some(noop_ho_keys),
                None,
                &mut ho_live,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_host_object_create(
                rt,
                ptr::null_mut(),
                Some(noop_ho_get),
                Some(noop_ho_set),
                Some(noop_ho_keys),
                None,
                &mut ho_dead,
                &mut err,
            ),
            IBEX_JSI_OK
        );

        let ctx = ReentrantFallbackCtx {
            rt,
            target_h: fn_live,
            payload: marker_ptr,
            ran: AtomicUsize::new(0),
        };
        assert_eq!(
            ibex_jsi_native_state_set(
                rt,
                fn_dead,
                (&ctx as *const ReentrantFallbackCtx).cast_mut().cast::<c_void>(),
                Some(reentrant_fallback_destroy),
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(*(*fv).fallback_native_state_count_ptr, 1);

        // Release dead HostFunction + dead HostObject and collect GC.
        // The destructor re-entrantly attaches fallback native state to fn_live.
        ibex_jsi_sink_release_handle(sink, fn_dead);
        ibex_jsi_sink_release_handle(sink, ho_dead);
        ibex_jsi_runtime_collect_garbage(rt);

        assert_eq!(ctx.ran.load(Ordering::SeqCst), 1);
        assert_eq!(*(*fv).fallback_native_state_count_ptr, 1);
        let fn_live_raw = (&*rt).read_handle(fn_live).unwrap().raw();
        let mut out_ptr = ptr::null_mut();
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            fn_live_raw,
            &mut out_ptr,
            ptr::null_mut(),
            ptr::null_mut(),
        ));
        assert_eq!(out_ptr, marker_ptr);

        ibex_jsi_sink_release_handle(sink, fn_live);
        ibex_jsi_sink_release_handle(sink, ho_live);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

struct ReentrantReplaceCtx {
    rt: *mut ibex_jsi::handles::IbexJsiRuntime,
    obj_h: u64,
    expected_new_ptr: *mut c_void,
    third_ptr: *mut c_void,
    ran: AtomicUsize,
}

unsafe extern "C" fn reentrant_replace_destroy(p: *mut c_void) {
    let ctx = unsafe { &*(p as *const ReentrantReplaceCtx) };
    ctx.ran.fetch_add(1, Ordering::SeqCst);
    let obj_raw = unsafe { &*ctx.rt }.read_handle(ctx.obj_h).unwrap().raw();
    let mut observed = ptr::null_mut();
    assert!(unsafe {
        ibex_jsi_fast_native_state_lookup_raw(
            ctx.rt,
            obj_raw,
            &mut observed,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    });
    assert_eq!(observed, ctx.expected_new_ptr);
    let mut err = IbexJsiError::EMPTY;
    assert_eq!(
        unsafe { ibex_jsi_native_state_set(ctx.rt, ctx.obj_h, ctx.third_ptr, None, &mut err) },
        IBEX_JSI_OK
    );
    unsafe { ibex_jsi_error_free(&mut err) };
}

#[test]
fn native_state_inplace_replace_reentrant_destructor_plain_and_fallback() {
    use ibex_jsi::host_bridge::ibex_jsi_host_function_create;

    let tag2 = AtomicUsize::new(2);
    let tag3 = AtomicUsize::new(3);
    let ptr2 = (&tag2 as *const AtomicUsize).cast_mut().cast::<c_void>();
    let ptr3 = (&tag3 as *const AtomicUsize).cast_mut().cast::<c_void>();

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let fv = ibex_jsi_runtime_fast_view(rt);
        let mut err = IbexJsiError::EMPTY;

        // 1. Plain object in-place replacement: mirror & guard must update before old destructor runs.
        let mut plain_h = 0u64;
        assert_eq!(ibex_jsi_object_create(rt, &mut plain_h, &mut err), IBEX_JSI_OK);
        let plain_ctx = ReentrantReplaceCtx {
            rt,
            obj_h: plain_h,
            expected_new_ptr: ptr2,
            third_ptr: ptr3,
            ran: AtomicUsize::new(0),
        };
        assert_eq!(
            ibex_jsi_native_state_set(
                rt,
                plain_h,
                (&plain_ctx as *const ReentrantReplaceCtx).cast_mut().cast::<c_void>(),
                Some(reentrant_replace_destroy),
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_native_state_set(rt, plain_h, ptr2, None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(plain_ctx.ran.load(Ordering::SeqCst), 1);
        let plain_raw = (&*rt).read_handle(plain_h).unwrap().raw();
        let mut out_ptr = ptr::null_mut();
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            plain_raw,
            &mut out_ptr,
            ptr::null_mut(),
            ptr::null_mut(),
        ));
        assert_eq!(out_ptr, ptr3);
        let slots_len = *(*fv).native_state_slots_len_ptr;
        let slots = std::slice::from_raw_parts(
            (*(*fv).native_state_slots_ptr).cast::<ibex_jsi::handles::FastNativeStateEntry>(),
            slots_len,
        );
        assert!(slots.iter().any(|e| e.gen_tag != 0 && e.ptr == ptr3));

        // 2. Fallback (non-plain HostFunction) in-place replacement: RefMut released before drop.
        let mut fn_h = 0u64;
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                0,
                0,
                ptr::null_mut(),
                Some(noop_host_fn),
                None,
                &mut fn_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        let fb_ctx = ReentrantReplaceCtx {
            rt,
            obj_h: fn_h,
            expected_new_ptr: ptr2,
            third_ptr: ptr3,
            ran: AtomicUsize::new(0),
        };
        assert_eq!(
            ibex_jsi_native_state_set(
                rt,
                fn_h,
                (&fb_ctx as *const ReentrantReplaceCtx).cast_mut().cast::<c_void>(),
                Some(reentrant_replace_destroy),
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_native_state_set(rt, fn_h, ptr2, None, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(fb_ctx.ran.load(Ordering::SeqCst), 1);
        let fn_raw = (&*rt).read_handle(fn_h).unwrap().raw();
        assert!(ibex_jsi_fast_native_state_lookup_raw(
            rt,
            fn_raw,
            &mut out_ptr,
            ptr::null_mut(),
            ptr::null_mut(),
        ));
        assert_eq!(out_ptr, ptr3);

        ibex_jsi_sink_release_handle(sink, plain_h);
        ibex_jsi_sink_release_handle(sink, fn_h);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[test]
fn fast_has_prop_atom_records_hit_and_miss_ics_and_uint8_view_bounds() {
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let fv = ibex_jsi_runtime_fast_view(rt);
        let mut err = IbexJsiError::EMPTY;

        let mut obj_h = 0u64;
        assert_eq!(ibex_jsi_object_create(rt, &mut obj_h, &mut err), IBEX_JSI_OK);

        let key = b"alpha";
        let mut atom = 0u32;
        assert_eq!(
            ibex_jsi_atom_from_ascii(rt, key.as_ptr().cast(), key.len(), &mut atom, &mut err),
            IBEX_JSI_OK
        );
        assert_ne!(atom, 0);

        // 1. Missing property on plain object records miss_shape and miss_epoch.
        let mut has = true;
        let mut ic_shape = 0u32;
        let mut ic_slot = 0u32;
        let mut miss_shape = 0u32;
        let mut miss_epoch = 0u32;
        let obj_raw = (&*rt).read_handle(obj_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                obj_raw,
                atom,
                &mut has,
                &mut ic_shape,
                &mut ic_slot,
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_eq!(ic_shape, 0);
        assert_ne!(miss_shape, 0);
        assert_eq!(miss_epoch, *(*fv).proto_epoch_ptr);

        // 2. Adding property transitions shape and records hit IC.
        assert_eq!(
            ibex_jsi_object_set_prop_atom(rt, obj_h, atom, IbexJsiValue::from_number(7.0), &mut err),
            IBEX_JSI_OK
        );
        ic_shape = 0;
        ic_slot = 0;
        miss_shape = 0;
        miss_epoch = 0;
        let obj_raw2 = (&*rt).read_handle(obj_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                obj_raw2,
                atom,
                &mut has,
                &mut ic_shape,
                &mut ic_slot,
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(has);
        assert_ne!(ic_shape, 0);
        assert_eq!(miss_shape, 0);

        // 3. Raw Uint8Array view creation from ArrayBuffer + out-of-bounds RangeError.
        let mut ta_raw = 0u64;
        assert_eq!(ibex_jsi_fast_uint8_array_create(rt, 16, &mut ta_raw, &mut err), IBEX_JSI_OK);
        let ta_ptr = ibex_value::Value(ta_raw).as_ptr().unwrap();
        let ab_ptr = {
            let vm = (&*rt).vm_ref();
            (*(vm.heap.ptr_to_raw(ta_ptr) as *const ibex_heap::TypedArrayCell)).buffer
        };
        let ab_raw = ibex_value::Value::from_object(ab_ptr).raw();
        let mut view_raw = 0u64;
        assert_eq!(
            ibex_jsi_fast_uint8_array_create_from_buffer_raw(rt, ab_raw, 4, 8, &mut view_raw, &mut err),
            IBEX_JSI_OK
        );
        assert_ne!(view_raw, 0);

        // Out-of-bounds offset/len throws JS RangeError.
        let ab_raw2 = ibex_value::Value::from_object(
            (*((&*rt).vm_ref().heap.ptr_to_raw(ibex_value::Value(view_raw).as_ptr().unwrap())
                as *const ibex_heap::TypedArrayCell))
                .buffer,
        )
        .raw();
        assert_eq!(
            ibex_jsi_fast_uint8_array_create_from_buffer_raw(
                rt,
                ab_raw2,
                12,
                8,
                &mut view_raw,
                &mut err,
            ),
            IBEX_JSI_ERR_JS
        );
        ibex_jsi_error_free(&mut err);

        // Non-ArrayBuffer returns native error.
        let obj_raw3 = (&*rt).read_handle(obj_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_uint8_array_create_from_buffer_raw(
                rt,
                obj_raw3,
                0,
                0,
                &mut view_raw,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        ibex_jsi_error_free(&mut err);

        ibex_jsi_sink_release_handle(sink, obj_h);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn fast_native_state_dict_shape_and_proxy_proto_not_cached() {
    use ibex_jsi::ibex_jsi_eval;

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        // Dictionary-shaped object must leave cache_shape == 0 so C++ never caches dict shapes.
        let src = b"(() => { const o = { a: 1, b: 2 }; delete o.a; return o; })()";
        let mut out = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(rt, src.as_ptr(), src.len(), ptr::null(), 0, &mut out, &mut err),
            IBEX_JSI_OK
        );
        let dict_h = out.data.handle;
        let dict_raw = (&*rt).read_handle(dict_h).unwrap().raw();
        let mut out_ptr = ptr::null_mut();
        let mut cache_shape = 99u32;
        let mut cache_slot = 99u32;
        assert!(!ibex_jsi_fast_native_state_lookup_raw(
            rt,
            dict_raw,
            &mut out_ptr,
            &mut cache_shape,
            &mut cache_slot,
        ));
        assert_eq!(cache_shape, 99u32);

        // Object inheriting from a Proxy must NOT populate miss_shape on has_prop miss.
        let psrc = b"Object.create(new Proxy({}, { has() { return false; } }))";
        let mut pout = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(rt, psrc.as_ptr(), psrc.len(), ptr::null(), 0, &mut pout, &mut err),
            IBEX_JSI_OK
        );
        let pobj_h = pout.data.handle;
        let pobj_raw = (&*rt).read_handle(pobj_h).unwrap().raw();
        let key = b"probe";
        let mut atom = 0u32;
        assert_eq!(
            ibex_jsi_atom_from_ascii(rt, key.as_ptr().cast(), key.len(), &mut atom, &mut err),
            IBEX_JSI_OK
        );
        let mut has = true;
        let mut miss_shape = 0u32;
        let mut miss_epoch = 0u32;
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                pobj_raw,
                atom,
                &mut has,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_eq!(miss_shape, 0);

        ibex_jsi_sink_release_handle(sink, dict_h);
        ibex_jsi_sink_release_handle(sink, pobj_h);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn miss_ic_rejects_iterators_boxed_strings_and_reentrant_proxy_and_verifies_string_cell_kinds() {
    use ibex_heap::{CellHeader, CellKind};
    use ibex_jsi::ibex_jsi_eval;
    use ibex_jsi::values::ibex_jsi_string_from_utf16;

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let sink = ibex_jsi_runtime_clone_sink(rt);
        let mut err = IbexJsiError::EMPTY;

        let eval_handle = |src: &[u8]| -> u64 {
            let mut out = IbexJsiValue::UNDEFINED;
            let mut local_err = IbexJsiError::EMPTY;
            assert_eq!(
                ibex_jsi_eval(rt, src.as_ptr(), src.len(), ptr::null(), 0, &mut out, &mut local_err),
                IBEX_JSI_OK
            );
            ibex_jsi_error_free(&mut local_err);
            out.data.handle
        };
        let intern = |name: &[u8]| -> u32 {
            let mut atom = 0u32;
            let mut local_err = IbexJsiError::EMPTY;
            assert_eq!(
                ibex_jsi_atom_from_ascii(
                    rt,
                    name.as_ptr().cast(),
                    name.len(),
                    &mut atom,
                    &mut local_err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_error_free(&mut local_err);
            atom
        };

        // 1. Shared iterator shape must never populate miss_shape.
        let iter_h = eval_handle(b"[1].values()");
        let map_only = intern(b"mapOnly");
        let mut has = true;
        let mut miss_shape = 0u32;
        let mut miss_epoch = 0u32;
        let iter_raw = (&*rt).read_handle(iter_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                iter_raw,
                map_only,
                &mut has,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_eq!(miss_shape, 0);

        // 2. Boxed String must never populate miss_shape.
        let bstr_h = eval_handle(b"new String('a')");
        let idx1 = intern(b"1");
        let bstr_raw = (&*rt).read_handle(bstr_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                bstr_raw,
                idx1,
                &mut has,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_eq!(miss_shape, 0);

        // 3. Re-entrant Proxy `has` trap that re-roots receiver to Object.prototype and adds `secret`
        //    must NOT poison miss_shape with `{ secret: 1 }`'s plain shape.
        let trap_h = eval_handle(
            b"(() => { const o = Object.create(new Proxy({}, { has() { Object.setPrototypeOf(o, Object.prototype); o.secret = 1; return false; } })); return o; })()",
        );
        let secret = intern(b"secret");
        let trap_raw = (&*rt).read_handle(trap_h).unwrap().raw();
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                trap_raw,
                secret,
                &mut has,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut miss_shape,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_eq!(miss_shape, 0);

        // 4. Same own properties with different prototypes get distinct shapes so miss IC never collides.
        let o1_h = eval_handle(b"(() => { const p1 = {}; const o = Object.create(p1); o.a = 1; return o; })()");
        let o2_h = eval_handle(b"(() => { const p2 = { inherited: 42 }; const o = Object.create(p2); o.a = 1; return o; })()");
        let inh = intern(b"inherited");
        let o1_raw = (&*rt).read_handle(o1_h).unwrap().raw();
        let o2_raw = (&*rt).read_handle(o2_h).unwrap().raw();
        let mut miss_shape_o1 = 0u32;
        assert_eq!(
            ibex_jsi_fast_has_prop_atom_raw(
                rt,
                o1_raw,
                inh,
                &mut has,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut miss_shape_o1,
                &mut miss_epoch,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(!has);
        assert_ne!(miss_shape_o1, 0);
        let o2_shape = {
            let vm = (&*rt).vm_ref();
            (*(vm.heap.ptr_to_raw(ibex_value::Value(o2_raw).as_ptr().unwrap()) as *const CellHeader)).extra
        };
        assert_ne!(miss_shape_o1, o2_shape);

        // 5. Verify StringSliceCell and StringExternalCell thresholds used by C++ tests actually allocate those kinds.
        let kind_of = |h: u64| -> Option<CellKind> {
            let v = (&*rt).read_handle(h).unwrap();
            let vm = (&*rt).vm_ref();
            (*(vm.heap.ptr_to_raw(v.as_ptr().unwrap()) as *const CellHeader)).kind()
        };
        let s_ascii_slice = eval_handle(
            b"('a'.repeat(200) + 'slice_target_0123456789_'.repeat(4) + 'b'.repeat(200)).slice(200, 280)",
        );
        let s_latin1_slice = eval_handle(b"('\\u00e9'.repeat(200)).slice(10, 90)");
        let s_wide_slice = eval_handle(b"('\\u2603'.repeat(200)).slice(10, 50)");
        let s_ext_ascii = eval_handle(b"'z'.repeat(40000)");
        let s_ext_latin1 = eval_handle(b"'\\u00e9'.repeat(20000)");
        let wide_units = vec![0x2603u16; 10_000];
        let mut s_ext_wide = 0u64;
        assert_eq!(
            ibex_jsi_string_from_utf16(
                rt,
                wide_units.as_ptr(),
                wide_units.len(),
                &mut s_ext_wide,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(kind_of(s_ascii_slice), Some(CellKind::StringSlice));
        assert_eq!(kind_of(s_latin1_slice), Some(CellKind::StringSlice));
        assert_eq!(kind_of(s_wide_slice), Some(CellKind::StringSlice));
        assert_eq!(kind_of(s_ext_ascii), Some(CellKind::StringExternal));
        assert_eq!(kind_of(s_ext_latin1), Some(CellKind::StringExternal));
        assert_eq!(kind_of(s_ext_wide), Some(CellKind::StringExternal));

        for h in [
            iter_h,
            bstr_h,
            trap_h,
            o1_h,
            o2_h,
            s_ascii_slice,
            s_latin1_slice,
            s_wide_slice,
            s_ext_ascii,
            s_ext_latin1,
            s_ext_wide,
        ] {
            ibex_jsi_sink_release_handle(sink, h);
        }
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        ibex_jsi_sink_free(sink);
    }
}
