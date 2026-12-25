//! Integration tests for HostObject enumeration/existence semantics and
//! `ibex_jsi_set_external_memory_pressure` reclamation.

#[cfg(feature = "compiler")]
use ibex_jsi::error::{IBEX_JSI_BOOL, IBEX_JSI_NUMBER};
use ibex_jsi::error::{IBEX_JSI_OK, IbexJsiError, IbexJsiValue, ibex_jsi_error_free};
use ibex_jsi::handles::{IbexJsiHandle, IbexJsiRuntime};
#[cfg(feature = "compiler")]
use ibex_jsi::host_bridge::ibex_jsi_function_call;
use ibex_jsi::host_bridge::{
    IbexJsiHandlePushFn, ibex_jsi_host_function_create, ibex_jsi_host_object_create,
};
use ibex_jsi::native_state::ibex_jsi_native_state_set;
#[cfg(feature = "compiler")]
use ibex_jsi::fast::ibex_jsi_fast_uint8_array_create_from_buffer_raw;
#[cfg(feature = "compiler")]
use ibex_jsi::objects::{
    ibex_jsi_array_buffer_create_mutable, ibex_jsi_object_has_prop, ibex_jsi_object_set_prop,
};
use ibex_jsi::objects::{
    ibex_jsi_array_create, ibex_jsi_object_create, ibex_jsi_set_external_memory_pressure,
};
use ibex_jsi::values::ibex_jsi_propname_from_ascii;
#[cfg(feature = "compiler")]
use ibex_jsi::{ibex_jsi_drain_microtasks, ibex_jsi_eval, ibex_jsi_global};
use ibex_jsi::{
    ibex_jsi_release_handles_batch, ibex_jsi_runtime_collect_garbage, ibex_jsi_runtime_create,
    ibex_jsi_runtime_destroy,
};
use std::ffi::c_void;
#[cfg(feature = "compiler")]
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

struct DropCounter {
    drops: *const AtomicUsize,
}

unsafe extern "C" fn destroy_drop_counter(ptr: *mut c_void) {
    let b = unsafe { Box::from_raw(ptr.cast::<DropCounter>()) };
    unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
}

unsafe extern "C" fn noop_ho_get(
    _ud: *mut c_void,
    _prop: IbexJsiHandle,
    _atom: u32,
    out: *mut IbexJsiValue,
    _err: *mut IbexJsiError,
) {
    unsafe { *out = IbexJsiValue::UNDEFINED };
}

unsafe extern "C" fn noop_ho_set(
    _ud: *mut c_void,
    _prop: IbexJsiHandle,
    _atom: u32,
    _val: IbexJsiValue,
    _err: *mut IbexJsiError,
) {
}

unsafe extern "C" fn noop_ho_keys(
    _ud: *mut c_void,
    _ctx: *mut c_void,
    _push: IbexJsiHandlePushFn,
    _err: *mut IbexJsiError,
) {
}

unsafe extern "C" fn noop_host_fn(
    _ud: *mut c_void,
    _this: IbexJsiValue,
    _args: *const IbexJsiValue,
    _argc: usize,
    out: *mut IbexJsiValue,
    _err: *mut IbexJsiError,
) {
    unsafe { *out = IbexJsiValue::UNDEFINED };
}

#[cfg(feature = "compiler")]
#[test]
fn host_object_enumeration_and_existence_do_not_call_get() {
    struct HoCtx {
        rt: *mut IbexJsiRuntime,
        get_calls: AtomicUsize,
        key_calls: AtomicUsize,
    }

    unsafe extern "C" fn ho_get(
        ud: *mut c_void,
        _prop: IbexJsiHandle,
        _atom: u32,
        out: *mut IbexJsiValue,
        _err: *mut IbexJsiError,
    ) {
        let ctx = unsafe { &*ud.cast::<HoCtx>() };
        let n = ctx.get_calls.fetch_add(1, Ordering::SeqCst) + 1;
        unsafe { *out = IbexJsiValue::from_number(n as f64) };
    }

    unsafe extern "C" fn ho_keys(
        ud: *mut c_void,
        list_ctx: *mut c_void,
        push: IbexJsiHandlePushFn,
        err: *mut IbexJsiError,
    ) {
        let ctx = unsafe { &*ud.cast::<HoCtx>() };
        ctx.key_calls.fetch_add(1, Ordering::SeqCst);
        for name in [c"alpha", c"beta", c"gamma"] {
            let mut h = 0;
            let st = unsafe {
                ibex_jsi_propname_from_ascii(ctx.rt, name.as_ptr(), name.to_bytes().len(), &mut h, err)
            };
            if st != IBEX_JSI_OK {
                return;
            }
            unsafe { push(list_ctx, h) };
        }
    }

    unsafe extern "C" fn ho_destroy(ud: *mut c_void) {
        drop(unsafe { Box::from_raw(ud.cast::<HoCtx>()) });
    }

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let mut err = IbexJsiError::EMPTY;
        let ctx = Box::into_raw(Box::new(HoCtx {
            rt,
            get_calls: AtomicUsize::new(0),
            key_calls: AtomicUsize::new(0),
        }));
        let mut ho_h = 0;
        assert_eq!(
            ibex_jsi_host_object_create(
                rt,
                ctx.cast(),
                Some(ho_get),
                Some(noop_ho_set),
                Some(ho_keys),
                Some(ho_destroy),
                &mut ho_h,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        let global_h = ibex_jsi_global(rt);
        let mut k_h = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"__ho".as_ptr(), 4, &mut k_h, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(
            ibex_jsi_object_set_prop(
                rt,
                global_h,
                k_h,
                IbexJsiValue::from_handle(ibex_jsi::error::IBEX_JSI_OBJECT, ho_h),
                &mut err,
            ),
            IBEX_JSI_OK
        );

        // 1. C ABI `hasProperty` must return true without calling `HostObject::get`.
        let mut k_alpha = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"alpha".as_ptr(), 5, &mut k_alpha, &mut err),
            IBEX_JSI_OK
        );
        let mut has_out = false;
        assert_eq!(
            ibex_jsi_object_has_prop(rt, ho_h, k_alpha, &mut has_out, &mut err),
            IBEX_JSI_OK
        );
        assert!(has_out);
        assert_eq!((*ctx).get_calls.load(Ordering::SeqCst), 0);

        // 2. JS key enumeration & existence checks must call `HostObject::get` 0 times.
        let src_enum = br#"
            const keys = Object.keys(__ho);
            const names = Object.getOwnPropertyNames(__ho);
            const forIn = [];
            for (const k in __ho) forIn.push(k);
            keys.join(',') === 'alpha,beta,gamma'
                && names.join(',') === 'alpha,beta,gamma'
                && forIn.join(',') === 'alpha,beta,gamma'
                && ('alpha' in __ho)
                && ('nonexistent' in __ho)
                && Object.hasOwn(__ho, 'alpha')
                && Object.prototype.hasOwnProperty.call(__ho, 'alpha')
                && Object.prototype.propertyIsEnumerable.call(__ho, 'alpha')
        "#;
        let mut out = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(
                rt,
                src_enum.as_ptr(),
                src_enum.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_BOOL);
        assert!(out.data.boolean);
        assert_eq!(
            (*ctx).get_calls.load(Ordering::SeqCst),
            0,
            "Object.keys, for..in, in, hasOwn, hasOwnProperty, propertyIsEnumerable must not call HostObject::get"
        );

        // 3. Value-reading operations must call `HostObject::get` exactly once per key.
        let src_reads = br#"
            const vals = Object.values(__ho);
            const ents = Object.entries(__ho);
            const assigned = Object.assign({}, __ho);
            const spread = { ...__ho };
            const { alpha, ...rest } = __ho;
            vals.length === 3 && ents.length === 3
                && typeof assigned.alpha === 'number' && typeof spread.gamma === 'number'
                && typeof alpha === 'number' && typeof rest.beta === 'number' && rest.alpha === undefined
        "#;
        assert_eq!(
            ibex_jsi_eval(
                rt,
                src_reads.as_ptr(),
                src_reads.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_BOOL);
        assert!(out.data.boolean);
        // values(3) + entries(3) + assign(3) + spread(3) + destructure(1 alpha + 2 rest) = 15.
        assert_eq!(
            (*ctx).get_calls.load(Ordering::SeqCst),
            15,
            "each value-reading operation must invoke HostObject::get once per key"
        );

        // 4. Explicit Object.getOwnPropertyDescriptor must invoke `HostObject::get` once and
        //    return `{ value, writable: true, enumerable: true, configurable: true }`.
        let before_desc = (*ctx).get_calls.load(Ordering::SeqCst);
        let src_desc = br#"
            const d = Object.getOwnPropertyDescriptor(__ho, 'alpha');
            d !== undefined && d.value === 16 && d.writable === true
                && d.enumerable === true && d.configurable === true
        "#;
        assert_eq!(
            ibex_jsi_eval(
                rt,
                src_desc.as_ptr(),
                src_desc.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_BOOL);
        assert!(out.data.boolean);
        assert_eq!((*ctx).get_calls.load(Ordering::SeqCst), before_desc + 1);

        let handles = [ho_h, global_h, k_h, k_alpha];
        ibex_jsi_release_handles_batch(rt, handles.as_ptr(), handles.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
    }
}

#[test]
fn external_memory_pressure_reclaims_few_large_host_objects_and_native_states() {
    unsafe {
        // Default heap (256 MiB) => 16 MiB external-pressure floor.
        let rt = ibex_jsi_runtime_create(0);
        let mut err = IbexJsiError::EMPTY;

        // 1. HostObjects: 8 dead objects * 4 MiB = 32 MiB (>= 16 MiB), far below 4,096 count.
        let ho_drops = AtomicUsize::new(0);
        for _ in 0..8 {
            let mut h = 0;
            let data = Box::into_raw(Box::new(DropCounter {
                drops: &ho_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    data.cast(),
                    Some(noop_ho_get),
                    Some(noop_ho_set),
                    Some(noop_ho_keys),
                    Some(destroy_drop_counter),
                    &mut h,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        assert!(
            ho_drops.load(Ordering::SeqCst) >= 4,
            "expected external pressure sweep to reclaim dead HostObjects without explicit GC, got {}",
            ho_drops.load(Ordering::SeqCst)
        );

        // 2. HostFunctions: 8 dead functions * 4 MiB = 32 MiB.
        let hf_drops = AtomicUsize::new(0);
        let mut fn_name = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"img".as_ptr(), 3, &mut fn_name, &mut err),
            IBEX_JSI_OK
        );
        for _ in 0..8 {
            let mut h = 0;
            let data = Box::into_raw(Box::new(DropCounter {
                drops: &hf_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_host_function_create(
                    rt,
                    fn_name,
                    0,
                    data.cast(),
                    Some(noop_host_fn),
                    Some(destroy_drop_counter),
                    &mut h,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        assert!(
            hf_drops.load(Ordering::SeqCst) >= 4,
            "expected external pressure sweep to reclaim dead HostFunctions, got {}",
            hf_drops.load(Ordering::SeqCst)
        );

        // 3. Plain NativeState objects (CapTable): 8 dead objects * 4 MiB = 32 MiB.
        let plain_drops = AtomicUsize::new(0);
        for _ in 0..8 {
            let mut h = 0;
            assert_eq!(ibex_jsi_object_create(rt, &mut h, &mut err), IBEX_JSI_OK);
            let data = Box::into_raw(Box::new(DropCounter {
                drops: &plain_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_native_state_set(
                    rt,
                    h,
                    data.cast(),
                    Some(destroy_drop_counter),
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        assert!(
            plain_drops.load(Ordering::SeqCst) >= 4,
            "expected external pressure sweep to reclaim dead plain NativeState objects, got {}",
            plain_drops.load(Ordering::SeqCst)
        );

        // 4. Fallback NativeState (Array): 8 dead arrays * 4 MiB = 32 MiB.
        let fb_drops = AtomicUsize::new(0);
        for _ in 0..8 {
            let mut h = 0;
            assert_eq!(ibex_jsi_array_create(rt, 0, &mut h, &mut err), IBEX_JSI_OK);
            let data = Box::into_raw(Box::new(DropCounter {
                drops: &fb_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_native_state_set(
                    rt,
                    h,
                    data.cast(),
                    Some(destroy_drop_counter),
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        assert!(
            fb_drops.load(Ordering::SeqCst) >= 4,
            "expected external pressure sweep to reclaim dead fallback NativeState objects, got {}",
            fb_drops.load(Ordering::SeqCst)
        );

        ibex_jsi_release_handles_batch(rt, &fn_name, 1);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        assert_eq!(ho_drops.load(Ordering::SeqCst), 8);
        assert_eq!(hf_drops.load(Ordering::SeqCst), 8);
        assert_eq!(plain_drops.load(Ordering::SeqCst), 8);
        assert_eq!(fb_drops.load(Ordering::SeqCst), 8);
    }
}

#[test]
fn external_memory_pressure_overwrites_and_migrates_without_double_counting() {
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let rt_ref = &*rt;
        let mut err = IbexJsiError::EMPTY;

        // 1. Overwrite semantics on an ordinary object: setting 10 MiB five times must keep
        //    total at 10 MiB (not 50 MiB), and lowering to 0 removes the record completely.
        let mut obj = 0;
        assert_eq!(ibex_jsi_object_create(rt, &mut obj, &mut err), IBEX_JSI_OK);
        for _ in 0..5 {
            ibex_jsi_set_external_memory_pressure(rt, obj, 10 * 1024 * 1024);
        }
        assert_eq!(rt_ref.total_external_bytes(), 10 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_resources.get(), 1);

        ibex_jsi_set_external_memory_pressure(rt, obj, 2 * 1024 * 1024);
        assert_eq!(rt_ref.total_external_bytes(), 2 * 1024 * 1024);

        ibex_jsi_set_external_memory_pressure(rt, obj, 0);
        assert_eq!(rt_ref.total_external_bytes(), 0);
        assert_eq!(rt_ref.live_weak_resources.get(), 0);

        // 2. Setting pressure BEFORE attaching plain NativeState migrates bytes cleanly into
        //    NativeStateBox without double-counting and decrements on GC drop.
        let drops = AtomicUsize::new(0);
        ibex_jsi_set_external_memory_pressure(rt, obj, 6 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_external_bytes.get(), 6 * 1024 * 1024);
        assert_eq!(rt_ref.live_plain_external_bytes.get(), 0);

        let data = Box::into_raw(Box::new(DropCounter {
            drops: &drops as *const AtomicUsize,
        }));
        assert_eq!(
            ibex_jsi_native_state_set(rt, obj, data.cast(), Some(destroy_drop_counter), &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(rt_ref.live_weak_external_bytes.get(), 0);
        assert_eq!(rt_ref.live_plain_external_bytes.get(), 6 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_resources.get(), 0);

        // Replacing pressure on the plain NativeStateBox overwrites (not adds).
        ibex_jsi_set_external_memory_pressure(rt, obj, 3 * 1024 * 1024);
        assert_eq!(rt_ref.live_plain_external_bytes.get(), 3 * 1024 * 1024);

        // Releasing and collecting decrements plain external bytes back to 0.
        ibex_jsi_release_handles_batch(rt, &obj, 1);
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(rt_ref.total_external_bytes(), 0);

        // 3. Setting pressure BEFORE attaching fallback NativeState (Array) migrates cleanly.
        let fb_drops = AtomicUsize::new(0);
        let mut arr = 0;
        assert_eq!(ibex_jsi_array_create(rt, 0, &mut arr, &mut err), IBEX_JSI_OK);
        ibex_jsi_set_external_memory_pressure(rt, arr, 5 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_external_bytes.get(), 5 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_resources.get(), 1);

        let fb_data = Box::into_raw(Box::new(DropCounter {
            drops: &fb_drops as *const AtomicUsize,
        }));
        assert_eq!(
            ibex_jsi_native_state_set(
                rt,
                arr,
                fb_data.cast(),
                Some(destroy_drop_counter),
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(rt_ref.live_weak_external_bytes.get(), 5 * 1024 * 1024);
        assert_eq!(rt_ref.live_weak_resources.get(), 1);
        ibex_jsi_release_handles_batch(rt, &arr, 1);
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(fb_drops.load(Ordering::SeqCst), 1);
        assert_eq!(rt_ref.total_external_bytes(), 0);

        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn external_memory_pressure_midturn_plain_reclaim_and_deferred_weak_sweep() {
    struct AllocCtx {
        rt: *mut IbexJsiRuntime,
        plain_drops: *const AtomicUsize,
        plain_drops_in_loop: *const AtomicUsize,
        ho_drops: *const AtomicUsize,
    }

    unsafe extern "C" fn alloc_plain_and_ho(
        ud: *mut c_void,
        _this: IbexJsiValue,
        args: *const IbexJsiValue,
        argc: usize,
        out: *mut IbexJsiValue,
        err: *mut IbexJsiError,
    ) {
        let ctx = unsafe { &*ud.cast::<AllocCtx>() };
        let kind = if argc > 0 && unsafe { (*args).kind == IBEX_JSI_NUMBER } {
            unsafe { (*args).data.number as i32 }
        } else {
            0
        };
        let mut h = 0;
        if kind == 0 {
            if unsafe { ibex_jsi_object_create(ctx.rt, &mut h, err) } != IBEX_JSI_OK {
                return;
            }
            let data = Box::into_raw(Box::new(DropCounter {
                drops: ctx.plain_drops,
            }));
            if unsafe {
                ibex_jsi_native_state_set(ctx.rt, h, data.cast(), Some(destroy_drop_counter), err)
            } != IBEX_JSI_OK
            {
                unsafe { destroy_drop_counter(data.cast()) };
                unsafe { ibex_jsi_release_handles_batch(ctx.rt, &h, 1) };
                return;
            }
        } else {
            let data = Box::into_raw(Box::new(DropCounter { drops: ctx.ho_drops }));
            if unsafe {
                ibex_jsi_host_object_create(
                    ctx.rt,
                    data.cast(),
                    Some(noop_ho_get),
                    Some(noop_ho_set),
                    Some(noop_ho_keys),
                    Some(destroy_drop_counter),
                    &mut h,
                    err,
                )
            } != IBEX_JSI_OK
            {
                unsafe { destroy_drop_counter(data.cast()) };
                return;
            }
        }
        unsafe { ibex_jsi_set_external_memory_pressure(ctx.rt, h, 4 * 1024 * 1024) };
        if kind == 0 {
            let seen = unsafe { (*ctx.plain_drops).load(Ordering::SeqCst) };
            unsafe { (*ctx.plain_drops_in_loop).fetch_max(seen, Ordering::SeqCst) };
        }
        unsafe { *out = IbexJsiValue::from_handle(ibex_jsi::error::IBEX_JSI_OBJECT, h) };
    }

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let mut err = IbexJsiError::EMPTY;
        let plain_drops = AtomicUsize::new(0);
        let plain_drops_in_loop = AtomicUsize::new(0);
        let ho_drops = AtomicUsize::new(0);
        let ctx = Box::new(AllocCtx {
            rt,
            plain_drops: &plain_drops as *const AtomicUsize,
            plain_drops_in_loop: &plain_drops_in_loop as *const AtomicUsize,
            ho_drops: &ho_drops as *const AtomicUsize,
        });

        let mut fn_name = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"allocNative".as_ptr(), 11, &mut fn_name, &mut err),
            IBEX_JSI_OK
        );
        let mut fn_h = 0;
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                fn_name,
                1,
                (&*ctx as *const AllocCtx).cast_mut().cast(),
                Some(alloc_plain_and_ho),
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
                fn_name,
                IbexJsiValue::from_handle(ibex_jsi::error::IBEX_JSI_OBJECT, fn_h),
                &mut err,
            ),
            IBEX_JSI_OK
        );

        // 1. Mid-turn plain NativeState objects: CapTable sweeps INSIDE the JS loop itself
        //    (while active_frames > 0) before `ibex_jsi_eval` returns.
        let plain_loop = b"for (let i = 0; i < 8; i++) allocNative(0); 1";
        let mut out = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(
                rt,
                plain_loop.as_ptr(),
                plain_loop.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(
            plain_drops_in_loop.load(Ordering::SeqCst) >= 3,
            "plain NativeState objects must reclaim mid-turn while JS loop is still running, got {}",
            plain_drops_in_loop.load(Ordering::SeqCst)
        );
        assert!(
            plain_drops.load(Ordering::SeqCst) >= 4,
            "plain NativeState objects with external pressure must reclaim during/after JS loop, got {}",
            plain_drops.load(Ordering::SeqCst)
        );

        // 1b. Mid-turn plain NativeState reclamation ALSO works inside synchronous microtask
        //     drains (`Promise.resolve().then(...)` / post-`await` continuations, where
        //     `pad0 == TURN_DRAINING_SYNC`).
        let drops_before_microtask = plain_drops.load(Ordering::SeqCst);
        plain_drops_in_loop.store(0, Ordering::SeqCst);
        let microtask_src = b"Promise.resolve().then(() => { for (let i = 0; i < 8; i++) allocNative(0); }); 1";
        assert_eq!(
            ibex_jsi_eval(
                rt,
                microtask_src.as_ptr(),
                microtask_src.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        let mut drained = false;
        assert_eq!(
            ibex_jsi_drain_microtasks(rt, -1, &mut drained, &mut err),
            IBEX_JSI_OK
        );
        assert!(
            plain_drops_in_loop.load(Ordering::SeqCst) >= drops_before_microtask + 3,
            "plain NativeState objects must reclaim inside microtask drain, before={}, in_loop={}",
            drops_before_microtask,
            plain_drops_in_loop.load(Ordering::SeqCst)
        );

        // 2. Mid-turn HostObjects: deferred while active_frames > 0, then swept automatically at
        //    the end of the eval turn without any explicit GC call.
        let ho_loop = b"for (let i = 0; i < 8; i++) allocNative(1); 1";
        assert_eq!(
            ibex_jsi_eval(
                rt,
                ho_loop.as_ptr(),
                ho_loop.len(),
                ptr::null(),
                0,
                &mut out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(
            ho_drops.load(Ordering::SeqCst),
            8,
            "deferred external-pressure sweep must reclaim dead HostObjects at turn end"
        );

        // 3. Also test turn-end sweep after `ibex_jsi_function_call` and microtask drain.
        let make_fn_src = b"(function() { for (let i = 0; i < 8; i++) allocNative(1); return 7; })";
        let mut js_fn_val = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(
                rt,
                make_fn_src.as_ptr(),
                make_fn_src.len(),
                ptr::null(),
                0,
                &mut js_fn_val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        let js_fn_h = js_fn_val.data.handle;
        let mut call_out = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_function_call(
                rt,
                js_fn_h,
                IbexJsiValue::UNDEFINED,
                ptr::null(),
                0,
                &mut call_out,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(call_out.kind, IBEX_JSI_NUMBER);
        assert_eq!(call_out.data.number, 7.0);
        let mut drained = false;
        assert_eq!(ibex_jsi_drain_microtasks(rt, -1, &mut drained, &mut err), IBEX_JSI_OK);
        assert_eq!(ho_drops.load(Ordering::SeqCst), 16);

        let handles = [js_fn_h, fn_h, global_h, fn_name];
        ibex_jsi_release_handles_batch(rt, handles.as_ptr(), handles.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        drop(ctx);
    }
}

#[test]
fn external_memory_pressure_reentrant_destructor_preserves_accounting() {
    struct ReentrantCtx {
        rt: *mut IbexJsiRuntime,
        survivor_handle: IbexJsiHandle,
        drops: *const AtomicUsize,
    }

    unsafe extern "C" fn reentrant_destroy(ptr: *mut c_void) {
        let b = unsafe { Box::from_raw(ptr.cast::<ReentrantCtx>()) };
        unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
        // Re-entrantly update pressure on a live object during sweep teardown.
        unsafe { ibex_jsi_set_external_memory_pressure(b.rt, b.survivor_handle, 2 * 1024 * 1024) };
    }

    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let rt_ref = &*rt;
        let mut err = IbexJsiError::EMPTY;
        let drops = AtomicUsize::new(0);

        let mut survivor = 0;
        assert_eq!(ibex_jsi_object_create(rt, &mut survivor, &mut err), IBEX_JSI_OK);
        ibex_jsi_set_external_memory_pressure(rt, survivor, 1024 * 1024);

        for _ in 0..8 {
            let mut h = 0;
            let data = Box::into_raw(Box::new(ReentrantCtx {
                rt,
                survivor_handle: survivor,
                drops: &drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    data.cast(),
                    Some(noop_ho_get),
                    Some(noop_ho_set),
                    Some(noop_ho_keys),
                    Some(reentrant_destroy),
                    &mut h,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }

        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(drops.load(Ordering::SeqCst), 8);
        assert_eq!(
            rt_ref.total_external_bytes(),
            2 * 1024 * 1024,
            "re-entrant pressure update in destructor must not be clobbered or double-counted"
        );

        ibex_jsi_release_handles_batch(rt, &survivor, 1);
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(rt_ref.total_external_bytes(), 0);

        // Plain NativeStateBox destructor re-entering setExternalMemoryPressure / collectGarbage
        // inside `clear_weak_refs` must not recurse or violate `&mut Vm` aliasing.
        let plain_reentrant_drops = AtomicUsize::new(0);
        let mut plain_survivor = 0;
        assert_eq!(ibex_jsi_object_create(rt, &mut plain_survivor, &mut err), IBEX_JSI_OK);
        ibex_jsi_set_external_memory_pressure(rt, plain_survivor, 1024 * 1024);

        unsafe extern "C" fn plain_reentrant_destroy(ptr: *mut c_void) {
            let b = unsafe { Box::from_raw(ptr.cast::<ReentrantCtx>()) };
            unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
            // Both calls must be ignored cleanly while `in_gc` is active.
            unsafe { ibex_jsi_set_external_memory_pressure(b.rt, b.survivor_handle, 64 * 1024 * 1024) };
            unsafe { ibex_jsi_runtime_collect_garbage(b.rt) };
        }

        for _ in 0..4 {
            let mut h = 0;
            assert_eq!(ibex_jsi_object_create(rt, &mut h, &mut err), IBEX_JSI_OK);
            let data = Box::into_raw(Box::new(ReentrantCtx {
                rt,
                survivor_handle: plain_survivor,
                drops: &plain_reentrant_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_native_state_set(rt, h, data.cast(), Some(plain_reentrant_destroy), &mut err),
                IBEX_JSI_OK
            );
            ibex_jsi_set_external_memory_pressure(rt, h, 4 * 1024 * 1024);
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(plain_reentrant_drops.load(Ordering::SeqCst), 4);
        assert_eq!(rt_ref.total_external_bytes(), 1024 * 1024);

        // Also trigger a VM allocation-driven minor/major GC (NOT started by ibex-jsi) so
        // `NativeStateBox::drop`'s own `in_gc` guard handles re-entrant pressure/GC calls safely.
        let alloc_gc_drops = AtomicUsize::new(0);
        for _ in 0..4 {
            let mut h = 0;
            assert_eq!(ibex_jsi_object_create(rt, &mut h, &mut err), IBEX_JSI_OK);
            let data = Box::into_raw(Box::new(ReentrantCtx {
                rt,
                survivor_handle: plain_survivor,
                drops: &alloc_gc_drops as *const AtomicUsize,
            }));
            assert_eq!(
                ibex_jsi_native_state_set(rt, h, data.cast(), Some(plain_reentrant_destroy), &mut err),
                IBEX_JSI_OK
            );
            ibex_jsi_release_handles_batch(rt, &h, 1);
        }
        // Allocate enough temporary nursery objects to trigger a VM-initiated minor GC (and if
        // `IBEX_GC_STRESS=1` already tenured the objects during setup, invoke `Vm::collect_major`
        // directly without going through `ibex-jsi`'s GC wrapper).
        for _ in 0..200_000 {
            let mut tmp = 0;
            if ibex_jsi_object_create(rt, &mut tmp, &mut err) != IBEX_JSI_OK {
                break;
            }
            ibex_jsi_release_handles_batch(rt, &tmp, 1);
            if alloc_gc_drops.load(Ordering::SeqCst) >= 4 {
                break;
            }
        }
        if alloc_gc_drops.load(Ordering::SeqCst) < 4 {
            assert!(rt_ref.vm_mut().collect_major().is_ok());
        }
        assert!(
            alloc_gc_drops.load(Ordering::SeqCst) >= 4,
            "expected VM-initiated GC to drop dead NativeStateBoxes"
        );
        assert_eq!(rt_ref.total_external_bytes(), 1024 * 1024);
        ibex_jsi_release_handles_batch(rt, &plain_survivor, 1);

        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
    }
}

#[test]
fn external_memory_pressure_relaxes_thresholds_and_updates_index_on_removal() {
    unsafe {
        let rt = ibex_jsi_runtime_create(0);
        let rt_ref = &*rt;
        let mut err = IbexJsiError::EMPTY;
        let floor = rt_ref.external_pressure_min_threshold;

        // 1. Live 64 MiB peak ratchets threshold to >= 64 MiB. Resetting to 0 must NOT drop
        //    the threshold immediately (avoiding per-cycle major GC thrashing on create/release
        //    loops); a subsequent normal major GC relaxes it back to floor.
        let mut live = Vec::new();
        for _ in 0..8 {
            let mut h = 0;
            assert_eq!(ibex_jsi_object_create(rt, &mut h, &mut err), IBEX_JSI_OK);
            ibex_jsi_set_external_memory_pressure(rt, h, 8 * 1024 * 1024);
            live.push(h);
        }
        assert_eq!(rt_ref.total_external_bytes(), 64 * 1024 * 1024);
        let peak_threshold = rt_ref.external_pressure_threshold.get();
        assert!(peak_threshold >= 64 * 1024 * 1024);

        // Reset in mixed order (first, middle, last) to exercise O(1) swap_remove index updates.
        for idx in [0usize, 3, 7, 1, 5, 2, 6, 4] {
            ibex_jsi_set_external_memory_pressure(rt, live[idx], 0);
        }
        assert_eq!(rt_ref.total_external_bytes(), 0);
        assert_eq!(rt_ref.live_weak_resources.get(), 0);
        assert_eq!(
            rt_ref.external_pressure_threshold.get(),
            peak_threshold,
            "pressure reset alone must not immediately drop threshold"
        );
        // Normal major GC relaxes the elevated threshold back down to floor.
        assert!(rt_ref.vm_mut().collect_major().is_ok());
        rt_ref.maybe_sweep_weak_resources(false);
        assert_eq!(rt_ref.external_pressure_threshold.get(), floor);
        assert_eq!(rt_ref.plain_midturn_threshold.get(), floor);

        // 2. Weak pressure must not inflate `plain_midturn_threshold`.
        ibex_jsi_set_external_memory_pressure(rt, live[0], 32 * 1024 * 1024);
        ibex_jsi_runtime_collect_garbage(rt);
        assert_eq!(rt_ref.external_pressure_threshold.get(), 64 * 1024 * 1024);
        assert_eq!(rt_ref.plain_midturn_threshold.get(), floor);

        // 3. A safepoint major GC updates `last_major_gc` so the next between-turn check does not
        //    misclassify it as a new normal major GC and immediately relax the threshold.
        ibex_jsi_set_external_memory_pressure(rt, live[0], 0);
        let ns_drops = AtomicUsize::new(0);
        let mut plain_big = 0;
        assert_eq!(ibex_jsi_object_create(rt, &mut plain_big, &mut err), IBEX_JSI_OK);
        let data = Box::into_raw(Box::new(DropCounter {
            drops: &ns_drops as *const AtomicUsize,
        }));
        assert_eq!(
            ibex_jsi_native_state_set(rt, plain_big, data.cast(), Some(destroy_drop_counter), &mut err),
            IBEX_JSI_OK
        );
        ibex_jsi_set_external_memory_pressure(rt, plain_big, 32 * 1024 * 1024);
        assert!(rt_ref.collect_major_safepoint_guarded());
        assert_eq!(rt_ref.last_major_gc.get(), rt_ref.vm_ref().heap.major_gcs);
        assert_eq!(rt_ref.plain_midturn_threshold.get(), 64 * 1024 * 1024);
        ibex_jsi_set_external_memory_pressure(rt, plain_big, 0);
        rt_ref.maybe_sweep_weak_resources(false);
        assert_eq!(rt_ref.plain_midturn_threshold.get(), 64 * 1024 * 1024);
        ibex_jsi_release_handles_batch(rt, &plain_big, 1);

        ibex_jsi_release_handles_batch(rt, live.as_ptr(), live.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
    }
}

#[cfg(feature = "compiler")]
#[test]
fn external_memory_pressure_on_native_array_buffers_does_not_pin_midturn() {
    struct BufOwner {
        _data: Vec<u8>,
        drops: *const AtomicUsize,
    }

    unsafe extern "C" fn destroy_buf_owner(ptr: *mut c_void) {
        let b = unsafe { Box::from_raw(ptr.cast::<BufOwner>()) };
        unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
    }

    struct AbCtx {
        rt: *mut IbexJsiRuntime,
        drops: *const AtomicUsize,
    }

    unsafe extern "C" fn alloc_pressured_ab_and_u8(
        ud: *mut c_void,
        _this: IbexJsiValue,
        _args: *const IbexJsiValue,
        _argc: usize,
        out: *mut IbexJsiValue,
        err: *mut IbexJsiError,
    ) {
        let ctx = unsafe { &*ud.cast::<AbCtx>() };
        const BUF_LEN: usize = 1024 * 1024;
        let mut backing = vec![0u8; BUF_LEN];
        let data_ptr = backing.as_mut_ptr();
        let owner = Box::into_raw(Box::new(BufOwner {
            _data: backing,
            drops: ctx.drops,
        }));
        let mut ab_h = 0;
        if unsafe {
            ibex_jsi_array_buffer_create_mutable(
                ctx.rt,
                data_ptr,
                BUF_LEN,
                owner.cast(),
                Some(destroy_buf_owner),
                &mut ab_h,
                err,
            )
        } != IBEX_JSI_OK
        {
            unsafe { destroy_buf_owner(owner.cast()) };
            return;
        }
        // Mirror expo-modules-jsi: call setExternalMemoryPressure on both ArrayBuffer and Uint8Array.
        unsafe { ibex_jsi_set_external_memory_pressure(ctx.rt, ab_h, BUF_LEN) };
        let ab_raw = unsafe { (*ctx.rt).read_handle(ab_h).unwrap().raw() };
        let mut ta_raw = 0u64;
        if unsafe {
            ibex_jsi_fast_uint8_array_create_from_buffer_raw(
                ctx.rt,
                ab_raw,
                0,
                BUF_LEN,
                &mut ta_raw,
                err,
            )
        } != IBEX_JSI_OK
        {
            unsafe { ibex_jsi_release_handles_batch(ctx.rt, &ab_h, 1) };
            return;
        }
        let ta_h = unsafe { (*ctx.rt).pin_value(ibex_value::Value(ta_raw)) };
        unsafe { ibex_jsi_set_external_memory_pressure(ctx.rt, ta_h, BUF_LEN) };
        unsafe { ibex_jsi_release_handles_batch(ctx.rt, &ab_h, 1) };
        unsafe { *out = IbexJsiValue::from_handle(ibex_jsi::error::IBEX_JSI_OBJECT, ta_h) };
    }

    unsafe {
        // 8 MiB heap limit; single JS turn allocates 16 * 1 MiB pressured native ArrayBuffers
        // + Uint8Array views (16 MiB total > 8 MiB limit). Must succeed without OOM because
        // setExternalMemoryPressure does not pin ArrayBuffer/TypedArray with a WeakRef.
        let rt = ibex_jsi_runtime_create(8 * 1024 * 1024);
        let rt_ref = &*rt;
        let mut err = IbexJsiError::EMPTY;
        let drops = AtomicUsize::new(0);
        let ctx = Box::new(AbCtx {
            rt,
            drops: &drops as *const AtomicUsize,
        });

        let mut fn_name = 0;
        assert_eq!(
            ibex_jsi_propname_from_ascii(rt, c"allocBuf".as_ptr(), 8, &mut fn_name, &mut err),
            IBEX_JSI_OK
        );
        let mut fn_h = 0;
        assert_eq!(
            ibex_jsi_host_function_create(
                rt,
                fn_name,
                0,
                (&*ctx as *const AbCtx).cast_mut().cast(),
                Some(alloc_pressured_ab_and_u8),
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
                fn_name,
                IbexJsiValue::from_handle(ibex_jsi::error::IBEX_JSI_OBJECT, fn_h),
                &mut err,
            ),
            IBEX_JSI_OK
        );

        let src = b"for (let i = 0; i < 16; i++) allocBuf(); 1";
        let mut out = IbexJsiValue::UNDEFINED;
        assert_eq!(
            ibex_jsi_eval(rt, src.as_ptr(), src.len(), ptr::null(), 0, &mut out, &mut err),
            IBEX_JSI_OK
        );
        assert_eq!(out.kind, IBEX_JSI_NUMBER);
        assert_eq!(out.data.number, 1.0);
        assert_eq!(
            rt_ref.external_pressure_records.borrow().len(),
            0,
            "ArrayBuffer/TypedArray pressure must not create standalone WeakRef records"
        );
        assert!(
            drops.load(Ordering::SeqCst) >= 8,
            "pressured native ArrayBuffers must reclaim mid-turn, got {} drops",
            drops.load(Ordering::SeqCst)
        );

        let handles = [fn_h, global_h, fn_name];
        ibex_jsi_release_handles_batch(rt, handles.as_ptr(), handles.len());
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt);
        drop(ctx);
        assert_eq!(drops.load(Ordering::SeqCst), 16);
    }
}
