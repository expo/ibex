//! `ArrayBuffer` and `TypedArray` view allocation, indexed access, `subarray`, `set`, and `fill`.
//!
//! Preserves shared `ArrayBuffer` windows (`byte_offset`, `byte_len`, `elem_len`) across
//! constructor buffer views and derived `.subarray(...)` views, and supports TypedArray,
//! ordinary Array, and array-like sources in `TypedArray.prototype.set` including overlapping
//! same-buffer copies.

pub(crate) mod half;

use crate::object::{array_len, get_prop_result, to_int32, value_to_number};
use crate::string::heap_string_to_rust;
use crate::vm::Vm;
use ibex_heap::{
    ArrayBufferCell, CellHeader, CellKind, EPT_KIND_BUFFER, FLAG_AB_RESIZABLE, FLAG_AB_SHARED,
    FLAG_EXTERNAL, FLAG_TA_AUTO_LEN, OutOfMemory, TypedArrayCell, TypedArrayKind,
};
use ibex_value::{HeapPtr32, Value};

#[inline]
pub const fn typed_array_elem_size(kind: TypedArrayKind) -> usize {
    match kind {
        TypedArrayKind::Uint8 | TypedArrayKind::Int8 | TypedArrayKind::Uint8Clamped => 1,
        TypedArrayKind::Int16 | TypedArrayKind::Uint16 | TypedArrayKind::Float16 => 2,
        TypedArrayKind::Int32 | TypedArrayKind::Uint32 | TypedArrayKind::Float32 => 4,
        TypedArrayKind::Float64 | TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => 8,
    }
}

#[inline]
pub const fn is_bigint_typed_array(kind: TypedArrayKind) -> bool {
    matches!(kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64)
}

#[inline]
pub const fn typed_array_kind_from_u16(aux: u16) -> Option<TypedArrayKind> {
    match aux {
        0 => Some(TypedArrayKind::Uint8),
        1 => Some(TypedArrayKind::Int8),
        2 => Some(TypedArrayKind::Uint8Clamped),
        3 => Some(TypedArrayKind::Int16),
        4 => Some(TypedArrayKind::Uint16),
        5 => Some(TypedArrayKind::Int32),
        6 => Some(TypedArrayKind::Uint32),
        7 => Some(TypedArrayKind::Float32),
        8 => Some(TypedArrayKind::Float64),
        9 => Some(TypedArrayKind::BigInt64),
        10 => Some(TypedArrayKind::BigUint64),
        11 => Some(TypedArrayKind::Float16),
        _ => None,
    }
}

#[inline]
pub(crate) fn extra_ta_slot(kind: TypedArrayKind) -> Option<usize> {
    match kind {
        TypedArrayKind::Int8 => Some(0),
        TypedArrayKind::Uint8Clamped => Some(1),
        TypedArrayKind::Int16 => Some(2),
        TypedArrayKind::Uint16 => Some(3),
        TypedArrayKind::Uint32 => Some(4),
        TypedArrayKind::Float32 => Some(5),
        TypedArrayKind::BigInt64 => Some(6),
        TypedArrayKind::BigUint64 => Some(7),
        TypedArrayKind::Float16 => Some(8),
        TypedArrayKind::Uint8 | TypedArrayKind::Int32 | TypedArrayKind::Float64 => None,
    }
}

#[inline]
pub(crate) fn ensure_proto_for_kind(vm: &mut Vm, kind: TypedArrayKind) -> Result<HeapPtr32, OutOfMemory> {
    let p = proto_for_kind(vm, kind);
    if !p.is_null() {
        return Ok(p);
    }
    if let Some(slot) = extra_ta_slot(kind) {
        let _ = crate::subsystems_init::ensure_extra_ta_slot(vm, slot)?;
    }
    Ok(proto_for_kind(vm, kind))
}

#[inline]
pub(crate) fn proto_for_kind(vm: &Vm, kind: TypedArrayKind) -> HeapPtr32 {
    let intr = &vm.roots.intrinsics;
    match kind {
        TypedArrayKind::Uint8 => intr.uint8_array_proto,
        TypedArrayKind::Int8 => intr.extra_ta_protos[0],
        TypedArrayKind::Uint8Clamped => intr.extra_ta_protos[1],
        TypedArrayKind::Int16 => intr.extra_ta_protos[2],
        TypedArrayKind::Uint16 => intr.extra_ta_protos[3],
        TypedArrayKind::Int32 => intr.int32_array_proto,
        TypedArrayKind::Uint32 => intr.extra_ta_protos[4],
        TypedArrayKind::Float16 => intr.extra_ta_protos[8],
        TypedArrayKind::Float32 => intr.extra_ta_protos[5],
        TypedArrayKind::Float64 => intr.float64_array_proto,
        TypedArrayKind::BigInt64 => intr.extra_ta_protos[6],
        TypedArrayKind::BigUint64 => intr.extra_ta_protos[7],
    }
}

pub fn alloc_array_buffer(vm: &mut Vm, byte_len: usize) -> Result<HeapPtr32, OutOfMemory> {
    if vm.heap.is_poisoned() || byte_len > vm.heap.max_heap_bytes {
        vm.heap.latch_oom();
        return Err(OutOfMemory);
    }
    let data = vec![0u8; byte_len].into_boxed_slice();
    alloc_array_buffer_from_box(vm, data)
}

/// Allocate and initialize an empty non-external `ArrayBufferCell` BEFORE allocating an
/// external payload so a GC inside `alloc_gc` can never sweep an unrooted `ext_id`.
fn alloc_empty_ab_cell(vm: &mut Vm) -> Result<HeapPtr32, OutOfMemory> {
    let ptr = vm.alloc_gc(core::mem::size_of::<ArrayBufferCell>())?;
    let ab_proto = vm.roots.intrinsics.array_buffer_proto;
    unsafe {
        *(vm.heap.ptr_to_raw(ptr) as *mut ArrayBufferCell) = ArrayBufferCell {
            header: CellHeader::new(CellKind::ArrayBuffer, 0, 0, 0),
            ext_id: 0,
            proto: ab_proto,
            ept_handle: 0,
            ept_pad: 0,
            props: HeapPtr32::NULL,
            pad: 0,
        };
    }
    Ok(ptr)
}

/// Prepare external headroom BEFORE allocating the `ArrayBufferCell` so any minor GC
/// runs before the cell is born and does not prematurely promote it out of the nursery.
fn prepare_external_for_ab(vm: &mut Vm, byte_len: usize) -> Result<(), OutOfMemory> {
    vm.heap.nursery_ptr = vm.state.nursery_ptr;
    if vm.heap.can_alloc_external_no_gc(byte_len) {
        return Ok(());
    }
    vm.sync_heap_from_state();
    let (minor, major) = (vm.heap.minor_gcs, vm.heap.major_gcs);
    let res = vm.heap.prepare_external(byte_len, &mut vm.roots);
    if vm.heap.minor_gcs != minor || vm.heap.major_gcs != major {
        vm.after_gc_caches(minor, major);
        vm.sync_state_from_heap();
    } else {
        vm.state.nursery_ptr = vm.heap.nursery_ptr;
    }
    res
}

/// Allocate an `ArrayBufferCell` adopting an existing caller-owned `Box<[u8]>` with zero copies.
///
/// @ref LLP 0007#23-framebuffer--ringslab--single-writer-ping-pong-numeric--command-arena — zero-copy buffer adoption
pub fn alloc_array_buffer_from_box(vm: &mut Vm, data: Box<[u8]>) -> Result<HeapPtr32, OutOfMemory> {
    let byte_len = data.len();
    if vm.heap.is_poisoned() || byte_len > u32::MAX as usize || byte_len > vm.heap.max_heap_bytes {
        vm.heap.latch_oom();
        return Err(OutOfMemory);
    }
    prepare_external_for_ab(vm, byte_len)?;
    let ptr = alloc_empty_ab_cell(vm)?;
    let mut scope = vm.root_scope();
    let h_ab = scope.root(Value::from_object(ptr));
    let (ext_id, ept_handle) = {
        let v = scope.vm();
        v.heap.nursery_ptr = v.state.nursery_ptr;
        if v.heap.charged_bytes().saturating_add(byte_len) <= v.heap.max_heap_bytes {
            let res = v.heap.alloc_external(data, EPT_KIND_BUFFER);
            if res.is_err() {
                v.heap.latch_oom();
            }
            v.sync_state_after_external_no_gc();
            res?
        } else {
            v.alloc_external_gc(data, EPT_KIND_BUFFER)?
        }
    };
    let live_ptr = scope.get_ptr(h_ab);
    attach_array_buffer(scope.vm(), live_ptr, ext_id, ept_handle, byte_len);
    Ok(live_ptr)
}

/// Expose an addon's storage without ever adopting it as a Rust allocation.
///
/// # Safety
/// On success the caller must keep the initialized range valid and writable
/// for exclusive VM use until the returned weak token expires or VM shutdown.
///
/// @ref LLP 0019.003#61-native-addons — native buffer ownership
#[cfg(feature = "native-buffers")]
pub unsafe fn alloc_native_array_buffer(
    vm: &mut Vm,
    ptr: *mut u8,
    len: usize,
) -> Result<(HeapPtr32, std::sync::Weak<usize>), OutOfMemory> {
    if ptr.is_null() || len > u32::MAX as usize || len > vm.heap.max_heap_bytes {
        return Err(OutOfMemory);
    }
    prepare_external_for_ab(vm, len)?;
    let ab = alloc_empty_ab_cell(vm)?;
    let mut scope = vm.root_scope();
    let root = scope.root(Value::from_object(ab));
    let (id, handle, token) = {
        let v = scope.vm();
        v.heap.nursery_ptr = v.state.nursery_ptr;
        if v.heap.charged_bytes().saturating_add(len) <= v.heap.max_heap_bytes {
            let res = unsafe { v.heap.alloc_native_external(ptr, len, EPT_KIND_BUFFER) };
            v.sync_state_after_external_no_gc();
            res?
        } else {
            v.sync_heap_from_state();
            let (minor, major) = (v.heap.minor_gcs, v.heap.major_gcs);
            let res =
                unsafe { v.heap.alloc_native_external_gc(ptr, len, EPT_KIND_BUFFER, &mut v.roots) };
            v.sync_after_external(minor, major);
            res?
        }
    };
    let live = scope.get_ptr(root);
    attach_array_buffer(scope.vm(), live, id, handle, len);
    Ok((live, token))
}

fn attach_array_buffer(
    vm: &mut Vm,
    live_ptr: HeapPtr32,
    ext_id: u32,
    ept_handle: u32,
    byte_len: usize,
) {
    unsafe {
        let ab = vm.heap.ptr_to_raw(live_ptr) as *mut ArrayBufferCell;
        (*ab).header = CellHeader::new(CellKind::ArrayBuffer, FLAG_EXTERNAL, 0, byte_len as u32);
        (*ab).ext_id = ext_id;
        (*ab).ept_handle = ept_handle;
    }
    if vm.heap.is_nursery(live_ptr) {
        vm.heap.register_young_external(ext_id);
    }
}

/// Allocate a read-only `ArrayBufferCell` backed by a host-shared `Arc<[u8]>` in O(1) zero-copy.
///
/// Registered strictly under `EPT_KIND_BUFFER_RO` so JS/C/AOT writes fail closed and throw `TypeError`.
///
/// @ref LLP 0007.001#12-design-fail-closed-ept_kind_buffer_ro--strict-read-only-buffers — O(1) read-only shared ArrayBuffer
pub fn alloc_shared_array_buffer(
    vm: &mut Vm,
    data: std::sync::Arc<[u8]>,
) -> Result<HeapPtr32, OutOfMemory> {
    let byte_len = data.len();
    if vm.heap.is_poisoned() || byte_len > vm.heap.max_heap_bytes {
        vm.heap.latch_oom();
        return Err(OutOfMemory);
    }
    let ptr = alloc_empty_ab_cell(vm)?;
    let mut scope = vm.root_scope();
    let h_ab = scope.root(Value::from_object(ptr));
    let v = scope.vm();
    v.sync_heap_from_state();
    let prev_gcs = v.heap.minor_gcs + v.heap.major_gcs;
    let res = v.heap.alloc_external_shared_gc(data, &mut v.roots);
    if v.heap.minor_gcs + v.heap.major_gcs != prev_gcs {
        v.shapes.bump_proto_epoch();
    }
    v.sync_state_from_heap();
    let (ext_id, ept_handle) = res?;
    let live_ptr = scope.get_ptr(h_ab);
    unsafe {
        let ab = scope.vm_ref().heap.ptr_to_raw(live_ptr) as *mut ArrayBufferCell;
        (*ab).header = CellHeader::new(CellKind::ArrayBuffer, FLAG_EXTERNAL, 0, byte_len as u32);
        (*ab).ext_id = ext_id;
        (*ab).ept_handle = ept_handle;
    }
    Ok(live_ptr)
}

/// Allocate a resizable `ArrayBufferCell` backed by `max_byte_len` bytes, initially `byte_len`.
pub fn alloc_resizable_array_buffer(
    vm: &mut Vm,
    byte_len: usize,
    max_byte_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    if vm.heap.is_poisoned() || max_byte_len > vm.heap.max_heap_bytes || byte_len > max_byte_len {
        vm.heap.latch_oom();
        return Err(OutOfMemory);
    }
    let data = vec![0u8; max_byte_len].into_boxed_slice();
    let ptr = alloc_array_buffer_from_box(vm, data)?;
    unsafe {
        let ab = vm.heap.ptr_to_raw(ptr) as *mut ArrayBufferCell;
        (*ab).header = CellHeader::new(
            CellKind::ArrayBuffer,
            FLAG_EXTERNAL | FLAG_AB_RESIZABLE,
            0,
            byte_len as u32,
        );
        (*ab).pad = max_byte_len as u32;
    }
    Ok(ptr)
}

#[inline(always)]
pub fn is_array_buffer_resizable(ab: &ArrayBufferCell) -> bool {
    (ab.header.flags() & FLAG_AB_RESIZABLE) != 0
}

#[inline(always)]
pub fn array_buffer_max_byte_len(ab: &ArrayBufferCell) -> usize {
    if ab.ept_handle == 0 {
        0
    } else if is_array_buffer_resizable(ab) {
        ab.pad as usize
    } else {
        ab.header.extra as usize
    }
}

/// Resolve a kernel-bounds-checked read-only pointer into `ta`'s backing buffer at `elem_byte_off..+nbytes`.
#[inline(always)]
pub(crate) fn ta_resolve_bytes_ro(
    vm: &Vm,
    ta: &TypedArrayCell,
    elem_byte_off: usize,
    nbytes: usize,
) -> Option<*const u8> {
    if ta.buffer.is_null() {
        return None;
    }
    let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
    if ab.header.kind() != Some(CellKind::ArrayBuffer) || ab.ept_handle != ta.ept_handle {
        return None;
    }
    let (buf_ptr, buf_len) = vm.heap.ept.resolve_buffer_ro(ta.ept_handle)?;
    let start = (ta.byte_offset as usize).checked_add(elem_byte_off)?;
    let end = start.checked_add(nbytes)?;
    if end > buf_len {
        return None;
    }
    Some(unsafe { buf_ptr.add(start) })
}

/// Resolve a kernel-bounds-checked writable pointer into `ta`'s backing buffer (fails closed on `EPT_KIND_BUFFER_RO`).
#[inline(always)]
pub(crate) fn ta_resolve_bytes_rw(
    vm: &Vm,
    ta: &TypedArrayCell,
    elem_byte_off: usize,
    nbytes: usize,
) -> Option<*mut u8> {
    if ta.buffer.is_null() {
        return None;
    }
    let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
    if ab.header.kind() != Some(CellKind::ArrayBuffer) || ab.ept_handle != ta.ept_handle {
        return None;
    }
    let (buf_ptr, buf_len) = vm.heap.ept.resolve_buffer_rw(ta.ept_handle)?;
    let start = (ta.byte_offset as usize).checked_add(elem_byte_off)?;
    let end = start.checked_add(nbytes)?;
    if end > buf_len {
        return None;
    }
    Some(unsafe { buf_ptr.add(start) })
}

#[inline]
pub(crate) fn require_typed_array_writable(vm: &mut Vm, ta_ptr: HeapPtr32) -> Result<(), Value> {
    let ept_handle = unsafe { (*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell)).ept_handle };
    if vm.heap.ept.is_readonly_buffer(ept_handle) {
        return Err(vm.make_type_error("Cannot modify read-only shared ArrayBuffer"));
    }
    Ok(())
}

/// Allocate a `TypedArrayCell` viewing `ab_ptr[byte_offset .. byte_offset + elem_len * elem_size]`.
pub fn alloc_typed_array_view(
    vm: &mut Vm,
    kind: TypedArrayKind,
    ab_ptr: HeapPtr32,
    byte_offset: usize,
    elem_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    alloc_typed_array_view_with_auto(vm, kind, ab_ptr, byte_offset, elem_len, false)
}

pub fn alloc_typed_array_view_with_auto(
    vm: &mut Vm,
    kind: TypedArrayKind,
    ab_ptr: HeapPtr32,
    byte_offset: usize,
    elem_len: usize,
    auto_len: bool,
) -> Result<HeapPtr32, OutOfMemory> {
    let elem_size = typed_array_elem_size(kind);
    let byte_len = elem_len.checked_mul(elem_size).ok_or(OutOfMemory)?;
    let saved = vm.push_root(Value::from_object(ab_ptr));
    if let Err(e) = ensure_proto_for_kind(vm, kind) {
        vm.pop_roots(saved);
        return Err(e);
    }
    let ta = vm.alloc_gc(core::mem::size_of::<TypedArrayCell>()).inspect_err(|_| vm.pop_roots(saved))?;
    let ab_live = vm.root_at(saved).as_ptr().unwrap();
    let proto = proto_for_kind(vm, kind);
    let ept_handle = unsafe {
        let ab = vm.heap.ptr_to_raw(ab_live) as *mut ArrayBufferCell;
        let views = (*ab).header.aux().saturating_add(1);
        (*ab).header = CellHeader::new(
            CellKind::ArrayBuffer,
            (*ab).header.flags(),
            views,
            (*ab).header.extra,
        );
        (*ab).ept_handle
    };
    let ta_flags = if auto_len { FLAG_TA_AUTO_LEN } else { 0 };
    unsafe {
        let cell = vm.heap.ptr_to_raw(ta) as *mut TypedArrayCell;
        (*cell).header =
            CellHeader::new(CellKind::TypedArray, ta_flags, kind as u16, elem_len as u32);
        (*cell).buffer = ab_live;
        (*cell).byte_offset = byte_offset as u32;
        (*cell).byte_len = byte_len as u32;
        (*cell).proto = proto;
        (*cell).ept_handle = ept_handle;
        (*cell).ept_pad = 0;
        (*cell).props = HeapPtr32::NULL;
        (*cell).pad = 0;
    }
    vm.pop_roots(saved);
    vm.heap.write_barrier_ptr(ta, ab_live);
    Ok(ta)
}

pub fn alloc_typed_array(
    vm: &mut Vm,
    kind: TypedArrayKind,
    elem_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    let _ = ensure_proto_for_kind(vm, kind)?;
    let elem_size = typed_array_elem_size(kind);
    let byte_len = elem_len.checked_mul(elem_size).ok_or(OutOfMemory)?;
    const AB_SZ: u32 = core::mem::size_of::<ArrayBufferCell>() as u32;
    const TA_SZ: u32 = core::mem::size_of::<TypedArrayCell>() as u32;
    const PAIR_SZ: u32 = AB_SZ + TA_SZ;
    const {
        assert!(AB_SZ.is_multiple_of(8));
        assert!(TA_SZ.is_multiple_of(8));
    }
    // @ref LLP 0007.011#2.4 -- fused TypedArray + ArrayBuffer nursery bump
    if byte_len <= u32::MAX as usize
        && elem_len <= u32::MAX as usize
        && byte_len <= vm.heap.max_heap_bytes
        && vm.can_nursery_bump()
        && vm.roots.atoms.pending_bytes()
            | vm.shapes.pending_bytes()
            | vm.symbols.pending_bytes()
            == 0
    {
        let off = vm.state.nursery_ptr;
        let next = off.wrapping_add(PAIR_SZ);
        if next >= off && next <= vm.state.nursery_end {
            vm.heap.nursery_ptr = off;
            let room = vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes());
            if (PAIR_SZ as usize).saturating_add(byte_len) <= room
                && vm.heap.can_alloc_external_no_gc(byte_len)
            {
                let data = vec![0u8; byte_len].into_boxed_slice();
                if let Ok((ext_id, ept_handle)) = vm.heap.alloc_external(data, EPT_KIND_BUFFER) {
                    let ab_ptr = HeapPtr32::new(off);
                    let ta_ptr = HeapPtr32::new(off + AB_SZ);
                    let ab_proto = vm.roots.intrinsics.array_buffer_proto;
                    let ta_proto = proto_for_kind(vm, kind);
                    vm.state.nursery_ptr = next;
                    vm.heap.nursery_ptr = next;
                    unsafe {
                        let base = vm.state.cage_base;
                        *(base.add(off as usize) as *mut ArrayBufferCell) = ArrayBufferCell {
                            header: CellHeader::new(
                                CellKind::ArrayBuffer,
                                FLAG_EXTERNAL,
                                1,
                                byte_len as u32,
                            ),
                            ext_id,
                            proto: ab_proto,
                            ept_handle,
                            ept_pad: 0,
                            props: HeapPtr32::NULL,
                            pad: 0,
                        };
                        *(base.add((off + AB_SZ) as usize) as *mut TypedArrayCell) =
                            TypedArrayCell {
                                header: CellHeader::new(
                                    CellKind::TypedArray,
                                    0,
                                    kind as u16,
                                    elem_len as u32,
                                ),
                                buffer: ab_ptr,
                                byte_offset: 0,
                                byte_len: byte_len as u32,
                                proto: ta_proto,
                                ept_handle,
                                ept_pad: 0,
                                props: HeapPtr32::NULL,
                                pad: 0,
                            };
                    }
                    if vm.heap.is_nursery(ab_ptr) {
                        vm.heap.register_young_external(ext_id);
                    }
                    vm.sync_state_after_external_no_gc();
                    return Ok(ta_ptr);
                }
            }
        }
    }
    let ab = alloc_array_buffer(vm, byte_len)?;
    alloc_typed_array_view(vm, kind, ab, 0, elem_len)
}

#[inline(always)]
pub fn is_typed_array_detached(vm: &Vm, ta: &TypedArrayCell) -> bool {
    if !vm.heap.ept.is_buffer_attached(ta.ept_handle) {
        return true;
    }
    if !ta.buffer.is_null() {
        let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
        if !vm.heap.ept.is_buffer_attached(ab.ept_handle) || ab.ept_handle != ta.ept_handle {
            return true;
        }
        let ab_len = ab.header.extra as usize;
        if (ta.header.flags() & FLAG_TA_AUTO_LEN) != 0 {
            return (ta.byte_offset as usize) > ab_len;
        }
        let end = (ta.byte_offset as usize).saturating_add(ta.byte_len as usize);
        return end > ab_len;
    }
    false
}

/// False only for a view over a resizable buffer (ES2025 IsTypedArrayFixedLength).
pub(crate) fn has_fixed_length(vm: &Vm, ptr: HeapPtr32) -> bool {
    let raw = vm.heap.ptr_to_raw(ptr);
    if unsafe { (*(raw as *const CellHeader)).kind() } != Some(CellKind::TypedArray) {
        return true;
    }
    let buffer = unsafe { (*(raw as *const TypedArrayCell)).buffer };
    buffer.is_null()
        || !is_array_buffer_resizable(unsafe { &*(vm.heap.ptr_to_raw(buffer) as *const ArrayBufferCell) })
}

#[inline(always)]
pub fn typed_array_effective_len(vm: &Vm, ta: &TypedArrayCell) -> usize {
    if is_typed_array_detached(vm, ta) {
        return 0;
    }
    if (ta.header.flags() & FLAG_TA_AUTO_LEN) != 0 && !ta.buffer.is_null() {
        let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
        let ab_len = ab.header.extra as usize;
        let rem = ab_len.saturating_sub(ta.byte_offset as usize);
        let elem_size = typed_array_kind_from_u16(ta.header.aux())
            .map(typed_array_elem_size)
            .unwrap_or(1);
        return rem / elem_size;
    }
    ta.header.extra as usize
}

#[inline(always)]
pub fn typed_array_effective_byte_len(vm: &Vm, ta: &TypedArrayCell) -> usize {
    let elem_size = typed_array_kind_from_u16(ta.header.aux())
        .map(typed_array_elem_size)
        .unwrap_or(1);
    typed_array_effective_len(vm, ta).saturating_mul(elem_size)
}

#[inline]
pub fn typed_array_get_f64(vm: &Vm, ta_ptr: HeapPtr32, idx: usize) -> f64 {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return f64::NAN;
    }
    let aux = ta.header.aux();
    let Some(es) = typed_array_kind_from_u16(aux).map(typed_array_elem_size) else {
        return f64::NAN;
    };
    let Some(p) = idx
        .checked_mul(es)
        .and_then(|off| ta_resolve_bytes_ro(vm, ta, off, es))
    else {
        #[cfg(feature = "shared-memory")]
        if vm.heap.ept.is_shared_buffer(ta.ept_handle) {
            return crate::typed_array_shared::ta_shared_get_f64(vm, ta, idx);
        }
        return f64::NAN;
    };
    unsafe {
        match aux {
            0 | 2 => *p as f64,
            1 => *(p as *const i8) as f64,
            3 => core::ptr::read_unaligned(p as *const i16) as f64,
            4 => core::ptr::read_unaligned(p as *const u16) as f64,
            5 => core::ptr::read_unaligned(p as *const i32) as f64,
            6 => core::ptr::read_unaligned(p as *const u32) as f64,
            7 => core::ptr::read_unaligned(p as *const f32) as f64,
            8 => core::ptr::read_unaligned(p as *const f64),
            11 => half::unpack(core::ptr::read_unaligned(p as *const u16)),
            _ => f64::NAN,
        }
    }
}

#[inline]
pub fn typed_array_get_val(vm: &mut Vm, ta_ptr: HeapPtr32, idx: usize) -> Result<Value, Value> {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return Ok(Value::UNDEFINED);
    }
    match ta.header.aux() {
        9 => {
            let v = if let Some(p) = idx.checked_mul(8).and_then(|off| ta_resolve_bytes_ro(vm, ta, off, 8)) {
                unsafe { core::ptr::read_unaligned(p as *const i64) }
            } else {
                #[cfg(feature = "shared-memory")]
                if let Some(u) = crate::typed_array_shared::ta_shared_get_u64(vm, ta, idx) {
                    u as i64
                } else {
                    return Ok(Value::UNDEFINED);
                }
                #[cfg(not(feature = "shared-memory"))]
                return Ok(Value::UNDEFINED);
            };
            crate::bigint::alloc_bigint(vm, &crate::bigint::BigIntVal::from_i64(v))
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        10 => {
            let v = if let Some(p) = idx.checked_mul(8).and_then(|off| ta_resolve_bytes_ro(vm, ta, off, 8)) {
                unsafe { core::ptr::read_unaligned(p as *const u64) }
            } else {
                #[cfg(feature = "shared-memory")]
                if let Some(u) = crate::typed_array_shared::ta_shared_get_u64(vm, ta, idx) {
                    u
                } else {
                    return Ok(Value::UNDEFINED);
                }
                #[cfg(not(feature = "shared-memory"))]
                return Ok(Value::UNDEFINED);
            };
            crate::bigint::alloc_bigint(vm, &crate::bigint::BigIntVal::from_u64(v))
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        _ => Ok(Value::from_f64(typed_array_get_f64(vm, ta_ptr, idx))),
    }
}

#[inline]
pub fn typed_array_set_val(
    vm: &mut Vm,
    ta_ptr: HeapPtr32,
    idx: usize,
    val: Value,
) -> Result<(), Value> {
    let aux = unsafe {
        (*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell))
            .header
            .aux()
    };
    if aux == 9 || aux == 10 {
        let saved = vm.push_root(Value::from_object(ta_ptr));
        let u = to_bigint_u64(vm, val).inspect_err(|_| vm.pop_roots(saved))?;
        let live_ptr = vm.root_at(saved).as_ptr().unwrap();
        vm.pop_roots(saved);
        let ta = unsafe { &*(vm.heap.ptr_to_raw(live_ptr) as *const TypedArrayCell) };
        if vm.heap.ept.is_readonly_buffer(ta.ept_handle) {
            return Err(vm.make_type_error("Cannot modify read-only shared ArrayBuffer"));
        }
        if idx < typed_array_effective_len(vm, ta) {
            if let Some(p) = idx.checked_mul(8).and_then(|off| ta_resolve_bytes_rw(vm, ta, off, 8)) {
                unsafe { core::ptr::write_unaligned(p as *mut u64, u); }
            } else {
                #[cfg(feature = "shared-memory")]
                crate::typed_array_shared::ta_shared_set_u64(vm, ta, idx, u);
            }
        }
        return Ok(());
    }
    let saved = vm.push_root(Value::from_object(ta_ptr));
    let n = crate::coerce::to_number(vm, val).inspect_err(|_| vm.pop_roots(saved))?;
    let live_ptr = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    require_typed_array_writable(vm, live_ptr)?;
    typed_array_set_f64(vm, live_ptr, idx, n);
    Ok(())
}

pub(crate) fn to_bigint_u64(vm: &mut Vm, val: Value) -> Result<u64, Value> {
    let prim = crate::coerce::to_primitive(vm, val, crate::coerce::PrimHint::Number)?;
    if prim.is_bigint() {
        let bi = crate::bigint::read_bigint(vm, prim.as_ptr().unwrap());
        let lo = bi.limbs.first().copied().unwrap_or(0) as u64;
        let hi = bi.limbs.get(1).copied().unwrap_or(0) as u64;
        let mag = lo | (hi << 32);
        return Ok(if bi.neg { mag.wrapping_neg() } else { mag });
    }
    if prim.is_bool() {
        return Ok(if prim.as_bool() == Some(true) { 1 } else { 0 });
    }
    if prim.is_string() {
        let s = unsafe { heap_string_to_rust(&vm.heap, prim.as_ptr().unwrap()) };
        if let Some(bi) = crate::coerce::parse_js_string_to_bigint(&s) {
            let lo = bi.limbs.first().copied().unwrap_or(0) as u64;
            let hi = bi.limbs.get(1).copied().unwrap_or(0) as u64;
            let mag = lo | (hi << 32);
            return Ok(if bi.neg { mag.wrapping_neg() } else { mag });
        }
        return Err(vm.make_syntax_error("Cannot convert string to a BigInt"));
    }
    Err(vm.make_type_error("Cannot convert value to a BigInt"))
}

#[inline]
pub fn typed_array_get(vm: &Vm, ta_ptr: HeapPtr32, idx: usize) -> Value {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return Value::UNDEFINED;
    }
    Value::from_f64(typed_array_get_f64(vm, ta_ptr, idx))
}

#[inline]
pub fn typed_array_set_f64(vm: &Vm, ta_ptr: HeapPtr32, idx: usize, n: f64) {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return;
    }
    let aux = ta.header.aux();
    let Some(es) = typed_array_kind_from_u16(aux).map(typed_array_elem_size) else {
        return;
    };
    let Some(p) = idx
        .checked_mul(es)
        .and_then(|off| ta_resolve_bytes_rw(vm, ta, off, es))
    else {
        #[cfg(feature = "shared-memory")]
        if vm.heap.ept.is_shared_buffer(ta.ept_handle) {
            crate::typed_array_shared::ta_shared_set_f64(vm, ta, idx, n);
        }
        return;
    };
    unsafe {
        match aux {
            0 => *p = to_int32(n) as u8,
            1 => *(p as *mut i8) = to_int32(n) as i8,
            2 => *p = n.clamp(0.0, 255.0).round_ties_even() as u8,
            3 => core::ptr::write_unaligned(p as *mut i16, to_int32(n) as i16),
            4 => core::ptr::write_unaligned(p as *mut u16, to_int32(n) as u16),
            5 => core::ptr::write_unaligned(p as *mut i32, to_int32(n)),
            6 => core::ptr::write_unaligned(p as *mut u32, to_int32(n) as u32),
            7 => core::ptr::write_unaligned(p as *mut f32, n as f32),
            8 => core::ptr::write_unaligned(p as *mut f64, n),
            11 => core::ptr::write_unaligned(p as *mut u16, half::pack(n)),
            _ => {}
        }
    }
}

/// Fill a fresh array, whose length and buffer cannot change underneath the loop.
fn store_numbers(vm: &Vm, ta_ptr: HeapPtr32, numbers: &[f64]) {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if matches!(ta.header.aux(), 0 | 1)
        && typed_array_effective_len(vm, ta) == numbers.len()
        && let Some(p) = ta_resolve_bytes_rw(vm, ta, 0, numbers.len())
    {
        for (i, &n) in numbers.iter().enumerate() {
            unsafe { *p.add(i) = to_int32(n) as u8 };
        }
        return;
    }
    for (i, &n) in numbers.iter().enumerate() {
        typed_array_set_f64(vm, ta_ptr, i, n);
    }
}

#[inline]
pub fn typed_array_set(vm: &Vm, ta_ptr: HeapPtr32, idx: usize, val: Value) {
    let n = value_to_number(vm, val);
    typed_array_set_f64(vm, ta_ptr, idx, n);
}

pub(crate) fn parse_ta_index(vm: &mut Vm, v: Value, msg: &str) -> Result<usize, Value> {
    if v.is_undefined() {
        return Ok(0);
    }
    let n = crate::coerce::to_number(vm, v)?;
    if n.is_nan() || n == 0.0 {
        return Ok(0);
    }
    let t = n.trunc();
    if !t.is_finite() || t < 0.0 || t > (u32::MAX as f64) {
        return Err(vm.make_range_error(msg));
    }
    Ok(t as usize)
}

fn to_length_usize(n: f64) -> usize {
    if n.is_nan() || n <= 0.0 {
        0
    } else if !n.is_finite() || n > (u32::MAX as f64) {
        u32::MAX as usize
    } else {
        n.trunc() as usize
    }
}

/// Construct a `TypedArray` from a length, `ArrayBuffer` (+ optional `byteOffset`, `length`),
/// another `TypedArray`, an `Array`, or an array-like object.
pub fn alloc_ta_from_arg(
    vm: &mut Vm,
    kind: TypedArrayKind,
    args: &[Value],
) -> Result<Value, Value> {
    let first = args.first().copied().unwrap_or(Value::UNDEFINED);
    if first.is_object() {
        let ptr = first.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::ArrayBuffer) => {
                let elem_size = typed_array_elem_size(kind);
                let mut scope = vm.root_scope();
                let h_buf = scope.root(first);
                let h_off = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
                let h_len = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
                let off_arg = scope.get(h_off);
                let byte_offset = if off_arg.is_undefined() {
                    0
                } else {
                    parse_ta_index(scope.vm(), off_arg, "Invalid typed array offset")?
                };
                if !byte_offset.is_multiple_of(elem_size) {
                    return Err(scope.vm().make_range_error(
                        "start offset of TypedArray should be a multiple of element size",
                    ));
                }
                let len_arg = scope.get(h_len);
                let req_len = if len_arg.is_undefined() {
                    None
                } else {
                    Some(parse_ta_index(
                        scope.vm(),
                        len_arg,
                        "Invalid typed array length",
                    )?)
                };
                let buf_ptr = scope.get_ptr(h_buf);
                let (buf_byte_len, is_detached, is_resizable) = unsafe {
                    let ab = &*(scope.vm_ref().heap.ptr_to_raw(buf_ptr) as *const ArrayBufferCell);
                    (
                        ab.header.extra as usize,
                        !scope.vm_ref().heap.ept.is_buffer_attached(ab.ept_handle),
                        is_array_buffer_resizable(ab),
                    )
                };
                if is_detached {
                    return Err(scope
                        .vm()
                        .make_type_error("Cannot construct TypedArray on a detached ArrayBuffer"));
                }
                if byte_offset > buf_byte_len {
                    return Err(scope
                        .vm()
                        .make_range_error("Start offset is outside the bounds of the buffer"));
                }
                let auto_len = req_len.is_none() && is_resizable;
                let elem_len = match req_len {
                    None => {
                        let rem = buf_byte_len - byte_offset;
                        if !is_resizable && !rem.is_multiple_of(elem_size) {
                            return Err(scope.vm().make_range_error(
                                "byte length of TypedArray should be a multiple of element size",
                            ));
                        }
                        rem / elem_size
                    }
                    Some(n) => {
                        let end = n
                            .checked_mul(elem_size)
                            .and_then(|b| byte_offset.checked_add(b));
                        if end.is_none_or(|e| e > buf_byte_len) {
                            return Err(scope.vm().make_range_error("Invalid typed array length"));
                        }
                        n
                    }
                };
                let ta = alloc_typed_array_view_with_auto(
                    scope.vm(),
                    kind,
                    buf_ptr,
                    byte_offset,
                    elem_len,
                    auto_len,
                )
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                return Ok(Value::from_object(ta));
            }
            Some(CellKind::TypedArray) => {
                let src_kind =
                    typed_array_kind_from_u16(hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
                if crate::typed_array_es2024::is_bigint_ta_kind(kind)
                    != crate::typed_array_es2024::is_bigint_ta_kind(src_kind)
                {
                    return Err(vm.make_type_error(
                        "Cannot mix BigInt and other types, use explicit conversions",
                    ));
                }
                let n = unsafe {
                    let ta = &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell);
                    if is_typed_array_detached(vm, ta) {
                        return Err(
                            vm.make_type_error("Cannot construct TypedArray from detached buffer")
                        );
                    }
                    typed_array_effective_len(vm, ta)
                };
                let saved = vm.push_root(first);
                let ta = alloc_typed_array(vm, kind, n).map_err(|_| {
                    vm.pop_roots(saved);
                    vm.make_range_error("Out of memory")
                })?;
                let tr = vm.push_root(Value::from_object(ta));
                let src_live = vm.root_at(saved).as_ptr().unwrap();
                let dst_live = vm.root_at(tr).as_ptr().unwrap();
                let fast_copied = if src_kind == kind && n > 0 {
                    let nbytes = n * typed_array_elem_size(kind);
                    let s_cell = unsafe { &*(vm.heap.ptr_to_raw(src_live) as *const TypedArrayCell) };
                    let d_cell = unsafe { &*(vm.heap.ptr_to_raw(dst_live) as *const TypedArrayCell) };
                    if let (Some(sp), Some(dp)) = (
                        ta_resolve_bytes_ro(vm, s_cell, 0, nbytes),
                        ta_resolve_bytes_rw(vm, d_cell, 0, nbytes),
                    ) {
                        unsafe { core::ptr::copy_nonoverlapping(sp, dp, nbytes); }
                        true
                    } else { false }
                } else { n == 0 };
                if !fast_copied {
                    for i in 0..n {
                        let sl = vm.root_at(saved).as_ptr().unwrap();
                        let v = typed_array_get_val(vm, sl, i).inspect_err(|_| vm.pop_roots(saved))?;
                        let dl = vm.root_at(tr).as_ptr().unwrap();
                        typed_array_set_val(vm, dl, i, v).inspect_err(|_| vm.pop_roots(saved))?;
                    }
                }
                let out = vm.root_at(tr);
                vm.pop_roots(saved);
                return Ok(out);
            }
            _ => {
                if !is_bigint_typed_array(kind)
                    && let Some(numbers) = crate::direct_iter::array_numbers(vm, first)
                {
                    let ta = alloc_typed_array(vm, kind, numbers.len())
                        .map_err(|_| vm.make_range_error("Out of memory"))?;
                    store_numbers(vm, ta, &numbers);
                    return Ok(Value::from_object(ta));
                }
                let saved = vm.push_root(first);
                let iter_atom = vm.roots.atoms.intern_symbol(crate::collections::SYM_ITERATOR);
                let iter_fn = get_prop_result(vm, vm.root_at(saved), iter_atom, None)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                if !iter_fn.is_undefined() && !iter_fn.is_null() {
                    let items = crate::collections::collect_iterable_with_method(
                        vm,
                        vm.root_at(saved),
                        iter_fn,
                    )
                    .inspect_err(|_| vm.pop_roots(saved))?;
                    let mut roots = Vec::with_capacity(items.len());
                    for v in items {
                        roots.push(vm.push_root(v));
                    }
                    let ta = alloc_typed_array(vm, kind, roots.len()).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("Out of memory")
                    })?;
                    let tr = vm.push_root(Value::from_object(ta));
                    for (i, r_v) in roots.into_iter().enumerate() {
                        let elem = vm.root_at(r_v);
                        typed_array_set_val(vm, vm.root_at(tr).as_ptr().unwrap(), i, elem)
                            .inspect_err(|_| vm.pop_roots(saved))?;
                    }
                    let out = vm.root_at(tr);
                    vm.pop_roots(saved);
                    return Ok(out);
                }
                let len_v = get_prop_result(vm, vm.root_at(saved), vm.wk.length, None)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                let len_n =
                    crate::coerce::to_number(vm, len_v).inspect_err(|_| vm.pop_roots(saved))?;
                let n = to_length_usize(len_n);
                let elem_size = typed_array_elem_size(kind);
                if n.checked_mul(elem_size)
                    .is_none_or(|b| b > vm.heap.max_heap_bytes)
                {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("Invalid typed array length"));
                }
                let ta = alloc_typed_array(vm, kind, n).map_err(|_| {
                    vm.pop_roots(saved);
                    vm.make_range_error("Out of memory")
                })?;
                let tr = vm.push_root(Value::from_object(ta));
                for i in 0..n {
                    let atom = vm.roots.atoms.intern(&i.to_string());
                    let elem = get_prop_result(vm, vm.root_at(saved), atom, None)
                        .inspect_err(|_| vm.pop_roots(saved))?;
                    typed_array_set_val(vm, vm.root_at(tr).as_ptr().unwrap(), i, elem)
                        .inspect_err(|_| vm.pop_roots(saved))?;
                }
                let out = vm.root_at(tr);
                vm.pop_roots(saved);
                return Ok(out);
            }
        }
    }
    // @ref LLP 0019.003#32-binary-data — an impossible typed array length
    // is a range error. Don't enter the allocator and latch an OOM.
    let max_len = vm.heap.max_heap_bytes / typed_array_elem_size(kind);
    if let Some(n) = first.as_f64()
        && n.trunc() > max_len as f64
    {
        return Err(vm.make_range_error(&format!("Invalid typed array length: {n}")));
    }
    let len = parse_ta_index(vm, first, "Invalid typed array length")?;
    if len > max_len {
        return Err(vm.make_range_error(&format!("Invalid typed array length: {len}")));
    }
    let ta = alloc_typed_array(vm, kind, len).map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_object(ta))
}

#[path = "typed_array_ops.rs"]
mod ops;
pub(crate) use ops::require_typed_array;
pub use ops::{
    builtin_array_buffer_slice, builtin_typed_array_fill, builtin_typed_array_set,
    builtin_typed_array_slice, builtin_typed_array_subarray, builtin_typed_array_to_reversed,
    builtin_typed_array_to_sorted, builtin_typed_array_with,
};

pub use crate::typed_array_methods::{
    AB_OP_DETACHED, AB_OP_MAX_BYTE_LENGTH, AB_OP_RESIZABLE, AB_OP_RESIZE, AB_OP_TRANSFER,
    AB_OP_TRANSFER_FIXED, builtin_array_buffer_proto_op,
};

#[cfg(test)]
mod fast_alloc_tests {
    use super::*;
    use crate::vm::VmConfig;
    use ibex_compile::{CompileOptions, compile_source};

    #[test]
    fn fused_typed_array_nursery_alloc_and_minor_gc_sweep() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig::default()).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            let ta_ptr = alloc_typed_array(&mut vm, TypedArrayKind::Uint8, 64).unwrap();
            let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
            let ab_ptr = ta.buffer;
            let ab = unsafe { &*(vm.heap.ptr_to_raw(ab_ptr) as *const ArrayBufferCell) };

            assert_eq!(ta.byte_offset, 0);
            assert_eq!(ta.byte_len, 64);
            assert_eq!(ta.header.extra, 64);
            assert_eq!(ab.header.aux(), 1);
            assert_eq!(ab.header.extra, 64);
            assert_eq!(ta.ept_handle, ab.ept_handle);
            if !gc_stress {
                // Fused fast path places TypedArrayCell immediately after ArrayBufferCell in nursery.
                assert!(vm.heap.is_nursery(ab_ptr));
                assert!(vm.heap.is_nursery(ta_ptr));
                assert_eq!(
                    ta_ptr.raw(),
                    ab_ptr.raw() + core::mem::size_of::<ArrayBufferCell>() as u32
                );
            }

            // Zero-length TypedArray and multi-byte element kinds work identically.
            let empty_ta = alloc_typed_array(&mut vm, TypedArrayKind::Float64, 0).unwrap();
            let empty_cell = unsafe { &*(vm.heap.ptr_to_raw(empty_ta) as *const TypedArrayCell) };
            assert_eq!(empty_cell.byte_len, 0);
            assert_eq!(empty_cell.header.extra, 0);

            // Overflowing byte_len returns OutOfMemory cleanly without panicking.
            assert!(alloc_typed_array(&mut vm, TypedArrayKind::Float64, usize::MAX / 4).is_err());

            // Unreachable fused TypedArrays are swept by minor GC without needing major GC,
            // while a rooted fused pair survives promotion with intact buffer link and contents.
            if !gc_stress {
                let live_ta = alloc_typed_array(&mut vm, TypedArrayKind::Uint8, 16).unwrap();
                assert!(vm.heap.is_nursery(live_ta));
                unsafe {
                    let ta = &*(vm.heap.ptr_to_raw(live_ta) as *const TypedArrayCell);
                    let dst = ta_resolve_bytes_rw(&vm, ta, 0, 16).unwrap();
                    core::ptr::copy_nonoverlapping(b"0123456789abcdef".as_ptr(), dst, 16);
                }
                let r_live = vm.push_root(Value::from_object(live_ta));

                let minor_before = vm.heap.minor_gcs;
                let major_before = vm.heap.major_gcs;
                let ibc = compile_source(
                    "let sum = 0; for (let i = 0; i < 6000; i++) { const u = new Uint8Array(1024); u[0] = i & 255; sum += u[0]; } sum;",
                    &CompileOptions::default(),
                )
                .unwrap();
                let res = vm.run_module(ibc).unwrap();
                assert!(res.as_f64().unwrap() > 0.0);
                assert!(vm.heap.minor_gcs > minor_before, "expected minor GC to sweep young TypedArrays");
                assert_eq!(vm.heap.major_gcs, major_before, "young TypedArrays should sweep in minor GC");

                let promoted_ta = vm.root_at(r_live).as_ptr().unwrap();
                assert!(!vm.heap.is_nursery(promoted_ta));
                unsafe {
                    let ta = &*(vm.heap.ptr_to_raw(promoted_ta) as *const TypedArrayCell);
                    assert!(!vm.heap.is_nursery(ta.buffer));
                    let bytes = core::slice::from_raw_parts(
                        ta_resolve_bytes_ro(&vm, ta, 0, 16).unwrap(),
                        16,
                    );
                    assert_eq!(bytes, b"0123456789abcdef");
                }
                vm.pop_roots(r_live);
            }
        }
    }

    #[test]
    fn prepare_external_for_ab_keeps_new_buffer_in_nursery_and_enforces_oom_cap() {
        // Default 64 MiB heap: with a live 1 KiB buffer, allocating a 3 MiB buffer (> 2 MiB
        // MIN_EXTERNAL_GC_BYTES) must run exactly 1 major GC (not 2) and keep the new cell young.
        let mut vm_large = Vm::new(VmConfig::default()).unwrap();
        vm_large.heap.gc_stress = false;
        vm_large.state.gc_stress = 0;
        let keep_ab =
            alloc_array_buffer_from_box(&mut vm_large, vec![1u8; 1024].into_boxed_slice()).unwrap();
        let r_keep = vm_large.push_root(Value::from_object(keep_ab));
        for _ in 0..2 {
            let major_before = vm_large.heap.major_gcs;
            let big_ab = alloc_array_buffer_from_box(
                &mut vm_large,
                vec![0u8; 3 * 1024 * 1024].into_boxed_slice(),
            )
            .unwrap();
            assert_eq!(
                vm_large.heap.major_gcs,
                major_before + 1,
                "3 MiB alloc with live 1 KiB buffer must trigger at most 1 major GC"
            );
            assert!(
                vm_large.heap.is_nursery(big_ab),
                "new 3 MiB ArrayBufferCell must remain in nursery"
            );
        }
        vm_large.pop_roots(r_keep);

        let mut vm = Vm::new(VmConfig {
            max_heap_bytes: 2 * 1024 * 1024,
            ..VmConfig::default()
        })
        .unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;

        // Allocate many short-lived 64 KiB ArrayBuffers to cross external GC thresholds.
        // prepare_external_for_ab runs minor GC BEFORE creating the new ArrayBufferCell,
        // so the newly returned buffer remains in the nursery instead of promoting immediately.
        let mut last_ab = HeapPtr32::NULL;
        for _ in 0..40 {
            last_ab = alloc_array_buffer_from_box(&mut vm, vec![0u8; 64 * 1024].into_boxed_slice())
                .unwrap();
            assert!(
                vm.heap.is_nursery(last_ab),
                "new ArrayBufferCell should be born in nursery after prepare_external_for_ab"
            );
        }
        assert!(!last_ab.is_null());
        assert!(vm.heap.minor_gcs > 0, "expected minor GC reclamation of dead young buffers");

        // Requesting a buffer larger than the real max_heap_bytes cap fails with OutOfMemory.
        let too_big = vm.heap.max_heap_bytes + 1;
        assert!(alloc_typed_array(&mut vm, TypedArrayKind::Uint8, too_big).is_err());
        assert!(vm.heap.is_oom_latched());
    }

    #[test]
    fn alloc_utf16_raw_no_gc_keeps_state_synced() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;

        // Load a trivial module first so debug assert_state_synced() is active (it skips empty realms).
        let init_ibc = compile_source("0;", &CompileOptions::default()).unwrap();
        vm.run_module(init_ibc).unwrap();

        // Allocate a >16 KiB UTF-16 external string without triggering GC and verify readback
        // and that both sync_state_after_external_no_gc and alloc_gc pass debug assert_state_synced().
        let (minor_before, major_before) = (vm.heap.minor_gcs, vm.heap.major_gcs);
        let units: Vec<u8> = (0..10_000u16)
            .flat_map(|i| (0x3042u16 + (i % 32)).to_le_bytes())
            .collect();
        let s = vm.alloc_utf16_raw(units).unwrap();
        assert_eq!((vm.heap.minor_gcs, vm.heap.major_gcs), (minor_before, major_before));
        let r = vm.push_root(Value::from_string(s));
        let _extra = vm.alloc_gc(32).unwrap();
        let live_s = vm.root_at(r).as_ptr().unwrap();
        let text = vm.read_heap_string(live_s).unwrap();
        assert_eq!(text.chars().count(), 10_000);
        vm.pop_roots(r);
    }

    #[cfg(feature = "native-buffers")]
    #[test]
    fn alloc_native_array_buffer_validates_args_and_prepares_headroom() {
        let mut vm = Vm::new(VmConfig {
            max_heap_bytes: 2 * 1024 * 1024,
            ..VmConfig::default()
        })
        .unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;

        // Null pointer and length strictly above real max_heap_bytes fail without allocating or GCing.
        let mut backing = vec![7u8; 1024];
        let too_big = vm.heap.max_heap_bytes + 1;
        let before = (vm.state.nursery_ptr, vm.heap.minor_gcs, vm.heap.major_gcs);
        assert!(unsafe { alloc_native_array_buffer(&mut vm, core::ptr::null_mut(), 16) }.is_err());
        assert!(unsafe { alloc_native_array_buffer(&mut vm, backing.as_mut_ptr(), too_big) }.is_err());
        assert_eq!(
            before,
            (vm.state.nursery_ptr, vm.heap.minor_gcs, vm.heap.major_gcs)
        );
        assert!(!vm.heap.is_oom_latched());

        let (ab, token) =
            unsafe { alloc_native_array_buffer(&mut vm, backing.as_mut_ptr(), backing.len()) }
                .unwrap();
        assert!(vm.heap.is_nursery(ab));
        assert!(token.strong_count() == 1);
    }
}
