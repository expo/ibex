//! Thin C ABI bridge over `ibex-vm` for React Native JSI (`facebook::jsi::Runtime`).
//!
//! Keeps `libibex_jsi.a` completely independent of React Native C++ headers and ABI so the
//! C++ `IbexRuntime` subclass can be compiled against any React Native version (0.89+) via
//! CocoaPods or SwiftPM.

#![allow(clippy::missing_safety_doc)]

pub mod error;
pub mod fast;
pub mod handles;
pub mod host_bridge;
pub mod host_object;
pub mod native_state;
pub mod objects;
pub mod values;

use crate::error::{
    IBEX_JSI_OK, IbexJsiError, IbexJsiValue, set_js_error, set_native_error, set_vm_error,
};
use crate::handles::{
    IbexJsiHandle, IbexJsiHandleSink, IbexJsiRuntime, RuntimeBackref, destroy_runtime,
};
use ibex_bc::bundle::{IBXB_MAGIC, decode_ibxb};
use ibex_bc::format::IBC_MAGIC;
use ibex_value::{HeapPtr32, Value};
use ibex_vm::modules_rt::{HeaderVerifiedModule, ModuleBytes};
use ibex_vm::vm::MicrotaskJob;
use ibex_vm::{Vm, VmConfig};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::ffi::{c_char, c_void};
use std::ptr;
use std::rc::Rc;
use std::sync::Arc;

/// Immutable pre-verified `.ibc` module(s) backing `jsi::PreparedJavaScript`.
/// Safe to execute repeatedly with zero bytecode cloning and across multiple `IbexJsiRuntime`s.
///
/// @ref LLP 0038#2-c-abi-ownership-rules -- shared immutable PreparedScript
pub struct IbexJsiPreparedScript {
    modules: Vec<ibex_vm::VerifiedModule>,
}

fn decode_ibxb_chunks(
    root: &ModuleBytes,
) -> Result<Vec<HeaderVerifiedModule>, CompileOrVerifyError> {
    let data: &[u8] = root;
    let base = data.as_ptr() as usize;
    let raw_chunks = decode_ibxb(data)
        .map_err(|e| CompileOrVerifyError::Native(format!("Invalid IBXB bundle: {e}")))?;
    let mut chunks = Vec::with_capacity(raw_chunks.len());
    for (idx, slice) in raw_chunks.into_iter().enumerate() {
        let off = (slice.as_ptr() as usize) - base;
        let chunk = root
            .slice(off..off + slice.len())
            .ok_or_else(|| CompileOrVerifyError::Native(format!("IBXB chunk {idx} out of bounds")))?;
        let hv = HeaderVerifiedModule::verify(chunk).map_err(|e| {
            CompileOrVerifyError::Native(format!("Invalid IBC chunk {idx} in IBXB bundle: {e}"))
        })?;
        chunks.push(hv);
    }
    Ok(chunks)
}

fn compile_js_source_chunks(
    data: &[u8],
    source_url: &str,
) -> Result<Vec<HeaderVerifiedModule>, CompileOrVerifyError> {
    #[cfg(feature = "compiler")]
    {
        let source = std::str::from_utf8(data).map_err(|_| {
            CompileOrVerifyError::Syntax("Invalid UTF-8 in JavaScript source".into())
        })?;
        let mut opts = ibex_compile::CompileOptions::classic_script();
        opts.limits = ibex_compile::CompileLimits::unlimited();
        if !source_url.is_empty() {
            opts.filename = source_url.to_string();
        }
        let chunks = ibex_compile::compile_script_chunks(source, &opts)
            .map_err(|e| CompileOrVerifyError::Syntax(e.to_string()))?;
        let mut verified = Vec::with_capacity(chunks.len());
        for ibc in chunks {
            let hv = HeaderVerifiedModule::verify(ModuleBytes::from(ibc))
                .map_err(|e| CompileOrVerifyError::Native(format!("Invalid compiled IBC: {e}")))?;
            verified.push(hv);
        }
        Ok(verified)
    }

    #[cfg(not(feature = "compiler"))]
    {
        let _ = (data, source_url);
        Err(CompileOrVerifyError::Native(
            "ibex-jsi built without the `compiler` feature; only precompiled .ibc/.ibxb bytecode is supported".into(),
        ))
    }
}

fn compile_or_validate_ibc_chunks(
    data: &[u8],
    source_url: &str,
) -> Result<Vec<HeaderVerifiedModule>, CompileOrVerifyError> {
    if data.len() >= IBXB_MAGIC.len() && data[..IBXB_MAGIC.len()] == IBXB_MAGIC {
        let root = ModuleBytes::from(data);
        return decode_ibxb_chunks(&root);
    }
    if data.len() >= IBC_MAGIC.len() && data[..IBC_MAGIC.len()] == IBC_MAGIC {
        let hv = HeaderVerifiedModule::verify(ModuleBytes::from(data))
            .map_err(|e| CompileOrVerifyError::Native(format!("Invalid IBC bytecode: {e}")))?;
        return Ok(vec![hv]);
    }
    compile_js_source_chunks(data, source_url)
}

fn compile_or_validate_module_bytes(
    root: ModuleBytes,
    source_url: &str,
) -> Result<Vec<HeaderVerifiedModule>, CompileOrVerifyError> {
    let data: &[u8] = &root;
    if data.len() >= IBXB_MAGIC.len() && data[..IBXB_MAGIC.len()] == IBXB_MAGIC {
        return decode_ibxb_chunks(&root);
    }
    if data.len() >= IBC_MAGIC.len() && data[..IBC_MAGIC.len()] == IBC_MAGIC {
        let hv = HeaderVerifiedModule::verify(root)
            .map_err(|e| CompileOrVerifyError::Native(format!("Invalid IBC bytecode: {e}")))?;
        return Ok(vec![hv]);
    }
    compile_js_source_chunks(data, source_url)
}

#[cfg_attr(not(feature = "compiler"), allow(dead_code))]
enum CompileOrVerifyError {
    Syntax(String),
    Native(String),
}

fn read_source_url(ptr: *const c_char, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    String::from_utf8_lossy(slice).into_owned()
}

fn value_to_utf16_units(vm: &mut Vm, val: Value) -> Result<Vec<u16>, Value> {
    if val.is_string()
        && let Some(p) = val.as_ptr()
    {
        return Ok(unsafe { ibex_vm::string::heap_string_to_utf16_units(&vm.heap, p) });
    }
    let s = ibex_vm::coerce::to_string_val(vm, val)?;
    Ok(s.encode_utf16().collect())
}

fn base64_encode(bytes: &[u8]) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize]);
        out.push(TABLE[((n >> 12) & 63) as usize]);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize]
        } else {
            b'='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize]
        } else {
            b'='
        });
    }
    out
}

fn base64_decode_whatwg(units: &[u16]) -> Result<Vec<u8>, ()> {
    let mut clean: Vec<u8> = Vec::with_capacity(units.len());
    for &u in units {
        match u {
            0x09 | 0x0A | 0x0C | 0x0D | 0x20 => continue,
            0x00..=0x7F => clean.push(u as u8),
            _ => return Err(()),
        }
    }
    if clean.len().is_multiple_of(4) {
        if clean.ends_with(b"==") {
            clean.truncate(clean.len() - 2);
        } else if clean.ends_with(b"=") {
            clean.truncate(clean.len() - 1);
        }
    }
    if clean.len() % 4 == 1 {
        return Err(());
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in clean {
        let v: u32 = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(()),
        };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn base64_global_dispatch(
    vm: &mut Vm,
    _this: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    match op_id {
        0 => {
            if args.is_empty() {
                return Err(vm.make_type_error("atob requires 1 argument"));
            }
            let units = value_to_utf16_units(vm, args[0])?;
            let bytes = base64_decode_whatwg(&units).map_err(|()| {
                vm.make_error_with_proto(
                    vm.roots.intrinsics.error_proto,
                    "InvalidCharacterError",
                    "The string to be decoded is not correctly encoded.",
                )
            })?;
            let sp = vm
                .alloc_ascii(&bytes)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        1 => {
            if args.is_empty() {
                return Err(vm.make_type_error("btoa requires 1 argument"));
            }
            let units = value_to_utf16_units(vm, args[0])?;
            let mut bytes = Vec::with_capacity(units.len());
            for u in units {
                if u > 0xFF {
                    return Err(vm.make_error_with_proto(
                        vm.roots.intrinsics.error_proto,
                        "InvalidCharacterError",
                        "The string to be encoded contains characters outside of the Latin1 range.",
                    ));
                }
                bytes.push(u as u8);
            }
            let encoded = base64_encode(&bytes);
            let sp = vm
                .alloc_ascii(&encoded)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

fn install_base64_globals(vm: &mut Vm) -> Result<(), ()> {
    let mod_id = ibex_vm::host::register_external_native(vm, base64_global_dispatch);
    for (name, op_id) in [("atob", 0u16), ("btoa", 1u16)] {
        let mut scope = vm.root_scope();
        let fn_ptr = ibex_vm::host::alloc_external_native_fn(scope.vm(), name, mod_id, op_id)
            .map_err(|_| ())?;
        let h_fn = scope.root(Value::from_object(fn_ptr));
        let atom = scope.vm().roots.atoms.intern(name);
        let global = scope.vm_ref().roots.intrinsics.global_obj;
        let fv = scope.get(h_fn);
        ibex_vm::object::put_own_prop_unchecked(scope.vm(), global, atom, fv).map_err(|_| ())?;
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_runtime_create(max_heap_bytes: usize) -> *mut IbexJsiRuntime {
    let cfg = VmConfig {
        lockdown: false,
        adaptive_nursery: false,
        // React Native bundles span multi-hundred-KiB chunks where 8x per-byte ARM64
        // direct-threading maps dirty ~6 MiB of 16 KiB pages at startup; keep mobile
        // JSI runtimes on ordinary dispatch (`LLP 0001` §3.4, `LLP 0038`).
        max_dispatch_map_bytes: 0,
        max_heap_bytes: if max_heap_bytes > 0 {
            max_heap_bytes
        } else {
            256 * 1024 * 1024
        },
        ..VmConfig::default()
    };
    #[cfg_attr(not(feature = "compiler"), allow(unused_mut))]
    let Ok(mut vm) = Vm::new(cfg) else {
        return ptr::null_mut();
    };
    // React Native attaches NativeState to many live JS objects; raise CapTable's hard cap
    // well above the sandbox default (4,096) while CapTable's geometric GC threshold still
    // reclaims unreachable entries promptly.
    // @ref LLP 0038#4-gc-reclamation-and-finalization -- high live NativeState ceiling
    vm.set_max_caps(1_048_576);
    vm.set_cap_gc_floor(16_384);
    let ext_slack = (vm.heap.max_heap_bytes / 16).min(16 * 1024 * 1024);
    vm.heap.set_external_gc_slack(ext_slack);
    // Proactively compact old gen and release retired semi-space pages on mobile/RN heaps
    // so steady-state phys_footprint (including tenured NativeState/ShadowNode payloads)
    // stays bounded without shrinking the hard OOM ceiling or firing during small commits.
    let compact_floor = (vm.heap.max_heap_bytes / 16)
        .clamp(16 * 1024 * 1024, 24 * 1024 * 1024)
        .min(vm.heap.max_heap_bytes / 2);
    vm.heap.set_old_compact_floor(compact_floor);
    let error_brand_atom = vm.roots.atoms.intern_internal("\0@error");
    let error_name_atom = vm.roots.atoms.intern_internal("Error");
    let _ = vm.get_atom_str_cell(error_name_atom);

    #[cfg(feature = "compiler")]
    {
        vm.allow_eval = true;
        vm.eval_compiler = Some(|vm, src| {
            let mut opts = ibex_compile::CompileOptions::classic_script();
            opts.limits = ibex_compile::CompileLimits::unlimited();
            let ibc = ibex_compile::compile_source(src, &opts)
                .map_err(|e| vm.make_syntax_error(&e.to_string()))?;
            vm.run_script(ibc, false, Value::UNDEFINED)
                .map_err(|err| match err {
                    ibex_vm::VmError::Thrown(msg) => {
                        let exc = vm.roots.pending_exception;
                        let thrown = if !exc.is_undefined() {
                            exc
                        } else if !vm.state.exception.is_undefined() {
                            vm.state.exception
                        } else if vm.state.status == ibex_vm::abi::DISPATCH_THROW {
                            Value::UNDEFINED
                        } else {
                            vm.make_error_with_proto(vm.roots.intrinsics.error_proto, "Error", &msg)
                        };
                        crate::error::clear_vm_exception(vm);
                        thrown
                    }
                    other => {
                        crate::error::clear_vm_exception(vm);
                        vm.make_error_with_proto(
                            vm.roots.intrinsics.error_proto,
                            "Error",
                            &other.to_string(),
                        )
                    }
                })
        });
        vm.function_compiler = Some(|_, f| {
            ibex_compile::compile_dynamic_function(f.params, f.body, f.is_async, f.generator, None)
                .map_err(|e| e.to_string())
        });
    }

    if install_base64_globals(&mut vm).is_err() {
        return ptr::null_mut();
    }

    let boxed = Box::new(IbexJsiRuntime {
        vm: UnsafeCell::new(vm),
        active_vm: Cell::new(ptr::null_mut()),
        fast_view: UnsafeCell::new(crate::handles::IbexJsiFastView::EMPTY),
        cached_proto_ptr: Cell::new(0),
        cached_proto_shape: Cell::new(0),
        cached_proto_gc: Cell::new(u64::MAX),
        cb_root_handles: UnsafeCell::new(Vec::new()),
        cb_slab_base: Cell::new(ptr::null_mut()),
        cb_slab_count: Cell::new(0),
        cb_slab_stride: Cell::new(0),
        cb_depth: Cell::new(0),
        native_entry_depth: Cell::new(0),
        sink: IbexJsiHandleSink::new(),
        drain_buf: RefCell::new(Vec::with_capacity(64)),
        host_fn_buckets: UnsafeCell::new(Vec::new()),
        host_obj_slots: UnsafeCell::new(Vec::new()),
        host_obj_free: RefCell::new(Vec::new()),
        host_obj_atom: Cell::new(0),
        error_brand_atom: Cell::new(error_brand_atom),
        error_name_atom: Cell::new(error_name_atom),
        error_obj_shape: Cell::new(0),
        host_obj_handler: RefCell::new(None),
        fallback_native_states: RefCell::new(Vec::new()),
        fallback_native_state_count: Cell::new(0),
        fallback_native_index: RefCell::new(std::collections::HashMap::new()),
        fallback_native_index_gc: Cell::new(u64::MAX),
        fast_native_states: Rc::new(UnsafeCell::new(Vec::new())),
        fast_native_states_ptr: Cell::new(ptr::null()),
        fast_native_states_len: Cell::new(0),
        native_buffers_by_ext: RefCell::new(std::collections::HashMap::new()),
        native_buffers_empty: RefCell::new(Vec::new()),
        last_major_gc: Cell::new(0),
        last_native_buf_gc: Cell::new(0),
        live_weak_resources: Cell::new(0),
        weak_sweep_threshold: Cell::new(crate::handles::WEAK_SWEEP_MIN_THRESHOLD),
    });

    let raw = Box::into_raw(boxed);
    unsafe {
        let vm_mut = &mut *(*raw).vm.get();
        vm_mut.host_ext.fast_ctx = raw.cast::<std::ffi::c_void>();
        vm_mut.host_ext.native_proxy_hooks = Some(ibex_vm::host::NativeProxyHooks {
            get: host_bridge::fast_host_object_get,
            set: host_bridge::fast_host_object_set,
        });
        vm_mut.host_native_state = Some(Box::new(RuntimeBackref(raw as *const IbexJsiRuntime)));

        // Pre-allocate borrowed callback root slot bank (CB_MAX_DEPTH * CB_SLOTS_PER_FRAME)
        // and reserve extra capacity so steady-state JSI handle pools rarely reallocate.
        let total_cb = crate::handles::CB_MAX_DEPTH * crate::handles::CB_SLOTS_PER_FRAME;
        vm_mut.roots.host_roots.reserve(total_cb + 256);
        let cb_vec = &mut *(*raw).cb_root_handles.get();
        cb_vec.reserve(total_cb);
        for _ in 0..total_cb {
            let r = vm_mut.pin_host_root(Value::UNDEFINED, 0);
            cb_vec.push(crate::handles::pack_root(r));
        }

        let fv = &mut *(*raw).fast_view.get();
        fv.host_roots_ptr = vm_mut.roots.host_roots.as_mut_ptr().cast::<u8>();
        fv.host_roots_len = vm_mut.roots.host_roots.len();
        fv.cage_base_ptr = &raw const vm_mut.state.cage_base;
        fv.nursery_start_ptr = &raw const vm_mut.heap.nursery_start;
        fv.nursery_end_ptr = &raw const vm_mut.heap.nursery_end;
        fv.nursery_ptr_ptr = &raw mut vm_mut.state.nursery_ptr;
        fv.heap_nursery_ptr_ptr = &raw mut vm_mut.heap.nursery_ptr;
        fv.state_nursery_end_ptr = &raw const vm_mut.state.nursery_end;
        fv.gc_stress_ptr = &raw const vm_mut.heap.gc_stress;
        fv.object_proto_ptr = (&raw const vm_mut.state.object_proto).cast::<u32>();
        fv.array_proto_ptr = (&raw const vm_mut.state.array_proto).cast::<u32>();
        fv.promise_proto_ptr = (&raw const vm_mut.state.promise_proto).cast::<u32>();
        fv.proto_epoch_ptr = &raw const vm_mut.shapes.proto_epoch;
        fv.cached_proto_ptr_ptr = (*raw).cached_proto_ptr.as_ptr().cast_const();
        fv.cached_proto_shape_ptr = (*raw).cached_proto_shape.as_ptr().cast_const();
        fv.cached_proto_gc_ptr = (*raw).cached_proto_gc.as_ptr().cast_const();
        fv.minor_gcs_ptr = &raw const vm_mut.heap.minor_gcs;
        fv.major_gcs_ptr = &raw const vm_mut.heap.major_gcs;
        fv.ept_entries_ptr = (&raw const vm_mut.state.ept_entries).cast::<*mut u8>();
        fv.ept_len_ptr = &raw const vm_mut.state.ept_len;
        fv.c_microtasks_len_ptr = &raw const vm_mut.state.c_microtasks_len;
        fv.rust_microtasks_len_ptr = &raw const vm_mut.roots.rust_microtasks_len;
        fv.global_obj_ptr = (&raw const vm_mut.state.global_obj).cast::<u32>();
        fv.active_vm_ptr = (*raw).active_vm.as_ptr().cast::<*mut std::ffi::c_void>();
        fv.cb_depth_ptr = (*raw).cb_depth.as_ptr();
        let (oom_p, corrupt_p) = vm_mut.heap.oom_ptrs();
        fv.heap_oom_ptr = oom_p;
        fv.heap_corrupt_ptr = corrupt_p;
        fv.atoms_oom_ptr = vm_mut.roots.atoms.oom_ptr();
        fv.remembered_overflow_ptr = &raw const vm_mut.heap.remembered_overflow;
        fv.uint8_array_proto_ptr = (&raw const vm_mut.state.uint8_array_proto).cast::<u32>();
        fv.native_state_slots_ptr = (*raw)
            .fast_native_states_ptr
            .as_ptr()
            .cast::<*const c_void>();
        fv.native_state_slots_len_ptr = (*raw).fast_native_states_len.as_ptr().cast_const();
        fv.fallback_native_state_count_ptr =
            (*raw).fallback_native_state_count.as_ptr().cast_const();
        fv.default_obj_shape = vm_mut.shapes.root_shape_id();
        fv.then_encoded_atom = vm_mut.wk.then.wrapping_add(1);
    }
    raw
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_runtime_destroy(rt: *mut IbexJsiRuntime) {
    if rt.is_null() {
        return;
    }
    let boxed = unsafe { Box::from_raw(rt) };
    destroy_runtime(boxed);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_runtime_clone_sink(
    rt: *const IbexJsiRuntime,
) -> *mut IbexJsiHandleSink {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    Arc::into_raw(Arc::clone(&rt.sink)) as *mut IbexJsiHandleSink
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_sink_release_handle(
    sink: *const IbexJsiHandleSink,
    handle: IbexJsiHandle,
) {
    if sink.is_null() || handle == 0 {
        return;
    }
    unsafe { (*sink).enqueue(handle) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_sink_free(sink: *mut IbexJsiHandleSink) {
    if sink.is_null() {
        return;
    }
    drop(unsafe { Arc::from_raw(sink) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_runtime_collect_garbage(rt: *mut IbexJsiRuntime) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    if rt.vm_mut().clear_weak_refs().is_ok() {
        rt.sweep_weak_resources_after_gc();
    } else {
        let _ = rt.vm_mut().collect_major();
        rt.last_major_gc.set(rt.vm_ref().heap.major_gcs);
        rt.sweep_dead_native_buffers_if_gc();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_clone_handle(
    rt: *mut IbexJsiRuntime,
    handle: IbexJsiHandle,
) -> IbexJsiHandle {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(handle) else {
        return 0;
    };
    rt.pin_value(val)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_release_handles_batch(
    rt: *mut IbexJsiRuntime,
    handles: *const IbexJsiHandle,
    count: usize,
) {
    if rt.is_null() || handles.is_null() || count == 0 {
        return;
    }
    let rt = unsafe { &*rt };
    let slice = unsafe { std::slice::from_raw_parts(handles, count) };
    rt.release_handles_batch(slice);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_global(rt: *mut IbexJsiRuntime) -> IbexJsiHandle {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let global = Value::from_object(rt.vm_ref().roots.intrinsics.global_obj);
    rt.pin_value(global)
}

unsafe fn take_external_module_bytes(
    data: *const u8,
    len: usize,
    drop_fn: Option<crate::host_bridge::IbexJsiDestroyFn>,
    drop_ctx: *mut c_void,
) -> Result<ModuleBytes, ()> {
    if let Some(drop_fn) = drop_fn {
        if (data.is_null() && len != 0) || len > isize::MAX as usize {
            unsafe { drop_fn(drop_ctx) };
            return Err(());
        }
        Ok(unsafe { ModuleBytes::from_external(data, len, drop_fn, drop_ctx) })
    } else if (data.is_null() && len != 0) || len > isize::MAX as usize {
        Err(())
    } else {
        let slice = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        Ok(ModuleBytes::from(slice))
    }
}

unsafe fn eval_chunks(
    rt: &IbexJsiRuntime,
    chunks: Vec<HeaderVerifiedModule>,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    let mut last_val = Value::UNDEFINED;
    for ibc in chunks {
        match rt
            .vm_mut()
            .run_header_verified_script_bytes(ibc, false, Value::UNDEFINED)
        {
            Ok(v) => last_val = v,
            Err(vm_err) => return unsafe { set_vm_error(rt, err, vm_err) },
        }
    }
    unsafe { *out = rt.box_value(last_val) };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_eval(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    source_url: *const c_char,
    source_url_len: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (data.is_null() && len != 0) || len > isize::MAX as usize {
        return unsafe { set_native_error(err, "Invalid argument to eval") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    let url = read_source_url(source_url, source_url_len);
    let chunks = match compile_or_validate_ibc_chunks(bytes, &url) {
        Ok(chunks) => chunks,
        Err(CompileOrVerifyError::Syntax(msg)) => {
            let js_err = rt.vm_mut().make_syntax_error(&msg);
            return unsafe { set_js_error(rt, err, js_err) };
        }
        Err(CompileOrVerifyError::Native(msg)) => {
            return unsafe { set_native_error(err, &msg) };
        }
    };
    unsafe { eval_chunks(rt, chunks, out, err) }
}

/// Evaluate precompiled `.ibc` / `IBXB` bytecode (or JS source when `compiler` is enabled)
/// without copying an immutable external buffer.
///
/// Ownership: when `drop_fn` is non-null, Rust unconditionally takes ownership of `(drop_fn,
/// drop_ctx)` on entry and invokes `drop_fn(drop_ctx)` once no loaded module references the
/// buffer (or immediately before returning on any error, including invalid arguments).
///
/// @ref LLP 0038#2-c-abi-ownership-rules -- zero-copy external bytecode buffer ownership
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_eval_buffer(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    drop_fn: Option<crate::host_bridge::IbexJsiDestroyFn>,
    drop_ctx: *mut c_void,
    source_url: *const c_char,
    source_url_len: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    let Ok(root) = (unsafe { take_external_module_bytes(data, len, drop_fn, drop_ctx) }) else {
        return unsafe { set_native_error(err, "Invalid argument to eval_buffer") };
    };
    if rt.is_null() || out.is_null() {
        drop(root);
        return unsafe { set_native_error(err, "Invalid argument to eval_buffer") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let url = read_source_url(source_url, source_url_len);
    let chunks = match compile_or_validate_module_bytes(root, &url) {
        Ok(chunks) => chunks,
        Err(CompileOrVerifyError::Syntax(msg)) => {
            let js_err = rt.vm_mut().make_syntax_error(&msg);
            return unsafe { set_js_error(rt, err, js_err) };
        }
        Err(CompileOrVerifyError::Native(msg)) => {
            return unsafe { set_native_error(err, &msg) };
        }
    };
    unsafe { eval_chunks(rt, chunks, out, err) }
}

unsafe fn prepare_chunks(
    chunks: Vec<HeaderVerifiedModule>,
    err: *mut IbexJsiError,
) -> *mut IbexJsiPreparedScript {
    let mut modules = Vec::with_capacity(chunks.len());
    for ibc in chunks {
        match ibex_vm::VerifiedModule::from_header_verified(ibc) {
            Ok(module) => modules.push(module),
            Err(e) => {
                unsafe { set_native_error(err, &e.to_string()) };
                return ptr::null_mut();
            }
        }
    }
    Box::into_raw(Box::new(IbexJsiPreparedScript { modules }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prepare(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    source_url: *const c_char,
    source_url_len: usize,
    err: *mut IbexJsiError,
) -> *mut IbexJsiPreparedScript {
    if rt.is_null() || (data.is_null() && len != 0) || len > isize::MAX as usize {
        unsafe { set_native_error(err, "Invalid argument to prepare") };
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    let url = read_source_url(source_url, source_url_len);
    let chunks = match compile_or_validate_ibc_chunks(bytes, &url) {
        Ok(chunks) => chunks,
        Err(CompileOrVerifyError::Syntax(msg)) => {
            let js_err = rt.vm_mut().make_syntax_error(&msg);
            unsafe { set_js_error(rt, err, js_err) };
            return ptr::null_mut();
        }
        Err(CompileOrVerifyError::Native(msg)) => {
            unsafe { set_native_error(err, &msg) };
            return ptr::null_mut();
        }
    };
    unsafe { prepare_chunks(chunks, err) }
}

/// Prepare precompiled `.ibc` / `IBXB` bytecode (or JS source when `compiler` is enabled)
/// without copying an immutable external buffer.
///
/// Ownership: when `drop_fn` is non-null, Rust unconditionally takes ownership of `(drop_fn,
/// drop_ctx)` on entry and invokes `drop_fn(drop_ctx)` once no prepared script or loaded module
/// references the buffer (or immediately before returning on any error).
///
/// @ref LLP 0038#2-c-abi-ownership-rules -- zero-copy external bytecode buffer ownership
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prepare_buffer(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    drop_fn: Option<crate::host_bridge::IbexJsiDestroyFn>,
    drop_ctx: *mut c_void,
    source_url: *const c_char,
    source_url_len: usize,
    err: *mut IbexJsiError,
) -> *mut IbexJsiPreparedScript {
    let Ok(root) = (unsafe { take_external_module_bytes(data, len, drop_fn, drop_ctx) }) else {
        unsafe { set_native_error(err, "Invalid argument to prepare_buffer") };
        return ptr::null_mut();
    };
    if rt.is_null() {
        drop(root);
        unsafe { set_native_error(err, "Invalid argument to prepare_buffer") };
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let url = read_source_url(source_url, source_url_len);
    let chunks = match compile_or_validate_module_bytes(root, &url) {
        Ok(chunks) => chunks,
        Err(CompileOrVerifyError::Syntax(msg)) => {
            let js_err = rt.vm_mut().make_syntax_error(&msg);
            unsafe { set_js_error(rt, err, js_err) };
            return ptr::null_mut();
        }
        Err(CompileOrVerifyError::Native(msg)) => {
            unsafe { set_native_error(err, &msg) };
            return ptr::null_mut();
        }
    };
    unsafe { prepare_chunks(chunks, err) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_eval_prepared(
    rt: *mut IbexJsiRuntime,
    script: *const IbexJsiPreparedScript,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || script.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to eval_prepared") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let modules = unsafe { &(*script).modules };
    let mut last_val = Value::UNDEFINED;
    for module in modules {
        match rt.vm_mut().run_verified_script(module, false) {
            Ok(v) => last_val = v,
            Err(vm_err) => return unsafe { set_vm_error(rt, err, vm_err) },
        }
    }
    unsafe { *out = rt.box_value(last_val) };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prepared_free(script: *mut IbexJsiPreparedScript) {
    if !script.is_null() {
        drop(unsafe { Box::from_raw(script) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_queue_microtask(
    rt: *mut IbexJsiRuntime,
    func: IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let Some(cb) = rt.read_handle(func) else {
        return unsafe { set_native_error(err, "Invalid function handle in queue_microtask") };
    };
    let job = MicrotaskJob {
        callback: cb,
        arg: Value::UNDEFINED,
        child: HeapPtr32::NULL,
        is_reject: false,
        host: true,
    };
    match rt.vm_mut().enqueue_microtask(job) {
        Ok(()) => IBEX_JSI_OK,
        Err(_) => unsafe { set_native_error(err, "Out of memory queueing microtask") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_drain_microtasks(
    rt: *mut IbexJsiRuntime,
    _max_hint: i32,
    out_drained: *mut bool,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_drained.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to drain_microtasks") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    match rt.vm_mut().drain_microtasks() {
        Ok(()) => {
            rt.maybe_sweep_weak_resources(false);
            unsafe { *out_drained = true };
            IBEX_JSI_OK
        }
        Err(vm_err) => unsafe { set_vm_error(rt, err, vm_err) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{
        IBEX_JSI_BOOL, IBEX_JSI_ERR_JS, IBEX_JSI_NUMBER, IBEX_JSI_OBJECT, IBEX_JSI_STRING,
        IBEX_JSI_UNDEFINED, IbexJsiError, IbexJsiValue, ibex_jsi_bytes_free, ibex_jsi_error_free,
    };
    use crate::host_bridge::{
        ibex_jsi_function_call, ibex_jsi_function_get_host_data, ibex_jsi_function_is_host,
        ibex_jsi_host_function_create, ibex_jsi_host_object_create, ibex_jsi_object_get_host_data,
        ibex_jsi_object_is_host,
    };
    use crate::objects::{
        ibex_jsi_array_buffer_create_mutable, ibex_jsi_array_buffer_data,
        ibex_jsi_array_buffer_get_mutable_owner, ibex_jsi_array_buffer_size,
        ibex_jsi_native_state_get, ibex_jsi_native_state_has, ibex_jsi_native_state_set,
        ibex_jsi_object_create, ibex_jsi_object_get_prop, ibex_jsi_object_set_prop,
        ibex_jsi_weak_create, ibex_jsi_weak_lock,
    };
    use crate::values::{
        ibex_jsi_bigint_from_i64, ibex_jsi_bigint_is_i64, ibex_jsi_bigint_to_string,
        ibex_jsi_bigint_truncate, ibex_jsi_propname_from_ascii, ibex_jsi_string_utf8,
    };
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(feature = "compiler")]
    #[test]
    fn runtime_eval_prepared_and_microtasks() {
        unsafe {
            let rt = ibex_jsi_runtime_create(0);
            assert!(!rt.is_null());
            let sink = ibex_jsi_runtime_clone_sink(rt);

            let mut val = IbexJsiValue::UNDEFINED;
            let mut err = IbexJsiError::EMPTY;
            let src = b"var count = 0; function bump() { count += 21; } bump";
            assert_eq!(
                ibex_jsi_eval(
                    rt,
                    src.as_ptr(),
                    src.len(),
                    ptr::null(),
                    0,
                    &mut val,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.kind, IBEX_JSI_OBJECT);
            let bump_h = val.data.handle;

            assert_eq!(ibex_jsi_queue_microtask(rt, bump_h, &mut err), IBEX_JSI_OK);
            assert_eq!(ibex_jsi_queue_microtask(rt, bump_h, &mut err), IBEX_JSI_OK);
            let mut drained = false;
            assert_eq!(
                ibex_jsi_drain_microtasks(rt, -1, &mut drained, &mut err),
                IBEX_JSI_OK
            );
            assert!(drained);

            // Evaluate prepared script twice.
            let prep_src = b"count";
            let prep = ibex_jsi_prepare(
                rt,
                prep_src.as_ptr(),
                prep_src.len(),
                ptr::null(),
                0,
                &mut err,
            );
            assert!(!prep.is_null());
            assert_eq!(
                ibex_jsi_eval_prepared(rt, prep, &mut val, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(val.kind, IBEX_JSI_NUMBER);
            assert_eq!(val.data.number, 42.0);
            ibex_jsi_prepared_free(prep);

            ibex_jsi_sink_release_handle(sink, bump_h);
            ibex_jsi_error_free(&mut err);
            ibex_jsi_runtime_destroy(rt);
            // Releasing after destroy must remain a safe no-op.
            ibex_jsi_sink_release_handle(sink, bump_h);
            ibex_jsi_sink_free(sink);
        }
    }

    #[test]
    fn host_function_host_object_native_state_and_gc() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);

        unsafe extern "C" fn add_fn(
            _user: *mut c_void,
            _this: IbexJsiValue,
            args: *const IbexJsiValue,
            count: usize,
            out: *mut IbexJsiValue,
            _err: *mut IbexJsiError,
        ) {
            let slice = unsafe { std::slice::from_raw_parts(args, count) };
            let a = unsafe { slice[0].data.number };
            let b = unsafe { slice[1].data.number };
            unsafe { *out = IbexJsiValue::from_number(a + b) };
        }

        unsafe extern "C" fn ho_get(
            _user: *mut c_void,
            _prop: IbexJsiHandle,
            _prop_atom: u32,
            out: *mut IbexJsiValue,
            _err: *mut IbexJsiError,
        ) {
            unsafe { *out = IbexJsiValue::from_number(77.0) };
        }

        unsafe extern "C" fn ho_set(
            _user: *mut c_void,
            _prop: IbexJsiHandle,
            _prop_atom: u32,
            _val: IbexJsiValue,
            _err: *mut IbexJsiError,
        ) {
        }

        unsafe extern "C" fn ho_keys(
            _user: *mut c_void,
            _ctx: *mut c_void,
            _push: crate::host_bridge::IbexJsiHandlePushFn,
            _err: *mut IbexJsiError,
        ) {
        }

        unsafe extern "C" fn on_drop(_p: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        unsafe {
            let rt = ibex_jsi_runtime_create(0);
            let sink = ibex_jsi_runtime_clone_sink(rt);
            let mut err = IbexJsiError::EMPTY;

            // HostFunction
            let mut name_h = 0;
            assert_eq!(
                ibex_jsi_propname_from_ascii(rt, c"add".as_ptr(), 3, &mut name_h, &mut err),
                IBEX_JSI_OK
            );
            let mut fn_h = 0;
            let tag = 0x1234usize as *mut c_void;
            assert_eq!(
                ibex_jsi_host_function_create(
                    rt,
                    name_h,
                    2,
                    tag,
                    Some(add_fn),
                    Some(on_drop),
                    &mut fn_h,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert!(ibex_jsi_function_is_host(rt, fn_h));
            assert_eq!(ibex_jsi_function_get_host_data(rt, fn_h), tag);
            let args = [
                IbexJsiValue::from_number(19.0),
                IbexJsiValue::from_number(23.0),
            ];
            let mut out = IbexJsiValue::UNDEFINED;
            assert_eq!(
                ibex_jsi_function_call(
                    rt,
                    fn_h,
                    IbexJsiValue::UNDEFINED,
                    args.as_ptr(),
                    2,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(out.kind, IBEX_JSI_NUMBER);
            assert_eq!(out.data.number, 42.0);

            // HostObject
            let mut ho_h = 0;
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    tag,
                    Some(ho_get),
                    Some(ho_set),
                    Some(ho_keys),
                    Some(on_drop),
                    &mut ho_h,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert!(ibex_jsi_object_is_host(rt, ho_h));
            assert_eq!(ibex_jsi_object_get_host_data(rt, ho_h), tag);
            assert_eq!(
                ibex_jsi_object_get_prop(rt, ho_h, name_h, &mut out, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(out.data.number, 77.0);
            // setNativeState on HostObject must fail with JS TypeError.
            assert_eq!(
                ibex_jsi_native_state_set(rt, ho_h, ptr::null_mut(), None, &mut err),
                IBEX_JSI_ERR_JS
            );
            if err.js_error.kind >= crate::error::IBEX_JSI_SYMBOL {
                ibex_jsi_sink_release_handle(sink, err.js_error.data.handle);
            }
            ibex_jsi_error_free(&mut err);

            // NativeState + WeakObject + MutableBuffer + BigInt
            let mut obj_h = 0;
            assert_eq!(
                ibex_jsi_object_create(rt, &mut obj_h, &mut err),
                IBEX_JSI_OK
            );
            assert!(!ibex_jsi_native_state_has(rt, obj_h));
            assert_eq!(
                ibex_jsi_native_state_set(rt, obj_h, tag, Some(on_drop), &mut err),
                IBEX_JSI_OK
            );
            assert!(ibex_jsi_native_state_has(rt, obj_h));
            assert_eq!(ibex_jsi_native_state_get(rt, obj_h), tag);

            let mut weak_h = 0;
            assert_eq!(
                ibex_jsi_weak_create(rt, obj_h, &mut weak_h, &mut err),
                IBEX_JSI_OK
            );
            let locked = ibex_jsi_weak_lock(rt, weak_h);
            assert_eq!(locked.kind, IBEX_JSI_OBJECT);
            ibex_jsi_sink_release_handle(sink, locked.data.handle);
            ibex_jsi_sink_release_handle(sink, obj_h);
            ibex_jsi_runtime_collect_garbage(rt);
            assert_eq!(ibex_jsi_weak_lock(rt, weak_h).kind, IBEX_JSI_UNDEFINED);

            let mut buf = [1u8, 2, 3, 4];
            let mut ab_h = 0;
            assert_eq!(
                ibex_jsi_array_buffer_create_mutable(
                    rt,
                    buf.as_mut_ptr(),
                    buf.len(),
                    tag,
                    Some(on_drop),
                    &mut ab_h,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(ibex_jsi_array_buffer_size(rt, ab_h), 4);
            assert_eq!(ibex_jsi_array_buffer_data(rt, ab_h), buf.as_mut_ptr());
            assert_eq!(ibex_jsi_array_buffer_get_mutable_owner(rt, ab_h), tag);

            let mut bi_h = 0;
            assert_eq!(
                ibex_jsi_bigint_from_i64(rt, -123456789012345i64, &mut bi_h, &mut err),
                IBEX_JSI_OK
            );
            assert!(ibex_jsi_bigint_is_i64(rt, bi_h));
            assert_eq!(
                ibex_jsi_bigint_truncate(rt, bi_h) as i64,
                -123456789012345i64
            );
            let mut bi_str_h = 0;
            assert_eq!(
                ibex_jsi_bigint_to_string(rt, bi_h, 10, &mut bi_str_h, &mut err),
                IBEX_JSI_OK
            );
            let bytes = ibex_jsi_string_utf8(rt, bi_str_h);
            assert_eq!(
                std::slice::from_raw_parts(bytes.data, bytes.len),
                b"-123456789012345"
            );
            ibex_jsi_bytes_free(bytes);

            // Property roundtrip on global
            let global_h = ibex_jsi_global(rt);
            assert_eq!(
                ibex_jsi_object_set_prop(
                    rt,
                    global_h,
                    name_h,
                    IbexJsiValue::from_bool(true),
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(
                ibex_jsi_object_get_prop(rt, global_h, name_h, &mut out, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(out.kind, IBEX_JSI_BOOL);
            assert!(out.data.boolean);
            let mut s_h = 0;
            assert_eq!(
                crate::values::ibex_jsi_string_from_ascii(
                    rt,
                    c"ok".as_ptr(),
                    2,
                    &mut s_h,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(
                IbexJsiValue::from_handle(IBEX_JSI_STRING, s_h).kind,
                IBEX_JSI_STRING
            );

            for h in [
                name_h, fn_h, ho_h, weak_h, ab_h, bi_h, bi_str_h, global_h, s_h,
            ] {
                ibex_jsi_sink_release_handle(sink, h);
            }
            ibex_jsi_error_free(&mut err);
            ibex_jsi_runtime_destroy(rt);
            ibex_jsi_sink_free(sink);
            assert!(DROPS.load(Ordering::SeqCst) >= 4);
        }
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn turbomodule_proto_caching_and_base64_globals() {
        static GET_CALLS: AtomicUsize = AtomicUsize::new(0);
        static SET_CALLS: AtomicUsize = AtomicUsize::new(0);

        struct Ctx {
            rt: *mut IbexJsiRuntime,
            js_rep: IbexJsiHandle,
        }

        unsafe extern "C" fn tm_get(
            user: *mut c_void,
            prop: IbexJsiHandle,
            prop_atom: u32,
            out: *mut IbexJsiValue,
            err: *mut IbexJsiError,
        ) {
            GET_CALLS.fetch_add(1, Ordering::SeqCst);
            let ctx = unsafe { &*(user as *const Ctx) };
            let val = IbexJsiValue::from_number(123.0);
            // Mirrors React Native TurboModule::get caching onto jsRepresentation.
            let rc = if prop_atom != 0 {
                unsafe {
                    crate::objects::ibex_jsi_object_set_prop_atom(
                        ctx.rt, ctx.js_rep, prop_atom, val, err,
                    )
                }
            } else {
                let rc = unsafe { ibex_jsi_object_set_prop(ctx.rt, ctx.js_rep, prop, val, err) };
                unsafe { (*ctx.rt).release_handle_immediate(prop) };
                rc
            };
            assert_eq!(rc, IBEX_JSI_OK);
            unsafe { *out = val };
        }

        unsafe extern "C" fn tm_set(
            _user: *mut c_void,
            _prop: IbexJsiHandle,
            _prop_atom: u32,
            _val: IbexJsiValue,
            err: *mut IbexJsiError,
        ) {
            SET_CALLS.fetch_add(1, Ordering::SeqCst);
            unsafe {
                set_native_error(
                    err,
                    "TurboModule::set must not be called for derived receiver",
                )
            };
        }

        unsafe extern "C" fn tm_keys(
            _user: *mut c_void,
            _ctx: *mut c_void,
            _push: crate::host_bridge::IbexJsiHandlePushFn,
            _err: *mut IbexJsiError,
        ) {
        }

        unsafe {
            let rt = ibex_jsi_runtime_create(0);
            assert!(!rt.is_null());
            let sink = ibex_jsi_runtime_clone_sink(rt);
            let mut err = IbexJsiError::EMPTY;

            // Create jsRepresentation = {} and attach HostObject via __proto__ (TurboModuleBinding).
            let mut js_rep = 0;
            assert_eq!(
                ibex_jsi_object_create(rt, &mut js_rep, &mut err),
                IBEX_JSI_OK
            );
            let mut ctx = Ctx { rt, js_rep };
            let mut ho_h = 0;
            assert_eq!(
                ibex_jsi_host_object_create(
                    rt,
                    (&mut ctx as *mut Ctx).cast(),
                    Some(tm_get),
                    Some(tm_set),
                    Some(tm_keys),
                    None,
                    &mut ho_h,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            let mut proto_k = 0;
            assert_eq!(
                ibex_jsi_propname_from_ascii(rt, c"__proto__".as_ptr(), 9, &mut proto_k, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(
                ibex_jsi_object_set_prop(
                    rt,
                    js_rep,
                    proto_k,
                    IbexJsiValue::from_handle(IBEX_JSI_OBJECT, ho_h),
                    &mut err
                ),
                IBEX_JSI_OK
            );
            let global_h = ibex_jsi_global(rt);
            let mut mod_k = 0;
            assert_eq!(
                ibex_jsi_propname_from_ascii(rt, c"__tm".as_ptr(), 4, &mut mod_k, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(
                ibex_jsi_object_set_prop(
                    rt,
                    global_h,
                    mod_k,
                    IbexJsiValue::from_handle(IBEX_JSI_OBJECT, js_rep),
                    &mut err
                ),
                IBEX_JSI_OK
            );

            // First access hits HostObject::get and caches on __tm; second access hits own prop.
            let mut out = IbexJsiValue::UNDEFINED;
            let src = b"__tm.answer + __tm.answer";
            assert_eq!(
                ibex_jsi_eval(
                    rt,
                    src.as_ptr(),
                    src.len(),
                    ptr::null(),
                    0,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(out.kind, IBEX_JSI_NUMBER);
            assert_eq!(out.data.number, 246.0);
            assert_eq!(GET_CALLS.load(Ordering::SeqCst), 1);
            assert_eq!(SET_CALLS.load(Ordering::SeqCst), 0);

            // Verify atob / btoa globals (including raw Latin-1 bytes 0x00..=0xFF & whitespace).
            let b64_src = b"atob('  ' + btoa('hello\\x00\\xff!') + '\\n') === 'hello\\x00\\xff!'";
            assert_eq!(
                ibex_jsi_eval(
                    rt,
                    b64_src.as_ptr(),
                    b64_src.len(),
                    ptr::null(),
                    0,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(out.kind, IBEX_JSI_BOOL);
            assert!(out.data.boolean);

            for h in [js_rep, ho_h, proto_k, global_h, mod_k] {
                ibex_jsi_sink_release_handle(sink, h);
            }
            ibex_jsi_error_free(&mut err);
            ibex_jsi_runtime_destroy(rt);
            ibex_jsi_sink_free(sink);
        }
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn zero_copy_eval_and_prepare_buffer_ibc_and_ibxb() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct BufCtx {
            data: Box<[u8]>,
            drops: *const AtomicUsize,
        }
        unsafe extern "C" fn drop_buf(ctx: *mut c_void) {
            let b = unsafe { Box::from_raw(ctx.cast::<BufCtx>()) };
            unsafe { (*b.drops).fetch_add(1, Ordering::SeqCst) };
        }

        let opts = ibex_compile::CompileOptions::classic_script();
        let ibc1 = ibex_compile::compile_source("globalThis.__zcA = 20;", &opts).unwrap();
        let ibc2 = ibex_compile::compile_source("globalThis.__zcA + 22", &opts).unwrap();
        let ibxb = ibex_bc::bundle::encode_ibxb(&[ibc1.clone(), ibc2]).unwrap();

        let drops_single = AtomicUsize::new(0);
        let drops_ibxb = AtomicUsize::new(0);
        let drops_bad = AtomicUsize::new(0);
        let drops_null_rt = AtomicUsize::new(0);

        unsafe {
            let rt = ibex_jsi_runtime_create(0);
            let mut err = IbexJsiError::EMPTY;
            let mut out = IbexJsiValue::UNDEFINED;

            // 1. Single zero-copy IBC0 eval: buffer stays alive while runtime holds the module.
            let c1 = Box::new(BufCtx {
                data: ibc1.into_boxed_slice(),
                drops: &drops_single as *const AtomicUsize,
            });
            let (p1, l1) = (c1.data.as_ptr(), c1.data.len());
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    p1,
                    l1,
                    Some(drop_buf),
                    Box::into_raw(c1).cast(),
                    ptr::null(),
                    0,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(drops_single.load(Ordering::SeqCst), 0);

            // 2. Zero-copy IBXB v1 prepare + eval: chunks slice root buffer without copying.
            let c2 = Box::new(BufCtx {
                data: ibxb.into_boxed_slice(),
                drops: &drops_ibxb as *const AtomicUsize,
            });
            let (p2, l2) = (c2.data.as_ptr(), c2.data.len());
            let prep = ibex_jsi_prepare_buffer(
                rt,
                p2,
                l2,
                Some(drop_buf),
                Box::into_raw(c2).cast(),
                ptr::null(),
                0,
                &mut err,
            );
            assert!(!prep.is_null());
            assert_eq!(drops_ibxb.load(Ordering::SeqCst), 0);
            assert_eq!(
                ibex_jsi_eval_prepared(rt, prep, &mut out, &mut err),
                IBEX_JSI_OK
            );
            assert_eq!(out.kind, IBEX_JSI_NUMBER);
            assert_eq!(out.data.number, 42.0);
            ibex_jsi_prepared_free(prep);
            // Runtime still holds loaded chunk modules referencing c2.
            assert_eq!(drops_ibxb.load(Ordering::SeqCst), 0);

            // 3. Invalid IBXB buffer must still invoke drop_fn exactly once on error.
            let c3 = Box::new(BufCtx {
                data: b"IBXB\x01\x00\x00\x00\x01\x00\x00\x00\xff\x00\x00\x00"
                    .to_vec()
                    .into_boxed_slice(),
                drops: &drops_bad as *const AtomicUsize,
            });
            let (p3, l3) = (c3.data.as_ptr(), c3.data.len());
            assert_ne!(
                ibex_jsi_eval_buffer(
                    rt,
                    p3,
                    l3,
                    Some(drop_buf),
                    Box::into_raw(c3).cast(),
                    ptr::null(),
                    0,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(drops_bad.load(Ordering::SeqCst), 1);
            ibex_jsi_error_free(&mut err);

            // 4. Invalid argument (null runtime) also invokes drop_fn without leaking.
            let c4 = Box::new(BufCtx {
                data: b"1+1".to_vec().into_boxed_slice(),
                drops: &drops_null_rt as *const AtomicUsize,
            });
            let (p4, l4) = (c4.data.as_ptr(), c4.data.len());
            assert_ne!(
                ibex_jsi_eval_buffer(
                    ptr::null_mut(),
                    p4,
                    l4,
                    Some(drop_buf),
                    Box::into_raw(c4).cast(),
                    ptr::null(),
                    0,
                    &mut out,
                    &mut err
                ),
                IBEX_JSI_OK
            );
            assert_eq!(drops_null_rt.load(Ordering::SeqCst), 1);

            ibex_jsi_error_free(&mut err);
            ibex_jsi_runtime_destroy(rt);
        }

        // After runtime teardown, both external buffers are dropped exactly once.
        assert_eq!(drops_single.load(Ordering::SeqCst), 1);
        assert_eq!(drops_ibxb.load(Ordering::SeqCst), 1);
    }
}
