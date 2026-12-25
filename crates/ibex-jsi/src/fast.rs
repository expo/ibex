//! High-throughput direct-view and raw-`Value` C ABI entry points for `IbexRuntime.cpp`.
//!
//! Eliminates per-call `HostRoot` pinning/unpinning, `IbexJsiValue` marshalling, and `RootScope`
//! overhead on steady-state JSI hot paths while keeping all GC, prototype-epoch, and OOM
//! invariants identical to the general C ABI.

use crate::error::{IBEX_JSI_OK, IbexJsiError, set_js_error, set_native_error};
use crate::handles::{FastNativeStateEntry, IbexJsiFastView, IbexJsiHandle, IbexJsiRuntime};
use crate::values::alloc_js_str_utf8;
use ibex_heap::{
    ArrayBufferCell, ArrayCell, BigIntCell, BoxedDoubleCell, CellHeader, CellKind, CollectionCell,
    DoubleArrayCell, EPT_ARENA_BIT, EPT_GEN_MASK, EPT_GEN_SHIFT, EPT_INDEX_MASK, EPT_KIND_BUFFER,
    EPT_KIND_BUFFER_RO, EPT_KIND_STRING, ElementsKind, EptEntry, FLAG_AB_RESIZABLE,
    FLAG_AB_SHARED, FLAG_FROZEN, FLAG_HOST_ARENA, FLAG_PROXY_HOST, FLAG_STR_ASCII,
    FLAG_TA_AUTO_LEN, FLAG_TWO_BYTE, NativeFnCell, ObjectCell, PromiseCell, ProxyCell, RegExpCell,
    SmallValueArrayCell, StringExternalCell, StringInlineCell, TypedArrayCell, TypedArrayKind,
    object_size,
};
use ibex_value::{
    CANONICAL_NAN_BITS, ETAG_BOOL, ETAG_EMPTY, ETAG_MASK, ETAG_NULL, ETAG_SYMBOL, ETAG_UNDEFINED,
    FIRST_PTR_BITS, FIRST_TAG_BITS, HeapPtr32, PTAG_BIGINT, PTAG_CELL, PTAG_MASK, PTAG_OBJECT,
    PTAG_STRING, SMI_MAX, SMI_MIN, STAG_BIGINT, STAG_BOXED_DOUBLE, STAG_CELL, STAG_IMMEDIATE,
    STAG_MASK, STAG_OBJECT, STAG_SMI, STAG_STRING, STAG_SYM_OR_CAP, SmallValue, Value,
};
use ibex_vm::abi::{INSTANCEOF_CACHE_LEN, PIC_ADD_INLINE, PIC_ADD_OVERFLOW, Pic4};
use ibex_vm::array::{alloc_array_filled_undefined, array_get, array_has, array_len, array_push_slice, array_set};
use ibex_vm::bigint::{BigIntVal, alloc_bigint};
use ibex_vm::builtin_ids::BuiltinId;
use ibex_vm::host::HostRootSlot;
use ibex_vm::object::{
    alloc_object_with_proto, get_prop_result, mark_as_prototype_chain, put_prop_with_ic,
    read_own_slot, root_shape_for_proto,
};
use ibex_vm::object_es2024::{es2024_instanceof, has_prop_result};
use ibex_vm::shape::{PROP_ACCESSOR, PROP_ENUMERABLE, PROP_WRITABLE};
use ibex_vm::{Vm, construct_value, string_es2024, typed_array as ta};
use std::ffi::c_char;
use std::mem::{offset_of, size_of};

// Compile-time layout assertions mirrored verbatim in `cpp/FastView.h`.
const _: () = {
    assert!(size_of::<CellHeader>() == 8);
    assert!(offset_of!(CellHeader, meta) == 0);
    assert!(offset_of!(CellHeader, extra) == 4);

    assert!(size_of::<BoxedDoubleCell>() == 16);
    assert!(offset_of!(BoxedDoubleCell, value) == 8);

    assert!(size_of::<ObjectCell>() == 16);
    assert!(offset_of!(ObjectCell, overflow) == 8);
    assert!(offset_of!(ObjectCell, proto) == 12);

    assert!(size_of::<SmallValueArrayCell>() == 16);
    assert!(offset_of!(SmallValueArrayCell, len) == 8);

    assert!(size_of::<DoubleArrayCell>() == 16);
    assert!(offset_of!(DoubleArrayCell, len) == 8);

    assert!(size_of::<ArrayCell>() == 24);
    assert!(offset_of!(ArrayCell, proto) == 8);
    assert!(offset_of!(ArrayCell, storage) == 12);
    assert!(offset_of!(ArrayCell, props) == 16);
    assert!(offset_of!(ArrayCell, shape_id) == 20);

    assert!(size_of::<StringInlineCell>() == 16);
    assert!(offset_of!(StringInlineCell, hash) == 8);
    assert!(offset_of!(StringInlineCell, byte_len) == 12);

    assert!(size_of::<StringExternalCell>() == 32);
    assert!(offset_of!(StringExternalCell, hash) == 8);
    assert!(offset_of!(StringExternalCell, ext_id) == 12);
    assert!(offset_of!(StringExternalCell, ept_handle) == 16);
    assert!(offset_of!(StringExternalCell, byte_len) == 24);

    assert!(size_of::<ibex_heap::StringSliceCell>() == 24);
    assert!(offset_of!(ibex_heap::StringSliceCell, hash) == 8);
    assert!(offset_of!(ibex_heap::StringSliceCell, byte_offset) == 12);
    assert!(offset_of!(ibex_heap::StringSliceCell, byte_len) == 16);
    assert!(offset_of!(ibex_heap::StringSliceCell, parent) == 20);
    assert!(CellKind::StringSlice as u8 == 23);

    assert!(size_of::<ibex_heap::WeakRefCell>() == 24);
    assert!(offset_of!(ibex_heap::WeakRefCell, proto) == 8);
    assert!(offset_of!(ibex_heap::WeakRefCell, target) == 12);
    assert!(offset_of!(ibex_heap::WeakRefCell, props) == 16);
    assert!(CellKind::WeakRef as u8 == 22);

    assert!(size_of::<PromiseCell>() == 24);
    assert!(offset_of!(PromiseCell, proto) == 8);
    assert!(offset_of!(PromiseCell, result) == 12);
    assert!(offset_of!(PromiseCell, reactions) == 16);
    assert!(offset_of!(PromiseCell, props) == 20);

    assert!(size_of::<ArrayBufferCell>() == 32);
    assert!(offset_of!(ArrayBufferCell, ext_id) == 8);
    assert!(offset_of!(ArrayBufferCell, proto) == 12);
    assert!(offset_of!(ArrayBufferCell, ept_handle) == 16);
    assert!(offset_of!(ArrayBufferCell, props) == 24);

    assert!(size_of::<TypedArrayCell>() == 40);
    assert!(offset_of!(TypedArrayCell, buffer) == 8);
    assert!(offset_of!(TypedArrayCell, byte_offset) == 12);
    assert!(offset_of!(TypedArrayCell, byte_len) == 16);
    assert!(offset_of!(TypedArrayCell, proto) == 20);
    assert!(offset_of!(TypedArrayCell, ept_handle) == 24);
    assert!(offset_of!(TypedArrayCell, props) == 32);

    assert!(size_of::<BigIntCell>() == 24);
    assert!(offset_of!(BigIntCell, inline_i64) == 8);
    assert!(offset_of!(BigIntCell, ept_handle) == 16);

    assert!(size_of::<ProxyCell>() == 16);
    assert!(offset_of!(ProxyCell, target) == 8);
    assert!(offset_of!(ProxyCell, handler) == 12);
    assert!(size_of::<NativeFnCell>() == 24);
    assert!(offset_of!(NativeFnCell, proto) == 8);
    assert!(offset_of!(NativeFnCell, bound_cap) == 12);
    assert!(offset_of!(NativeFnCell, props) == 16);
    assert!(offset_of!(NativeFnCell, name_str) == 20);
    assert!(BuiltinId::InvokeHostCap as u32 == 7);
    assert!(BuiltinId::InvokeExternalNative as u32 == 459);
    assert!(size_of::<FastNativeStateEntry>() == size_of::<*const u8>() + 8);
    assert!(offset_of!(FastNativeStateEntry, ptr) == 0);
    assert!(offset_of!(FastNativeStateEntry, gen_tag) == size_of::<*const u8>());
    assert!(size_of::<CollectionCell>() == 32);
    assert!(offset_of!(CollectionCell, proto) == 8);
    assert!(offset_of!(CollectionCell, entries) == 12);
    assert!(offset_of!(CollectionCell, props) == 16);
    assert!(offset_of!(CollectionCell, hash_table) == 24);
    assert!(offset_of!(RegExpCell, proto) == 8);
    assert!(size_of::<HostRootSlot>() == 24);
    assert!(offset_of!(HostRootSlot, value) == 0);

    assert!(size_of::<EptEntry>() == 16);
    assert!(offset_of!(EptEntry, ptr) == 0);
    assert!(offset_of!(EptEntry, byte_len) == 8);
    assert!(offset_of!(EptEntry, tag_flags) == 12);

    assert!(CellKind::BoxedDouble as u32 == 1);
    assert!(CellKind::Object as u32 == 2);
    assert!(CellKind::SmallValueArray as u32 == 3);
    assert!(CellKind::DoubleArray as u32 == 4);
    assert!(CellKind::Array as u32 == 5);
    assert!(CellKind::StringInline as u32 == 6);
    assert!(CellKind::StringExternal as u32 == 7);
    assert!(CellKind::Closure as u32 == 8);
    assert!(CellKind::NativeFn as u32 == 10);
    assert!(CellKind::ArrayBuffer as u32 == 11);
    assert!(CellKind::TypedArray as u32 == 12);
    assert!(CellKind::BigInt as u32 == 14);
    assert!(CellKind::Promise as u32 == 15);
    assert!(CellKind::Map as u32 == 16);
    assert!(CellKind::Set as u32 == 17);
    assert!(CellKind::RegExp as u32 == 20);
    assert!(CellKind::Proxy as u32 == 21);

    assert!(ElementsKind::PackedDouble as u16 == 0);
    assert!(ElementsKind::PackedValues as u16 == 1);
    assert!(ElementsKind::HoleyValues as u16 == 2);

    assert!(TypedArrayKind::Uint8 as u16 == 0);

    assert!(FLAG_FROZEN == (1 << 9));
    assert!(FLAG_STR_ASCII == (1 << 9));
    assert!(FLAG_TWO_BYTE == (1 << 10));
    assert!(FLAG_PROXY_HOST == (1 << 12));
    assert!(FLAG_HOST_ARENA == (1 << 12));
    assert!(FLAG_AB_RESIZABLE == (1 << 13));
    assert!(FLAG_AB_SHARED == (1 << 15));
    assert!(FLAG_TA_AUTO_LEN == (1 << 15));

    assert!(EPT_KIND_STRING == 1);
    assert!(EPT_KIND_BUFFER == 2);
    assert!(EPT_KIND_BUFFER_RO == 4);
    assert!(EPT_ARENA_BIT == 0x8000_0000);
    assert!(EPT_INDEX_MASK == 0x007f_ffff);
    assert!(EPT_GEN_SHIFT == 23);
    assert!(EPT_GEN_MASK == 0xff);

    assert!(CANONICAL_NAN_BITS == 0x7ff8_0000_0000_0000);
    assert!(FIRST_TAG_BITS == 0xfff9_0000_0000_0000);
    assert!(ETAG_EMPTY == 0xfff9_0000_0000_0000);
    assert!(ETAG_UNDEFINED == 0xfff9_8000_0000_0000);
    assert!(ETAG_NULL == 0xfffa_0000_0000_0000);
    assert!(ETAG_BOOL == 0xfffa_8000_0000_0000);
    assert!(ETAG_SYMBOL == 0xfffb_0000_0000_0000);
    assert!(ETAG_MASK == 0xffff_8000_0000_0000);
    assert!(PTAG_STRING == 0xfffc_0000_0000_0000);
    assert!(PTAG_BIGINT == 0xfffd_0000_0000_0000);
    assert!(PTAG_OBJECT == 0xfffe_0000_0000_0000);
    assert!(PTAG_CELL == 0xffff_0000_0000_0000);
    assert!(PTAG_MASK == 0xffff_0000_0000_0000);
    assert!(FIRST_PTR_BITS == PTAG_STRING);

    assert!(STAG_MASK == 0x7);
    assert!(STAG_OBJECT == 0);
    assert!(STAG_STRING == 1);
    assert!(STAG_BIGINT == 2);
    assert!(STAG_BOXED_DOUBLE == 3);
    assert!(STAG_SMI == 4);
    assert!(STAG_CELL == 5);
    assert!(STAG_SYM_OR_CAP == 6);
    assert!(STAG_IMMEDIATE == 7);
    assert!(SMI_MIN == -268_435_456);
    assert!(SMI_MAX == 268_435_455);

    assert!(SmallValue::EMPTY.0 == 0x07);
    assert!(SmallValue::UNDEFINED.0 == 0x0f);
    assert!(SmallValue::NULL.0 == 0x17);
    assert!(SmallValue::FALSE.0 == 0x1f);
    assert!(SmallValue::TRUE.0 == 0x27);

    const P: usize = size_of::<*const u8>();
    assert!(size_of::<IbexJsiFastView>() == 35 * P + 16);
    assert!(offset_of!(IbexJsiFastView, host_roots_ptr) == 0);
    assert!(offset_of!(IbexJsiFastView, host_roots_len) == P);
    assert!(offset_of!(IbexJsiFastView, host_root_stride) == 2 * P);
    assert!(offset_of!(IbexJsiFastView, host_root_val_offset) == 3 * P);
    assert!(offset_of!(IbexJsiFastView, cage_base_ptr) == 4 * P);
    assert!(offset_of!(IbexJsiFastView, nursery_start_ptr) == 5 * P);
    assert!(offset_of!(IbexJsiFastView, nursery_end_ptr) == 6 * P);
    assert!(offset_of!(IbexJsiFastView, nursery_ptr_ptr) == 7 * P);
    assert!(offset_of!(IbexJsiFastView, heap_nursery_ptr_ptr) == 8 * P);
    assert!(offset_of!(IbexJsiFastView, state_nursery_end_ptr) == 9 * P);
    assert!(offset_of!(IbexJsiFastView, gc_stress_ptr) == 10 * P);
    assert!(offset_of!(IbexJsiFastView, object_proto_ptr) == 11 * P);
    assert!(offset_of!(IbexJsiFastView, array_proto_ptr) == 12 * P);
    assert!(offset_of!(IbexJsiFastView, promise_proto_ptr) == 13 * P);
    assert!(offset_of!(IbexJsiFastView, proto_epoch_ptr) == 14 * P);
    assert!(offset_of!(IbexJsiFastView, cached_proto_ptr_ptr) == 15 * P);
    assert!(offset_of!(IbexJsiFastView, cached_proto_shape_ptr) == 16 * P);
    assert!(offset_of!(IbexJsiFastView, cached_proto_gc_ptr) == 17 * P);
    assert!(offset_of!(IbexJsiFastView, minor_gcs_ptr) == 18 * P);
    assert!(offset_of!(IbexJsiFastView, major_gcs_ptr) == 19 * P);
    assert!(offset_of!(IbexJsiFastView, ept_entries_ptr) == 20 * P);
    assert!(offset_of!(IbexJsiFastView, ept_len_ptr) == 21 * P);
    assert!(offset_of!(IbexJsiFastView, c_microtasks_len_ptr) == 22 * P);
    assert!(offset_of!(IbexJsiFastView, rust_microtasks_len_ptr) == 23 * P);
    assert!(offset_of!(IbexJsiFastView, global_obj_ptr) == 24 * P);
    assert!(offset_of!(IbexJsiFastView, active_vm_ptr) == 25 * P);
    assert!(offset_of!(IbexJsiFastView, cb_depth_ptr) == 26 * P);
    assert!(offset_of!(IbexJsiFastView, heap_oom_ptr) == 27 * P);
    assert!(offset_of!(IbexJsiFastView, heap_corrupt_ptr) == 28 * P);
    assert!(offset_of!(IbexJsiFastView, atoms_oom_ptr) == 29 * P);
    assert!(offset_of!(IbexJsiFastView, remembered_overflow_ptr) == 30 * P);
    assert!(offset_of!(IbexJsiFastView, uint8_array_proto_ptr) == 31 * P);
    assert!(offset_of!(IbexJsiFastView, native_state_slots_ptr) == 32 * P);
    assert!(offset_of!(IbexJsiFastView, native_state_slots_len_ptr) == 33 * P);
    assert!(offset_of!(IbexJsiFastView, fallback_native_state_count_ptr) == 34 * P);
    assert!(offset_of!(IbexJsiFastView, default_obj_shape) == 35 * P);
    assert!(offset_of!(IbexJsiFastView, then_encoded_atom) == 35 * P + 4);
    assert!(offset_of!(IbexJsiFastView, global_slot_idx) == 35 * P + 8);
    assert!(offset_of!(IbexJsiFastView, _pad) == 35 * P + 12);
};

#[inline(always)]
fn can_nursery_bump_fast(vm: &Vm) -> bool {
    !vm.heap.gc_stress && !vm.heap.is_poisoned() && !vm.heap.remembered_overflow
}

#[inline(always)]
fn try_bump_object(vm: &mut Vm, proto: HeapPtr32, root_shape: u32) -> Option<HeapPtr32> {
    if !can_nursery_bump_fast(vm) {
        return None;
    }
    let sz = object_size(4) as u32;
    let off = vm.state.nursery_ptr;
    let next = off.checked_add(sz)?;
    if next > vm.state.nursery_end {
        return None;
    }
    vm.state.nursery_ptr = next;
    vm.heap.nursery_ptr = next;
    let ptr = HeapPtr32::new(off);
    unsafe {
        let raw = vm.state.cage_base.add(off as usize);
        let obj = raw as *mut ObjectCell;
        (*obj).header = CellHeader::new(CellKind::Object, 0, 4, root_shape);
        (*obj).overflow = HeapPtr32::NULL;
        (*obj).proto = proto;
        let slots = raw.add(size_of::<ObjectCell>()) as *mut u64;
        let pair = (SmallValue::EMPTY.0 as u64) | ((SmallValue::EMPTY.0 as u64) << 32);
        *slots = pair;
        *slots.add(1) = pair;
    }
    Some(ptr)
}

#[inline(always)]
fn try_bump_inline_bigint(vm: &mut Vm, i: i64) -> Option<HeapPtr32> {
    if !can_nursery_bump_fast(vm) {
        return None;
    }
    let sz = size_of::<BigIntCell>() as u32;
    let off = vm.state.nursery_ptr;
    let next = off.checked_add(sz)?;
    if next > vm.state.nursery_end {
        return None;
    }
    vm.state.nursery_ptr = next;
    vm.heap.nursery_ptr = next;
    let ptr = HeapPtr32::new(off);
    unsafe {
        let cell = vm.state.cage_base.add(off as usize) as *mut BigIntCell;
        (*cell).header = CellHeader::new(CellKind::BigInt, 0, 0, 0);
        (*cell).inline_i64 = i;
        (*cell).ept_handle = 0;
        (*cell).ept_pad = 0;
    }
    Some(ptr)
}

/// Returns `true` iff `ptr` is a plain mutable `ArrayCell` that can bypass full ES property
/// lookup: not frozen, no auxiliary `props` object (so extensible, writable `length`, and no
/// per-index non-writable/accessor descriptors), and optionally an unmodified standard prototype
/// chain (needed when adding new indices).
#[inline]
pub(crate) fn is_fast_mutable_array(vm: &Vm, ptr: HeapPtr32, check_proto_chain: bool) -> bool {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *raw.cast::<CellHeader>() };
    if hdr.kind() != Some(CellKind::Array) || hdr.is_frozen_cell() {
        return false;
    }
    let cell = unsafe { &*raw.cast::<ArrayCell>() };
    if !cell.props.is_null() {
        return false;
    }
    if check_proto_chain {
        let ap = vm.roots.intrinsics.array_proto;
        let op = vm.roots.intrinsics.object_proto;
        if cell.proto != ap {
            return false;
        }
        let ap_obj = unsafe { &*(vm.heap.ptr_to_raw(ap) as *const ObjectCell) };
        if ap_obj.proto != op || vm.shapes.has_accessor(ap_obj.header.extra) {
            return false;
        }
        let op_obj = unsafe { &*(vm.heap.ptr_to_raw(op) as *const ObjectCell) };
        if !op_obj.proto.is_null() || vm.shapes.has_accessor(op_obj.header.extra) {
            return false;
        }
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_runtime_fast_view(
    rt: *const IbexJsiRuntime,
) -> *const IbexJsiFastView {
    if rt.is_null() {
        return std::ptr::null();
    }
    let rt = unsafe { &*rt };
    rt.sync_fast_view_roots();
    rt.fast_view.get().cast_const()
}

/// Pre-pin `count` `HostRoot` slots initialized to `Value::UNDEFINED` in one call.
/// Never triggers GC; updates `fast_view.host_roots_ptr` and `host_roots_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_alloc_root_slots(
    rt: *mut IbexJsiRuntime,
    out_handles: *mut IbexJsiHandle,
    count: usize,
) -> usize {
    if rt.is_null() || out_handles.is_null() || count == 0 {
        return 0;
    }
    let rt = unsafe { &*rt };
    let out = unsafe { std::slice::from_raw_parts_mut(out_handles, count) };
    rt.alloc_root_slots(out)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_object_create(
    rt: *mut IbexJsiRuntime,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    if rt.sink.has_pending() {
        rt.drain_released_handles();
    }
    let vm = rt.vm_mut();
    let proto = vm.roots.intrinsics.object_proto;
    let root_shape = vm.shapes.root_shape_id();
    if let Some(ptr) = try_bump_object(vm, proto, root_shape) {
        unsafe { *out_raw = Value::from_object(ptr).raw() };
        return IBEX_JSI_OK;
    }
    match alloc_object_with_proto(vm, proto, 4) {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_object(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => {
            if rt.try_reclaim_before_oom() {
                let vm = rt.vm_mut();
                let proto = vm.roots.intrinsics.object_proto;
                if let Ok(ptr) = alloc_object_with_proto(vm, proto, 4) {
                    unsafe { *out_raw = Value::from_object(ptr).raw() };
                    return IBEX_JSI_OK;
                }
            }
            unsafe { set_native_error(err, "Out of memory allocating object") }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_object_create_with_proto(
    rt: *mut IbexJsiRuntime,
    proto_raw: u64,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let proto_val = Value(proto_raw);
    let proto_ptr = if proto_val.is_null() {
        HeapPtr32::NULL
    } else if proto_val.is_object() {
        proto_val.as_ptr().unwrap()
    } else {
        let js_err = rt
            .vm_mut()
            .make_type_error("Object prototype may only be an Object or null");
        return unsafe { set_js_error(rt, err, js_err) };
    };

    let vm = rt.vm_mut();
    let gc_gen = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
    let cached_shape = if proto_ptr.is_null() {
        Some(root_shape_for_proto(vm, HeapPtr32::NULL))
    } else if proto_ptr == vm.roots.intrinsics.object_proto {
        Some(vm.shapes.root_shape_id())
    } else if rt.cached_proto_gc.get() == gc_gen && rt.cached_proto_ptr.get() == proto_ptr.raw() {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(proto_ptr) as *const CellHeader) };
        let marked = if hdr.kind() == Some(CellKind::Object) {
            vm.shapes.is_proto(hdr.extra)
        } else {
            (hdr.meta & ibex_heap::FLAG_CELL_IS_PROTO) != 0
        };
        if marked {
            Some(rt.cached_proto_shape.get())
        } else {
            None
        }
    } else {
        None
    };

    let root_shape = if let Some(sh) = cached_shape {
        sh
    } else {
        let sh = root_shape_for_proto(vm, proto_ptr);
        if !proto_ptr.is_null() && proto_ptr != vm.roots.intrinsics.object_proto {
            mark_as_prototype_chain(vm, proto_ptr);
            rt.cached_proto_ptr.set(proto_ptr.raw());
            rt.cached_proto_shape.set(sh);
            rt.cached_proto_gc.set(gc_gen);
        }
        sh
    };

    if let Some(ptr) = try_bump_object(vm, proto_ptr, root_shape) {
        unsafe { *out_raw = Value::from_object(ptr).raw() };
        return IBEX_JSI_OK;
    }

    match alloc_object_with_proto(vm, proto_ptr, 4) {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_object(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating object") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_bigint_from_i64(
    rt: *mut IbexJsiRuntime,
    val: i64,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    if let Some(ptr) = try_bump_inline_bigint(vm, val) {
        unsafe { *out_raw = Value::from_bigint(ptr).raw() };
        return IBEX_JSI_OK;
    }
    match vm.alloc_gc(size_of::<BigIntCell>()) {
        Ok(ptr) => {
            unsafe {
                let cell = vm.heap.ptr_to_raw(ptr) as *mut BigIntCell;
                (*cell).header = CellHeader::new(CellKind::BigInt, 0, 0, 0);
                (*cell).inline_i64 = val;
                (*cell).ept_handle = 0;
                (*cell).ept_pad = 0;
                *out_raw = Value::from_bigint(ptr).raw();
            }
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating BigInt") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_bigint_from_u64(
    rt: *mut IbexJsiRuntime,
    val: u64,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    if val <= i64::MAX as u64 {
        return unsafe { ibex_jsi_fast_bigint_from_i64(rt, val as i64, out_raw, err) };
    }
    let rt = unsafe { &*rt };
    match alloc_bigint(rt.vm_mut(), &BigIntVal::from_u64(val)) {
        Ok(v) => {
            unsafe { *out_raw = v.raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating BigInt") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_string_from_ascii(
    rt: *mut IbexJsiRuntime,
    data: *const c_char,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }
    };
    let vm = rt.vm_mut();
    let res = if ibex_vm::string::is_all_ascii(bytes) {
        // SAFETY: `is_all_ascii(bytes)` verified every byte is `< 0x80`.
        unsafe { vm.alloc_pure_ascii_fast(bytes) }
    } else {
        vm.alloc_ascii_fast(bytes)
    };
    match res {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_string(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating ASCII string") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_string_from_utf8(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    match alloc_js_str_utf8(rt.vm_mut(), bytes) {
        Ok(val) => {
            unsafe { *out_raw = val.raw() };
            IBEX_JSI_OK
        }
        Err(msg) => unsafe { set_native_error(err, &msg) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_string_from_utf16(
    rt: *mut IbexJsiRuntime,
    data: *const u16,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let units = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    match string_es2024::alloc_utf16_units(rt.vm_mut(), units) {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_string(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_create(
    rt: *mut IbexJsiRuntime,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    match alloc_array_filled_undefined(rt.vm_mut(), len) {
        Ok(arr) => {
            unsafe { *out_raw = Value::from_object(arr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating Array") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_push_raw(
    rt: *mut IbexJsiRuntime,
    arr_raw: u64,
    elems_raw: *const u64,
    count: usize,
    out_len: *mut usize,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let arr_val = Value(arr_raw);
    let vals: &[Value] = if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(elems_raw.cast::<Value>(), count) }
    };
    if let Some(ptr) = arr_val.as_ptr().filter(|_| arr_val.is_object()) {
        let vm = rt.vm_ref();
        if is_fast_mutable_array(vm, ptr, true)
            && (array_len(vm, ptr) as u64).saturating_add(count as u64) <= u32::MAX as u64
        {
            return match array_push_slice(rt.vm_mut(), ptr, vals) {
                Ok(len) => {
                    unsafe { *out_len = len };
                    IBEX_JSI_OK
                }
                Err(_) => unsafe { set_native_error(err, "Out of memory pushing to Array") },
            };
        }
    }
    match ibex_vm::builtins::call_builtin(
        rt.vm_mut(),
        ibex_vm::builtins::BuiltinId::ArrayPush,
        arr_val,
        vals,
        0,
    ) {
        Ok(v) => {
            let n = v.as_f64().unwrap_or(0.0);
            unsafe { *out_len = if n > 0.0 { n as usize } else { 0 } };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_set_raw(
    rt: *mut IbexJsiRuntime,
    arr_raw: u64,
    idx: usize,
    val_raw: u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let arr_val = Value(arr_raw);
    let elem = Value(val_raw);
    if let Some(ptr) = arr_val.as_ptr().filter(|_| arr_val.is_object()) {
        let vm = rt.vm_ref();
        if idx < u32::MAX as usize && is_fast_mutable_array(vm, ptr, false) {
            let cur_len = array_len(vm, ptr);
            let adding = idx >= cur_len || !array_has(vm, ptr, idx);
            if idx <= cur_len && (!adding || is_fast_mutable_array(vm, ptr, true)) {
                return match array_set(rt.vm_mut(), ptr, idx, elem) {
                    Ok(()) => IBEX_JSI_OK,
                    Err(_) => unsafe { set_native_error(err, "Out of memory in array_set") },
                };
            }
        }
    }
    let vm = rt.vm_mut();
    let mut scope = vm.root_scope();
    let h_obj = scope.root(arr_val);
    let h_val = scope.root(elem);
    let res = match ibex_vm::to_property_key_atom(scope.vm(), Value::from_f64(idx as f64)) {
        Ok(atom) => {
            let o_live = scope.get(h_obj);
            let v_live = scope.get(h_val);
            put_prop_with_ic(scope.vm(), o_live, atom, v_live, None)
        }
        Err(e) => Err(e),
    };
    drop(scope);
    match res {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_get_raw(
    rt: *mut IbexJsiRuntime,
    arr_raw: u64,
    idx: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let arr_val = Value(arr_raw);
    {
        let vm = rt.vm_ref();
        if let Some(ptr) = arr_val.as_ptr().filter(|_| arr_val.is_object()) {
            let raw = vm.heap.ptr_to_raw(ptr);
            let hdr = unsafe { *raw.cast::<CellHeader>() };
            if hdr.kind() == Some(CellKind::Array) {
                let cell = unsafe { &*raw.cast::<ArrayCell>() };
                if cell.props.is_null() && array_has(vm, ptr, idx) {
                    unsafe { *out_raw = array_get(vm, ptr, idx).raw() };
                    return IBEX_JSI_OK;
                }
            }
        }
    }
    let vm = rt.vm_mut();
    let mut scope = vm.root_scope();
    let h_obj = scope.root(arr_val);
    let res = match ibex_vm::to_property_key_atom(scope.vm(), Value::from_f64(idx as f64)) {
        Ok(atom) => {
            let o_live = scope.get(h_obj);
            get_prop_result(scope.vm(), o_live, atom, None)
        }
        Err(e) => Err(e),
    };
    drop(scope);
    match res {
        Ok(v) => {
            unsafe { *out_raw = v.raw() };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[inline]
fn record_own_object_ic(
    vm: &Vm,
    obj_val: Value,
    atom: u32,
    out_ic_shape: *mut u32,
    out_ic_slot: *mut u32,
) {
    if out_ic_shape.is_null() || out_ic_slot.is_null() || !obj_val.is_object() {
        return;
    }
    let Some(ptr) = obj_val.as_ptr() else {
        return;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return;
    }
    let shape_id = hdr.extra;
    if shape_id == 0 || vm.shapes.is_dict(shape_id) {
        return;
    }
    if let Some(desc) = vm.shapes.lookup(shape_id, atom)
        && (desc.attrs & PROP_ACCESSOR) == 0
        && desc.slot <= 0xFFFE
    {
        let writable_bit =
            if (desc.attrs & PROP_WRITABLE) != 0 && !vm.shapes.is_proto(shape_id) {
                1u32 << 16
            } else {
                0
            };
        unsafe {
            *out_ic_shape = shape_id;
            *out_ic_slot = desc.slot | writable_bit;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_get_prop_atom_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    encoded_atom: u32,
    out_raw: *mut u64,
    out_ic_shape: *mut u32,
    out_ic_slot: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let atom = encoded_atom - 1;
    let obj_val = Value(obj_raw);
    let vm = rt.vm_mut();
    record_own_object_ic(vm, obj_val, atom, out_ic_shape, out_ic_slot);
    match get_prop_result(vm, obj_val, atom, None) {
        Ok(v) => {
            unsafe { *out_raw = v.raw() };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_set_prop_atom_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    encoded_atom: u32,
    val_raw: u64,
    out_ic_shape: *mut u32,
    out_ic_slot: *mut u32,
    out_add_from: *mut u32,
    out_add_to: *mut u32,
    out_add_slot: *mut u32,
    out_add_epoch: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let atom = encoded_atom - 1;
    let obj_val = Value(obj_raw);
    let vm = rt.vm_mut();
    let gc_before = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
    let mut pic = Pic4::default();
    let res = if !out_add_from.is_null() {
        put_prop_with_ic(vm, obj_val, atom, Value(val_raw), Some(&mut pic))
    } else {
        put_prop_with_ic(vm, obj_val, atom, Value(val_raw), None)
    };
    match res {
        Ok(()) => {
            let vm_after = rt.vm_ref();
            if !out_add_from.is_null() {
                let e = pic.entries[0];
                let kind = e.kind_epoch & 0xff;
                if e.shape_id != 0
                    && (kind == PIC_ADD_INLINE || kind == PIC_ADD_OVERFLOW)
                    && e.slot <= 0xFFFE
                {
                    unsafe {
                        *out_add_from = e.shape_id;
                        *out_add_to = e.aux_u32;
                        *out_add_slot = e.slot;
                        *out_add_epoch = vm_after.shapes.proto_epoch;
                    }
                }
            }
            if vm_after.heap.minor_gcs.wrapping_add(vm_after.heap.major_gcs) == gc_before {
                record_own_object_ic(vm_after, obj_val, atom, out_ic_shape, out_ic_slot);
            }
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

/// Returns current `proto_epoch` when `Array.prototype` and `Object.prototype` have standard
/// prototype chain with zero accessors (so dense array `push` in C++ is ES-spec-equivalent),
/// or `0` otherwise.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_proto_clean_epoch(
    rt: *const IbexJsiRuntime,
) -> u32 {
    if rt.is_null() {
        return 0;
    }
    let vm = unsafe { &*rt }.vm_ref();
    let ep = vm.shapes.proto_epoch;
    if ep == 0 {
        return 0;
    }
    let ap = vm.roots.intrinsics.array_proto;
    let op = vm.roots.intrinsics.object_proto;
    if ap.is_null() || op.is_null() {
        return 0;
    }
    let ap_obj = unsafe { &*(vm.heap.ptr_to_raw(ap) as *const ObjectCell) };
    if ap_obj.proto != op || vm.shapes.has_accessor(ap_obj.header.extra) {
        return 0;
    }
    let op_obj = unsafe { &*(vm.heap.ptr_to_raw(op) as *const ObjectCell) };
    if !op_obj.proto.is_null() || vm.shapes.has_accessor(op_obj.header.extra) {
        return 0;
    }
    ep
}

fn proto_has_no_enumerable_props(vm: &Vm, ptr: HeapPtr32, expected_proto: HeapPtr32) -> bool {
    if ptr.is_null() {
        return false;
    }
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return false;
    }
    let obj = unsafe { &*(raw as *const ObjectCell) };
    if obj.proto != expected_proto {
        return false;
    }
    let shape_id = hdr.extra;
    vm.shapes
        .own_keys_in_order(shape_id)
        .into_iter()
        .all(|(atom, desc)| {
            (desc.attrs & PROP_ENUMERABLE) == 0 || vm.roots.atoms.symbol_for_atom(atom).is_some()
        })
}

/// Validates that `Object.prototype`, `Map.prototype`, and `Set.prototype` have standard chains
/// and zero enumerable own string properties, returning current `proto_epoch` and proto offsets.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_empty_for_in_info(
    rt: *const IbexJsiRuntime,
    out_epoch: *mut u32,
    out_map_proto: *mut u32,
    out_set_proto: *mut u32,
) -> bool {
    if rt.is_null() || out_epoch.is_null() || out_map_proto.is_null() || out_set_proto.is_null() {
        return false;
    }
    let vm = unsafe { &*rt }.vm_ref();
    let ep = vm.shapes.proto_epoch;
    if ep == 0 {
        return false;
    }
    let op = vm.roots.intrinsics.object_proto;
    let mp = vm.roots.intrinsics.map_proto;
    let sp = vm.roots.intrinsics.set_proto;
    if !proto_has_no_enumerable_props(vm, op, HeapPtr32::NULL) {
        return false;
    }
    let map_ok = proto_has_no_enumerable_props(vm, mp, op);
    let set_ok = proto_has_no_enumerable_props(vm, sp, op);
    unsafe {
        *out_epoch = ep;
        *out_map_proto = if map_ok { mp.raw() } else { 0 };
        *out_set_proto = if set_ok { sp.raw() } else { 0 };
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_promise_then_slot(
    rt: *mut IbexJsiRuntime,
    out_epoch: *mut u32,
    out_slot: *mut u32,
) -> bool {
    if rt.is_null() || out_epoch.is_null() || out_slot.is_null() {
        return false;
    }
    let vm = unsafe { &*rt }.vm_ref();
    let pp = vm.roots.intrinsics.promise_proto;
    if pp.is_null() {
        return false;
    }
    let psh = unsafe { (*(vm.heap.ptr_to_raw(pp) as *const ObjectCell)).header.extra };
    if vm.shapes.is_dict(psh) {
        return false;
    }
    if let Some(desc) = vm.shapes.lookup(psh, vm.wk.then)
        && (desc.attrs & PROP_ACCESSOR) == 0
    {
        unsafe {
            *out_epoch = vm.shapes.proto_epoch;
            *out_slot = desc.slot;
        }
        return true;
    }
    false
}

#[inline]
fn eligible_miss_object_ic(vm: &Vm, obj_val: Value) -> Option<(u32, u32)> {
    let ptr = obj_val.as_ptr().filter(|_| obj_val.is_object())?;
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    let shape_id = hdr.extra;
    let ep = vm.shapes.proto_epoch;
    let prim_atom = vm.roots.atoms.lookup_internal(ibex_vm::es2024_ops::PRIM_VALUE_KEY);
    let is_special = |sh: u32| {
        vm.shapes.is_iterator(sh)
            || prim_atom.is_some_and(|pa| vm.shapes.lookup(sh, pa).is_some())
    };
    if hdr.kind() != Some(CellKind::Object)
        || shape_id == 0
        || ep == 0
        || vm.shapes.is_dict(shape_id)
        || is_special(shape_id)
    {
        return None;
    }
    // Only cache negative misses when every prototype along the chain is a plain `ObjectCell`
    // marked `is_proto` (neither shared iterator nor boxed primitive), guaranteeing no guest trap
    // runs during lookup and any future prototype mutation bumps `proto_epoch`.
    let mut proto = unsafe { (*(raw as *const ObjectCell)).proto };
    for _ in 0..32 {
        if proto.is_null() {
            return Some((shape_id, ep));
        }
        let praw = vm.heap.ptr_to_raw(proto);
        let phdr = unsafe { *(praw as *const CellHeader) };
        if phdr.kind() != Some(CellKind::Object)
            || !vm.shapes.is_proto(phdr.extra)
            || is_special(phdr.extra)
        {
            return None;
        }
        proto = unsafe { (*(praw as *const ObjectCell)).proto };
    }
    None
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_has_prop_atom_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    encoded_atom: u32,
    out: *mut bool,
    out_ic_shape: *mut u32,
    out_ic_slot: *mut u32,
    out_miss_shape: *mut u32,
    out_miss_epoch: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let atom = encoded_atom - 1;
    let obj_val = Value(obj_raw);
    let vm = rt.vm_mut();
    let gc_before = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
    let pre_miss = (!out_miss_shape.is_null() && !out_miss_epoch.is_null())
        .then(|| eligible_miss_object_ic(vm, obj_val))
        .flatten();
    match has_prop_result(vm, obj_val, atom) {
        Ok(has) => {
            unsafe { *out = has };
            let vm_after = rt.vm_ref();
            if vm_after.heap.minor_gcs.wrapping_add(vm_after.heap.major_gcs) == gc_before {
                if has {
                    record_own_object_ic(vm_after, obj_val, atom, out_ic_shape, out_ic_slot);
                } else if let Some((shape_before, epoch_before)) = pre_miss
                    && vm_after.shapes.proto_epoch == epoch_before
                    && let Some(ptr) = obj_val.as_ptr()
                {
                    let hdr = unsafe { *(vm_after.heap.ptr_to_raw(ptr) as *const CellHeader) };
                    if hdr.kind() == Some(CellKind::Object)
                        && hdr.extra == shape_before
                        && vm_after.shapes.lookup(shape_before, atom).is_none()
                    {
                        unsafe {
                            *out_miss_shape = shape_before;
                            *out_miss_epoch = epoch_before;
                        }
                    }
                }
            }
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_get_prop_val_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    key_raw: u64,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    let mut scope = vm.root_scope();
    let h_obj = scope.root(Value(obj_raw));
    let res = match ibex_vm::to_property_key_atom(scope.vm(), Value(key_raw)) {
        Ok(atom) => {
            let o_live = scope.get(h_obj);
            get_prop_result(scope.vm(), o_live, atom, None)
        }
        Err(e) => Err(e),
    };
    drop(scope);
    match res {
        Ok(v) => {
            unsafe { *out_raw = v.raw() };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_set_prop_val_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    key_raw: u64,
    val_raw: u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    let mut scope = vm.root_scope();
    let h_obj = scope.root(Value(obj_raw));
    let h_val = scope.root(Value(val_raw));
    let res = match ibex_vm::to_property_key_atom(scope.vm(), Value(key_raw)) {
        Ok(atom) => {
            let o_live = scope.get(h_obj);
            let v_live = scope.get(h_val);
            put_prop_with_ic(scope.vm(), o_live, atom, v_live, None)
        }
        Err(e) => Err(e),
    };
    drop(scope);
    match res {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_function_call_raw(
    rt: *mut IbexJsiRuntime,
    func_raw: u64,
    this_raw: u64,
    args_raw: *const u64,
    count: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let args: &[Value] = if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args_raw.cast::<Value>(), count) }
    };
    match rt.vm_mut().call_value(Value(func_raw), Value(this_raw), args) {
        Ok(v) => {
            unsafe { *out_raw = rt.finish_raw_turn_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_function_call_raw3(
    rt: *mut IbexJsiRuntime,
    func_raw: u64,
    this_raw: u64,
    a0: u64,
    a1: u64,
    a2: u64,
    count: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let buf = [Value(a0), Value(a1), Value(a2)];
    let n = count.min(3);
    let callee = Value(func_raw);
    let vm = rt.vm_mut();
    // 1-opcode (`RetUndef` / `Ret`) and 2-opcode numeric leaf (`Add`/`Sub`/`Mul`/`Div` + `Ret`)
    // verified top-level closure shortcut, matching `Vm::try_call_verified_closure_fast` guards
    // without C dispatch setup overhead.
    if vm.roots.active_frames == 0
        && vm.state.fuel_remaining_u64 == u64::MAX
        && !vm.heap.gc_stress
        && !vm.memory_exhausted()
        && vm.profiler.is_none()
        && let Some(ptr) = callee.as_ptr().filter(|_| callee.is_object())
    {
        let raw_cell = vm.heap.ptr_to_raw(ptr);
        let hdr = unsafe { *raw_cell.cast::<CellHeader>() };
        if hdr.kind() == Some(CellKind::Closure) {
            let cl = unsafe { &*raw_cell.cast::<ibex_heap::ClosureCell>() };
            let fn_id = cl.header.extra as usize;
            let mod_id = cl.module_id as usize;
            if let Some(m) = vm.modules.get(mod_id)
                && let Some(fm) = m.funcs.get(fn_id)
                && (fm.flags
                    & (ibex_bc::FUNC_FLAG_CLASS_CTOR
                        | ibex_bc::FUNC_FLAG_ASYNC
                        | ibex_bc::FUNC_FLAG_GENERATOR))
                    == 0
                && !fm.code.is_null()
                && fm.aot_fn.is_none()
            {
                let op0 = unsafe { *fm.code };
                if op0 == ibex_bc::Opcode::RetUndef as u8 {
                    vm.state.status = ibex_vm::abi::DISPATCH_OK;
                    unsafe { *out_raw = Value::UNDEFINED.raw() };
                    return IBEX_JSI_OK;
                }
                if op0 == ibex_bc::Opcode::Ret as u8 {
                    let src = unsafe { *fm.code.add(1) as usize };
                    if src < fm.num_regs as usize {
                        let ret = if src < n { buf[src] } else { Value::UNDEFINED };
                        vm.state.status = ibex_vm::abi::DISPATCH_OK;
                        unsafe { *out_raw = ret.raw() };
                        return IBEX_JSI_OK;
                    }
                }
                // All 8 opcodes `Add..=DivN` (`0x10..=0x17`) are 4-byte non-terminators, so
                // verified bytecode guarantees a following instruction at byte offset 4.
                if (ibex_bc::Opcode::Add as u8..=ibex_bc::Opcode::DivN as u8).contains(&op0) {
                    let op1 = unsafe { *fm.code.add(4) };
                    if op1 == ibex_bc::Opcode::Ret as u8 {
                        let dst = unsafe { *fm.code.add(1) };
                        let ret_src = unsafe { *fm.code.add(5) };
                        if ret_src == dst {
                            let lhs = unsafe { *fm.code.add(2) as usize };
                            let rhs = unsafe { *fm.code.add(3) as usize };
                            let lv = if lhs < n { buf[lhs] } else { Value::UNDEFINED };
                            let rv = if rhs < n { buf[rhs] } else { Value::UNDEFINED };
                            if let (Some(l), Some(r)) = (lv.as_f64(), rv.as_f64()) {
                                let res = match op0 {
                                    x if x == ibex_bc::Opcode::Add as u8
                                        || x == ibex_bc::Opcode::AddN as u8 =>
                                    {
                                        l + r
                                    }
                                    x if x == ibex_bc::Opcode::Sub as u8
                                        || x == ibex_bc::Opcode::SubN as u8 =>
                                    {
                                        l - r
                                    }
                                    x if x == ibex_bc::Opcode::Mul as u8
                                        || x == ibex_bc::Opcode::MulN as u8 =>
                                    {
                                        l * r
                                    }
                                    _ => l / r,
                                };
                                vm.state.status = ibex_vm::abi::DISPATCH_OK;
                                unsafe { *out_raw = Value::from_f64(res).raw() };
                                return IBEX_JSI_OK;
                            }
                        }
                    }
                }
            }
        }
    }
    match vm.call_value(callee, Value(this_raw), &buf[..n]) {
        Ok(v) => {
            unsafe { *out_raw = rt.finish_raw_turn_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_function_call_ctor_raw(
    rt: *mut IbexJsiRuntime,
    func_raw: u64,
    args_raw: *const u64,
    count: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let args: &[Value] = if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args_raw.cast::<Value>(), count) }
    };
    match construct_value(rt.vm_mut(), Value(func_raw), args) {
        Ok(v) => {
            unsafe { *out_raw = rt.finish_raw_turn_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_uint8_array_create(
    rt: *mut IbexJsiRuntime,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    match ta::alloc_typed_array(rt.vm_mut(), TypedArrayKind::Uint8, len) {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_object(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating Uint8Array") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_uint8_array_create_from_buffer_raw(
    rt: *mut IbexJsiRuntime,
    ab_raw: u64,
    offset: usize,
    len: usize,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_raw.is_null() {
        return unsafe {
            set_native_error(err, "Invalid argument to fast_uint8_array_create_from_buffer_raw")
        };
    }
    let rt = unsafe { &*rt };
    let ab_val = Value(ab_raw);
    let Some(ab_ptr) = ab_val.as_ptr().filter(|_| ab_val.is_object()) else {
        return unsafe { set_native_error(err, "Handle is not an ArrayBuffer") };
    };
    let vm = rt.vm_ref();
    let raw = vm.heap.ptr_to_raw(ab_ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::ArrayBuffer) {
        return unsafe { set_native_error(err, "Handle is not an ArrayBuffer") };
    }
    let total = hdr.extra as usize;
    if offset.checked_add(len).is_none_or(|end| end > total) {
        let js_err = rt
            .vm_mut()
            .make_range_error("Invalid Uint8Array offset/length for ArrayBuffer");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    match ta::alloc_typed_array_view(rt.vm_mut(), TypedArrayKind::Uint8, ab_ptr, offset, len) {
        Ok(ptr) => {
            unsafe { *out_raw = Value::from_object(ptr).raw() };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating Uint8Array view") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_instance_of_raw(
    rt: *mut IbexJsiRuntime,
    obj_raw: u64,
    ctor_raw: u64,
    out: *mut bool,
    out_rprops_off: *mut u32,
    out_rprops_shape: *mut u32,
    out_proto_slot: *mut u32,
    out_epoch: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    let gc_before = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
    match es2024_instanceof(vm, Value(obj_raw), Value(ctor_raw)) {
        Ok(res) => {
            unsafe { *out = res };
            if !out_rprops_off.is_null()
                && !out_rprops_shape.is_null()
                && !out_proto_slot.is_null()
                && !out_epoch.is_null()
            {
                let vm_after = rt.vm_ref();
                if vm_after.heap.minor_gcs.wrapping_add(vm_after.heap.major_gcs) == gc_before
                    && let Some(rptr) = Value(ctor_raw).as_ptr().filter(|_| Value(ctor_raw).is_object())
                {
                    let rraw = vm_after.heap.ptr_to_raw(rptr);
                    let rhdr = unsafe { *(rraw as *const CellHeader) };
                    let pair = match rhdr.kind() {
                        Some(CellKind::Closure) => unsafe {
                            let c = &*(rraw as *const ibex_heap::ClosureCell);
                            Some((c.proto, c.props))
                        },
                        Some(CellKind::NativeFn)
                            if rhdr.extra != BuiltinId::BoundCallback as u32 =>
                        unsafe {
                            let n = &*(rraw as *const NativeFnCell);
                            Some((n.proto, n.props))
                        },
                        _ => None,
                    };
                    if let Some((rproto, rprops)) = pair
                        && !rproto.is_null()
                        && !rprops.is_null()
                    {
                        let phdr =
                            unsafe { *(vm_after.heap.ptr_to_raw(rprops) as *const CellHeader) };
                        if phdr.kind() == Some(CellKind::Object) {
                            let psh = phdr.extra;
                            let idx = (psh.wrapping_mul(2654435761) as usize)
                                & (INSTANCEOF_CACHE_LEN - 1);
                            let e = vm_after.caches.instanceof_cache[idx];
                            if e.rhs_props_shape == psh
                                && e.proto_epoch == vm_after.shapes.proto_epoch
                                && e.rhs_proto == rproto.raw()
                            {
                                let target =
                                    read_own_slot(vm_after, rprops, u32::from(e.proto_slot));
                                if target.is_object() {
                                    unsafe {
                                        *out_rprops_off = rprops.raw();
                                        *out_rprops_shape = psh;
                                        *out_proto_slot = u32::from(e.proto_slot);
                                        *out_epoch = vm_after.shapes.proto_epoch;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_register_root_slab(
    rt: *mut IbexJsiRuntime,
    base: *mut u64,
    count: usize,
    stride: usize,
) -> u32 {
    if rt.is_null() || base.is_null() || count == 0 || stride < std::mem::size_of::<Value>() {
        return u32::MAX;
    }
    let rt = unsafe { &*rt };
    let id = unsafe {
        rt.vm_mut()
            .register_ext_root_slab(base.cast::<Value>(), count, stride)
    };
    id as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_register_cb_slab(
    rt: *mut IbexJsiRuntime,
    base: *mut u64,
    count: usize,
    stride: usize,
) -> u32 {
    if rt.is_null() || base.is_null() || count == 0 || stride < std::mem::size_of::<Value>() {
        return u32::MAX;
    }
    let rt = unsafe { &*rt };
    let id = unsafe {
        rt.vm_mut()
            .register_ext_root_slab(base.cast::<Value>(), count, stride)
    };
    rt.cb_slab_base.set(base.cast::<u8>());
    rt.cb_slab_count.set(count);
    rt.cb_slab_stride.set(stride);
    id as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_clear_root_slabs(rt: *mut IbexJsiRuntime) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    rt.cb_slab_base.set(std::ptr::null_mut());
    rt.cb_slab_count.set(0);
    rt.vm_mut().clear_ext_root_slabs();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_take_handle_raw(
    rt: *mut IbexJsiRuntime,
    handle: IbexJsiHandle,
) -> u64 {
    if rt.is_null() || handle == 0 {
        return Value::UNDEFINED.raw();
    }
    let rt = unsafe { &*rt };
    let raw = rt.read_handle(handle).unwrap_or(Value::UNDEFINED).raw();
    rt.release_handle_immediate(handle);
    raw
}
