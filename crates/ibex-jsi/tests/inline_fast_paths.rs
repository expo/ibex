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
