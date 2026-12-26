//! Read built-in iterables from storage when no script can observe the iteration.
//!
//! Spread, `Array.from`, `new Set` and `new Map` share these readers. A source
//! qualifies when its iterator and `next` are the originals.
//! @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch — same proof as for-of

use crate::array::{alloc_array, array_get, array_len, array_push};
use crate::callbacks::IterKind;
use crate::iter_ops::{builtin_is_fast_array, direct_cursor, finish_cursor, inherits_typed_array_values, refresh_iter_proto_clean_epoch};
use crate::typed_array::{
    is_bigint_typed_array, is_typed_array_detached, typed_array_effective_len, typed_array_get_f64,
    typed_array_kind_from_u16,
};
use crate::vm::Vm;
use ibex_heap::{
    ArrayCell, CellHeader, CellKind, CollectionCell, DoubleArrayCell, ElementsKind,
    FLAG_ARRAY_HAS_INDEX_PROPS, FLAG_FROZEN, OutOfMemory, SmallValueArrayCell, TypedArrayCell,
    double_array_size, sv_array_size,
};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// The unread slots of a source. Allocation invalidates the pointer.
#[derive(Clone, Copy)]
struct Span {
    storage: HeapPtr32,
    kind: IterKind,
    first: usize,
    end: usize,
    doubles: bool,
}

impl Span {
    fn stride(self) -> usize {
        if matches!(self.kind, IterKind::MapKeys | IterKind::MapValues | IterKind::MapEntries) { 2 } else { 1 }
    }

    /// SAFETY: call only before the next allocation, on a non-double span `find` returned.
    unsafe fn slots<'a>(self, vm: &Vm) -> &'a [SmallValue] {
        if self.storage.is_null() || self.first >= self.end {
            return &[];
        }
        unsafe {
            let base = vm.heap.ptr_to_raw(self.storage).add(core::mem::size_of::<SmallValueArrayCell>());
            core::slice::from_raw_parts(base.cast::<SmallValue>().add(self.first), self.end - self.first)
        }
    }

    /// SAFETY: call only before the next allocation, on a double span `find` returned.
    unsafe fn double_slots<'a>(self, vm: &Vm) -> &'a [f64] {
        if self.storage.is_null() || self.first >= self.end {
            return &[];
        }
        unsafe {
            let base = vm.heap.ptr_to_raw(self.storage).add(core::mem::size_of::<DoubleArrayCell>());
            core::slice::from_raw_parts(base.cast::<f64>().add(self.first), self.end - self.first)
        }
    }
}

fn header(vm: &Vm, ptr: HeapPtr32) -> CellHeader {
    unsafe { *vm.heap.ptr_to_raw(ptr).cast::<CellHeader>() }
}

/// SAFETY: `storage` is null or a live SmallValueArray.
unsafe fn initialized(vm: &Vm, storage: HeapPtr32) -> usize {
    if storage.is_null() {
        return 0;
    }
    let cell = unsafe { &*vm.heap.ptr_to_raw(storage).cast::<SmallValueArrayCell>() };
    cell.len.min(cell.header.extra) as usize
}

/// SAFETY: `storage` is null or a live DoubleArray.
unsafe fn initialized_doubles(vm: &Vm, storage: HeapPtr32) -> usize {
    if storage.is_null() {
        return 0;
    }
    let cell = unsafe { &*vm.heap.ptr_to_raw(storage).cast::<DoubleArrayCell>() };
    cell.len.min(cell.header.extra) as usize
}

/// Whether every built-in iterator still has its original `next`.
fn clean(vm: &mut Vm) -> bool {
    if vm.state.iter_proto_clean_epoch != vm.state.proto_epoch {
        refresh_iter_proto_clean_epoch(vm);
    }
    vm.state.proto_epoch != 0 && vm.state.iter_proto_clean_epoch == vm.state.proto_epoch
}

/// The length of a typed array of numbers. A longer one takes the protocol, which can pause.
fn numbers(vm: &mut Vm, src: Value) -> Option<usize> {
    let ptr = src.as_ptr().filter(|_| src.is_object())?;
    if header(vm, ptr).kind() != Some(CellKind::TypedArray) || !clean(vm) {
        return None;
    }
    let cell = unsafe { &*vm.heap.ptr_to_raw(ptr).cast::<TypedArrayCell>() };
    if !cell.props.is_null()
        || typed_array_kind_from_u16(cell.header.aux()).is_none_or(is_bigint_typed_array)
        || is_typed_array_detached(vm, cell)
        || !inherits_typed_array_values(vm, cell.proto)
    {
        return None;
    }
    Some(typed_array_effective_len(vm, cell)).filter(|&len| len <= 1 << 20)
}

/// What iterating an array yields, when each value is a number.
pub(crate) fn array_numbers(vm: &mut Vm, src: Value) -> Option<Vec<f64>> {
    let ptr = src.as_ptr().filter(|_| src.is_object())?;
    if header(vm, ptr).kind() != Some(CellKind::Array) || !clean(vm) || builtin_is_fast_array(vm, &[src]) != Value::TRUE {
        return None;
    }
    let len = array_len(vm, ptr);
    if len > 1 << 20 {
        return None;
    }
    if let Some(numbers) = crate::array::packed_doubles(vm, ptr) {
        return Some(numbers.to_vec());
    }
    (0..len).map(|i| crate::array::array_get_dense(vm, ptr, i)?.as_f64()).collect()
}

fn append_numbers(vm: &mut Vm, dst: usize, src: usize, count: usize) -> Result<(), OutOfMemory> {
    let len = array_len(vm, vm.root_at(dst).as_ptr().unwrap());
    if count != 0 {
        reserve(vm, dst, len, len.checked_add(count).filter(|&n| n < u32::MAX as usize).ok_or(OutOfMemory)?)?;
    }
    for i in 0..count {
        let value = Value::from_f64(typed_array_get_f64(vm, vm.root_at(src).as_ptr().unwrap(), i));
        array_push(vm, vm.root_at(dst).as_ptr().unwrap(), value)?;
    }
    Ok(())
}

fn find(vm: &mut Vm, src: Value) -> Option<Span> {
    let ptr = src.as_ptr().filter(|_| src.is_object())?;
    let kind = header(vm, ptr).kind()?;
    if !matches!(kind, CellKind::Array | CellKind::Map | CellKind::Set | CellKind::Object) || !clean(vm) {
        return None;
    }
    match kind {
        CellKind::Array => array_span(vm, ptr, 0),
        CellKind::Map | CellKind::Set => {
            let cell = unsafe { &*vm.heap.ptr_to_raw(ptr).cast::<CollectionCell>() };
            let (proto, kind) = if kind == CellKind::Map {
                (vm.roots.intrinsics.map_proto, IterKind::MapEntries)
            } else {
                (vm.roots.intrinsics.set_proto, IterKind::SetValues)
            };
            if cell.proto != proto || !cell.props.is_null() {
                return None;
            }
            let storage = cell.entries;
            Some(Span { storage, kind, first: 0, end: unsafe { initialized(vm, storage) }, doubles: false })
        }
        _ => {
            let (kind, target, storage, index) = direct_cursor(vm, ptr)?;
            if kind == IterKind::ArrayValues {
                return array_span(vm, target, index);
            }
            let mut span = Span { storage, kind, first: 0, end: unsafe { initialized(vm, storage) }, doubles: false };
            span.first = index.saturating_mul(span.stride());
            Some(span)
        }
    }
}

fn array_span(vm: &mut Vm, ptr: HeapPtr32, first: usize) -> Option<Span> {
    let hdr = header(vm, ptr);
    let aux = hdr.aux();
    let is_double = aux == ElementsKind::PackedDouble as u16;
    if hdr.kind() != Some(CellKind::Array)
        || hdr.meta & FLAG_ARRAY_HAS_INDEX_PROPS != 0
        || !(is_double || aux == ElementsKind::PackedValues as u16 || aux == ElementsKind::HoleyValues as u16)
        || builtin_is_fast_array(vm, &[Value::from_object(ptr)]) != Value::TRUE
    {
        return None;
    }
    let storage = unsafe { (*vm.heap.ptr_to_raw(ptr).cast::<ArrayCell>()).storage };
    let end = hdr.extra as usize;
    if is_double {
        if end > unsafe { initialized_doubles(vm, storage) } {
            return None;
        }
        return Some(Span { storage, kind: IterKind::ArrayValues, first, end, doubles: true });
    }
    let span = Span { storage, kind: IterKind::ArrayValues, first, end, doubles: false };
    // A hole reads through the prototype chain.
    if span.end > unsafe { initialized(vm, storage) } || unsafe { span.slots(vm) }.contains(&SmallValue::EMPTY) {
        return None;
    }
    Some(span)
}

/// Charge whole blocks, as the protocol does: a short grant must not repeat a small call forever.
fn charge(vm: &mut Vm, units: usize) -> Result<(), Value> {
    if units >= 1024 {
        vm.charge_runtime_fuel(units as u64 & !1023).map_err(|_| Value::UNDEFINED)?;
    }
    Ok(())
}

/// Charge for reading `src` directly, or return `None` if it needs the protocol.
pub(crate) fn charge_source(vm: &mut Vm, src: Value) -> Option<Result<(), Value>> {
    let units = match numbers(vm, src) {
        Some(len) => len,
        None => {
            let span = find(vm, src)?;
            span.end.saturating_sub(span.first) / span.stride()
        }
    };
    Some(charge(vm, units))
}

/// Append what iterating the root `src` yields to the array at the root `dst`.
/// Return `None`, with both unchanged, when the caller must run the protocol.
pub(crate) fn append(vm: &mut Vm, dst: usize, src: usize) -> Option<Result<(), OutOfMemory>> {
    let source = vm.root_at(src);
    let numbers = numbers(vm, source);
    let span = if numbers.is_none() { Some(find(vm, source)?) } else { None };
    let hdr = header(vm, vm.root_at(dst).as_ptr()?);
    let values = hdr.aux() == ElementsKind::PackedValues as u16 || hdr.aux() == ElementsKind::HoleyValues as u16;
    let dst_double = hdr.aux() == ElementsKind::PackedDouble as u16;
    let src_double = span.is_some_and(|s| s.doubles);
    if hdr.kind() != Some(CellKind::Array)
        || hdr.meta & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS) != 0
        || !(values || dst_double && (hdr.extra == 0 || src_double))
    {
        return None;
    }
    let Some(span) = span else {
        return Some(append_numbers(vm, dst, src, numbers?));
    };
    let result = if span.doubles {
        copy_doubles(vm, dst, src)
    } else if span.kind == IterKind::MapEntries {
        append_pairs(vm, dst, src)
    } else {
        copy(vm, dst, src)
    };
    if result.is_ok() {
        finish_cursor(vm, vm.root_at(src));
    }
    Some(result)
}

fn is_double_source(vm: &mut Vm, src: Value) -> bool {
    let Some(ptr) = src.as_ptr().filter(|_| src.is_object()) else {
        return false;
    };
    match header(vm, ptr).kind() {
        Some(CellKind::Array) => header(vm, ptr).aux() == ElementsKind::PackedDouble as u16,
        Some(CellKind::Object) => direct_cursor(vm, ptr).is_some_and(|(kind, target, _, _)| {
            kind == IterKind::ArrayValues
                && header(vm, target).aux() == ElementsKind::PackedDouble as u16
        }),
        _ => false,
    }
}

/// `Array.from(src)` for a source that needs no protocol.
pub(crate) fn to_array(vm: &mut Vm, src: Value) -> Option<Result<Value, Value>> {
    if let Err(stopped) = charge_source(vm, src)? {
        return Some(Err(stopped));
    }
    let kind = if is_double_source(vm, src) {
        ElementsKind::PackedDouble
    } else {
        ElementsKind::PackedValues
    };
    let saved = vm.push_root(src);
    let out = alloc_array(vm, 0, kind);
    let out = out.and_then(|array| {
        let dst = vm.push_root(Value::from_object(array));
        append(vm, dst, saved).unwrap_or(Err(OutOfMemory)).map(|()| vm.root_at(dst))
    });
    vm.pop_roots(saved);
    Some(out.map_err(|_| vm.make_range_error("Out of memory")))
}

fn reserve_doubles(vm: &mut Vm, dst: usize, len: usize, total: usize) -> Result<(), OutOfMemory> {
    let array = vm.root_at(dst).as_ptr().unwrap();
    let storage = unsafe { (*vm.heap.ptr_to_raw(array).cast::<ArrayCell>()).storage };
    if !storage.is_null()
        && header(vm, storage).extra as usize >= total
        && unsafe { initialized_doubles(vm, storage) } >= len
    {
        return Ok(());
    }
    let cap = if len == 0 { total } else { total.max(len.saturating_mul(2)) }.clamp(4, u32::MAX as usize) as u32;
    let fresh = vm.alloc_gc(double_array_size(cap))?;
    let array = vm.root_at(dst).as_ptr().unwrap();
    unsafe {
        let cell = vm.heap.ptr_to_raw(fresh).cast::<DoubleArrayCell>();
        (*cell).header = CellHeader::new(CellKind::DoubleArray, 0, 0, cap);
        (*cell).len = len as u32;
        (*cell).pad = 0;
        let dst_slots = cell.add(1).cast::<f64>();
        let target = vm.heap.ptr_to_raw(array).cast::<ArrayCell>();
        let kept = if len == 0 { 0 } else { initialized_doubles(vm, (*target).storage).min(len) };
        if kept != 0 {
            let old = vm.heap.ptr_to_raw((*target).storage).cast::<DoubleArrayCell>().add(1);
            core::ptr::copy_nonoverlapping(old.cast::<f64>(), dst_slots, kept);
        }
        (*target).storage = fresh;
    }
    vm.heap.write_barrier_ptr(array, fresh);
    Ok(())
}

fn copy_doubles(vm: &mut Vm, dst: usize, src: usize) -> Result<(), OutOfMemory> {
    let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
    let count = span.end.saturating_sub(span.first);
    if count == 0 {
        return Ok(());
    }
    let dst_ptr = vm.root_at(dst).as_ptr().unwrap();
    let dst_hdr = header(vm, dst_ptr);
    let len = dst_hdr.extra as usize;
    let total = len.checked_add(count).filter(|&n| n < u32::MAX as usize).ok_or(OutOfMemory)?;
    if dst_hdr.aux() == ElementsKind::PackedDouble as u16 {
        reserve_doubles(vm, dst, len, total)?;
        let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
        let array = vm.root_at(dst).as_ptr().unwrap();
        unsafe {
            let arr = vm.heap.ptr_to_raw(array).cast::<ArrayCell>();
            let cell = vm.heap.ptr_to_raw((*arr).storage).cast::<DoubleArrayCell>();
            let out = cell.add(1).cast::<f64>().add(len);
            core::ptr::copy_nonoverlapping(span.double_slots(vm).as_ptr(), out, count);
            (*cell).len = total as u32;
            (*arr).header.extra = total as u32;
        }
        return Ok(());
    }
    let all_inline = unsafe { span.double_slots(vm) }
        .iter()
        .all(|&d| SmallValue::try_pack_inline(Value::from_f64(d)).is_ok());
    reserve(vm, dst, len, total)?;
    if all_inline {
        let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
        let array = vm.root_at(dst).as_ptr().unwrap();
        unsafe {
            let arr = vm.heap.ptr_to_raw(array).cast::<ArrayCell>();
            let cell = vm.heap.ptr_to_raw((*arr).storage).cast::<SmallValueArrayCell>();
            let out = cell.add(1).cast::<SmallValue>().add(len);
            for (i, &d) in span.double_slots(vm).iter().enumerate() {
                *out.add(i) = SmallValue::try_pack_inline(Value::from_f64(d)).unwrap_unchecked();
            }
            (*cell).len = total as u32;
            (*arr).header.extra = total as u32;
        }
        return Ok(());
    }
    for offset in 0..count {
        let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
        let d = unsafe { span.double_slots(vm)[offset] };
        array_push(vm, vm.root_at(dst).as_ptr().unwrap(), Value::from_f64(d))?;
    }
    Ok(())
}

/// Copy a source's slots. A Map's entries become alternating keys and values.
fn copy(vm: &mut Vm, dst: usize, src: usize) -> Result<(), OutOfMemory> {
    let source = vm.root_at(src);
    let span = find(vm, source).ok_or(OutOfMemory)?;
    let flat = span.kind == IterKind::MapEntries;
    let count = unsafe { span.slots(vm) }.chunks_exact(span.stride()).filter(|e| e[0] != SmallValue::EMPTY).count()
        * if flat { 2 } else { 1 };
    if count == 0 {
        return Ok(());
    }
    let len = array_len(vm, vm.root_at(dst).as_ptr().unwrap());
    let total = len.checked_add(count).filter(|&n| n < u32::MAX as usize).ok_or(OutOfMemory)?;
    reserve(vm, dst, len, total)?;
    // The allocation can move or compact the source. Find its slots again.
    let source = vm.root_at(src);
    let span = find(vm, source).ok_or(OutOfMemory)?;
    let pick = usize::from(span.kind == IterKind::MapValues);
    let array = vm.root_at(dst).as_ptr().unwrap();
    // SAFETY: reserve made room for `total` slots in storage distinct from the
    // source's. Nothing below allocates or runs JS.
    let storage = unsafe {
        let array = vm.heap.ptr_to_raw(array).cast::<ArrayCell>();
        let storage = (*array).storage;
        let cell = vm.heap.ptr_to_raw(storage).cast::<SmallValueArrayCell>();
        let mut out = cell.add(1).cast::<SmallValue>().add(len);
        if span.stride() == 1 && span.kind == IterKind::ArrayValues {
            core::ptr::copy_nonoverlapping(span.slots(vm).as_ptr(), out, count);
        } else {
            for entry in span.slots(vm).chunks_exact(span.stride()).filter(|e| e[0] != SmallValue::EMPTY) {
                if flat {
                    out.copy_from_nonoverlapping(entry.as_ptr(), 2);
                    out = out.add(2);
                } else {
                    *out = entry[pick];
                    out = out.add(1);
                }
            }
        }
        (*cell).len = total as u32;
        (*array).header.extra = total as u32;
        storage
    };
    if !vm.heap.is_nursery(storage) {
        vm.heap.remember_container(storage);
    }
    Ok(())
}

/// Give the array at `dst` room for `total` values, keeping its first `len`.
fn reserve(vm: &mut Vm, dst: usize, len: usize, total: usize) -> Result<(), OutOfMemory> {
    let array = vm.root_at(dst).as_ptr().unwrap();
    let hdr = header(vm, array);
    let storage = unsafe { (*vm.heap.ptr_to_raw(array).cast::<ArrayCell>()).storage };
    let values = hdr.aux() != ElementsKind::PackedDouble as u16;
    if values && !storage.is_null() && header(vm, storage).extra as usize >= total
        && unsafe { initialized(vm, storage) } >= len
    {
        return Ok(());
    }
    let cap = if len == 0 { total } else { total.max(len.saturating_mul(2)) }.clamp(4, u32::MAX as usize) as u32;
    let fresh = vm.alloc_gc(sv_array_size(cap))?;
    let array = vm.root_at(dst).as_ptr().unwrap();
    // SAFETY: fresh has `cap` slots, and nothing allocates before it is reachable.
    unsafe {
        let cell = vm.heap.ptr_to_raw(fresh).cast::<SmallValueArrayCell>();
        (*cell).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, cap);
        (*cell).pad = 0;
        let slots = core::slice::from_raw_parts_mut(cell.add(1).cast::<SmallValue>(), cap as usize);
        slots.fill(SmallValue::EMPTY);
        let target = vm.heap.ptr_to_raw(array).cast::<ArrayCell>();
        let kept = if len == 0 { 0 } else { initialized(vm, (*target).storage).min(len) };
        if kept != 0 {
            let old = vm.heap.ptr_to_raw((*target).storage).cast::<SmallValueArrayCell>().add(1);
            core::ptr::copy_nonoverlapping(old.cast::<SmallValue>(), slots.as_mut_ptr(), kept);
        }
        (*cell).len = len as u32;
        let kind = if values { hdr.aux() } else { ElementsKind::PackedValues as u16 };
        // The collector owns some flags, so take them after the allocation.
        (*target).header = CellHeader::new(CellKind::Array, (*target).header.flags(), kind, len as u32);
        (*target).storage = fresh;
    }
    vm.heap.write_barrier_ptr(array, fresh);
    if !vm.heap.is_nursery(fresh) {
        vm.heap.remember_container(fresh);
    }
    Ok(())
}

/// Read every slot of the root `src` into a new array.
fn flatten(vm: &mut Vm, src: usize) -> Result<usize, OutOfMemory> {
    let array = alloc_array(vm, 0, ElementsKind::PackedValues)?;
    let flat = vm.push_root(Value::from_object(array));
    copy(vm, flat, src).inspect_err(|_| vm.pop_roots(flat))?;
    Ok(flat)
}

fn append_pairs(vm: &mut Vm, dst: usize, src: usize) -> Result<(), OutOfMemory> {
    let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
    let (total_slots, count) = unsafe {
        let slots = span.slots(vm);
        let c = slots
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|e| e[0] != SmallValue::EMPTY)
            .count();
        (slots.len(), c)
    };
    if count == 0 {
        return Ok(());
    }
    let base_len = array_len(vm, vm.root_at(dst).as_ptr().unwrap());
    let total = base_len
        .checked_add(count)
        .filter(|&n| n < u32::MAX as usize)
        .ok_or(OutOfMemory)?;
    reserve(vm, dst, base_len, total)?;

    // Fast path: bump all `count` two-element pair arrays directly in nursery with zero GC checks.
    let pair_sv_sz = sv_array_size(2);
    let pair_arr_sz = core::mem::size_of::<ArrayCell>();
    debug_assert!(pair_sv_sz.is_multiple_of(8) && pair_arr_sz.is_multiple_of(8));
    let pair_total_sz = pair_sv_sz + pair_arr_sz;
    if vm.can_nursery_bump() {
        let nursery_avail = vm.state.nursery_end.saturating_sub(vm.state.nursery_ptr) as usize;
        vm.heap.nursery_ptr = vm.state.nursery_ptr;
        let max_room = vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes());
        if count
            .checked_mul(pair_total_sz)
            .is_some_and(|need| need <= nursery_avail && need <= max_room)
        {
            let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
            let array_proto = vm.roots.intrinsics.array_proto;
            let root_shape_id = vm.shapes.root_shape_id();
            let arr_live = vm.root_at(dst).as_ptr().unwrap();
            let mut off = vm.state.nursery_ptr;
            let outer_st = unsafe {
                let base = vm.state.cage_base;
                let src_slots = span.slots(vm);
                let oac = base.add(arr_live.raw() as usize).cast::<ArrayCell>();
                let ost = (*oac).storage;
                let osv = base.add(ost.raw() as usize).cast::<SmallValueArrayCell>();
                let mut odst = osv.add(1).cast::<SmallValue>().add(base_len);
                let mut raw_idx = 0usize;
                while raw_idx + 1 < src_slots.len() {
                    let sv_key = src_slots[raw_idx];
                    if sv_key == SmallValue::EMPTY {
                        raw_idx += 2;
                        continue;
                    }
                    let sv_val = src_slots[raw_idx + 1];
                    let pst_ptr = HeapPtr32::new(off);
                    let psv = base.add(off as usize).cast::<SmallValueArrayCell>();
                    (*psv).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, 2);
                    (*psv).len = 2;
                    (*psv).pad = 0;
                    let pdst = psv.add(1).cast::<SmallValue>();
                    *pdst = sv_key;
                    *pdst.add(1) = sv_val;
                    off += pair_sv_sz as u32;

                    let pair_ptr = HeapPtr32::new(off);
                    let pac = base.add(off as usize).cast::<ArrayCell>();
                    (*pac).header =
                        CellHeader::new(CellKind::Array, 0, ElementsKind::PackedValues as u16, 2);
                    (*pac).proto = array_proto;
                    (*pac).storage = pst_ptr;
                    (*pac).props = HeapPtr32::NULL;
                    (*pac).shape_id = root_shape_id;
                    off += pair_arr_sz as u32;

                    *odst = SmallValue::from_object(pair_ptr);
                    odst = odst.add(1);
                    raw_idx += 2;
                }
                (*osv).len = total as u32;
                (*oac).header.extra = total as u32;
                ost
            };
            vm.state.nursery_ptr = off;
            vm.heap.nursery_ptr = off;
            if !vm.heap.is_nursery(outer_st) {
                vm.heap.remember_container(outer_st);
                if vm.heap.remembered_overflow {
                    vm.state.nursery_end = vm.state.nursery_ptr;
                }
            }
            return Ok(());
        }
    }

    let mut out_idx = base_len;
    let mut raw_idx = 0usize;
    while raw_idx + 1 < total_slots {
        let live = unsafe {
            let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
            span.slots(vm)[raw_idx] != SmallValue::EMPTY
        };
        if !live {
            raw_idx += 2;
            continue;
        }
        let pair = alloc_array(vm, 2, ElementsKind::PackedValues)?;
        let (pair_st, outer_st, sv_key, sv_val) = unsafe {
            let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
            let slots = span.slots(vm);
            let sv_key = slots[raw_idx];
            let sv_val = slots[raw_idx + 1];

            let pac = vm.heap.ptr_to_raw(pair).cast::<ArrayCell>();
            (*pac).header.extra = 2;
            let pst = (*pac).storage;
            let psv = vm.heap.ptr_to_raw(pst).cast::<SmallValueArrayCell>();
            (*psv).len = 2;
            let pdst = psv.add(1).cast::<SmallValue>();
            *pdst = sv_key;
            *pdst.add(1) = sv_val;

            let arr_live = vm.root_at(dst).as_ptr().unwrap();
            let oac = vm.heap.ptr_to_raw(arr_live).cast::<ArrayCell>();
            let ost = (*oac).storage;
            let osv = vm.heap.ptr_to_raw(ost).cast::<SmallValueArrayCell>();
            let odst = osv.add(1).cast::<SmallValue>();
            *odst.add(out_idx) = SmallValue::from_object(pair);
            out_idx += 1;
            (*osv).len = out_idx as u32;
            (*oac).header.extra = out_idx as u32;
            (pst, ost, sv_key, sv_val)
        };
        vm.heap.write_barrier_sv(pair_st, sv_key);
        vm.heap.write_barrier_sv(pair_st, sv_val);
        vm.heap
            .write_barrier_sv(outer_st, SmallValue::from_object(pair));
        if vm.heap.remembered_overflow {
            vm.state.nursery_end = vm.state.nursery_ptr;
        }
        raw_idx += 2;
    }
    Ok(())
}

/// Copy one of a collection's storage cells, sized to what it holds.
/// `pad` is the cell's own: a hash table counts its used buckets there.
fn copy_cell(vm: &mut Vm, src: usize, pick: fn(&CollectionCell) -> HeapPtr32, table: bool) -> Result<HeapPtr32, OutOfMemory> {
    // SAFETY: src roots a collection whose picked cell is a live SmallValueArray.
    let find = |vm: &Vm| unsafe {
        let from = pick(&*vm.heap.ptr_to_raw(vm.root_at(src).as_ptr().unwrap()).cast::<CollectionCell>());
        vm.heap.ptr_to_raw(from).cast::<SmallValueArrayCell>()
    };
    let len = unsafe { (*find(vm)).len };
    let cap = len.max(8);
    let fresh = vm.alloc_gc(sv_array_size(cap))?;
    // SAFETY: fresh has `cap` slots, and nothing allocates below.
    unsafe {
        let from = find(vm);
        let cell = vm.heap.ptr_to_raw(fresh).cast::<SmallValueArrayCell>();
        (*cell).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, cap);
        (*cell).len = len;
        (*cell).pad = if table { (*from).pad } else { 0 };
        let slots = core::slice::from_raw_parts_mut(cell.add(1).cast::<SmallValue>(), cap as usize);
        slots.fill(SmallValue::EMPTY);
        core::ptr::copy_nonoverlapping(from.add(1).cast::<SmallValue>(), slots.as_mut_ptr(), len as usize);
    }
    if !vm.heap.is_nursery(fresh) {
        vm.heap.remember_container(fresh);
    }
    Ok(fresh)
}

/// Fill the empty Map or Set at the root `dst` from one of the same kind at the root `src`.
/// Buckets hold entry positions, so the entries and the hash table copy unchanged.
pub(crate) fn copy_collection(vm: &mut Vm, dst: usize, src: usize) -> Result<(), Value> {
    let read = |vm: &Vm, root: usize| unsafe {
        let cell = &*vm.heap.ptr_to_raw(vm.root_at(root).as_ptr().unwrap()).cast::<CollectionCell>();
        (cell.header, cell.entries, cell.hash_table, cell.pad)
    };
    let (_, entries, table, _) = read(vm, src);
    charge(vm, unsafe { initialized(vm, entries) })?;
    if entries.is_null() {
        return Ok(());
    }
    let saved = vm.roots.handles.len();
    let result = (|| {
        let cell = copy_cell(vm, src, |c| c.entries, false)?;
        let entries = vm.push_root(Value::from_cell(cell));
        let table = if table.is_null() { HeapPtr32::NULL } else { copy_cell(vm, src, |c| c.hash_table, true)? };
        let entries = vm.root_at(entries).as_ptr().unwrap();
        // Object keys hash by address. A collection since `pad` was stamped leaves both tables stale.
        let (header, _, _, pad) = read(vm, src);
        let to = vm.root_at(dst).as_ptr().unwrap();
        // SAFETY: dst roots a live collection, and nothing here allocates.
        unsafe {
            let cell = &mut *vm.heap.ptr_to_raw(to).cast::<CollectionCell>();
            cell.header = CellHeader::new(header.kind().unwrap(), cell.header.flags(), header.aux(), header.extra);
            (cell.entries, cell.hash_table, cell.pad) = (entries, table, pad);
        }
        for cell in [entries, table] {
            if !cell.is_null() {
                vm.heap.write_barrier_ptr(to, cell);
            }
        }
        Ok(())
    })();
    vm.pop_roots(saved);
    result.map_err(|_: OutOfMemory| vm.make_range_error("Out of memory"))
}

/// Fill the new Map or Set at the root `target` from the root `src`. The caller
/// has checked that `set` or `add` is the original.
pub(crate) fn fill(vm: &mut Vm, target: usize, src: usize, is_map: bool) -> Option<Result<(), Value>> {
    let source = vm.root_at(src);
    let same = Some(if is_map { CellKind::Map } else { CellKind::Set });
    // A script can give a weak collection the strong one's adder, which must reject it.
    if header(vm, vm.root_at(target).as_ptr()?).kind() != same {
        return None;
    }
    let span = find(vm, source)?;
    let from_map = span.kind == IterKind::MapEntries;
    if is_map && !from_map && !all_pairs(vm, span) || !is_map && from_map {
        return None;
    }
    // A mostly deleted source is smaller entry by entry.
    let hdr = header(vm, source.as_ptr()?);
    if hdr.kind() == same && hdr.extra as usize * span.stride() * 2 >= span.end {
        return Some(copy_collection(vm, target, src));
    }
    if charge(vm, span.end.saturating_sub(span.first) / span.stride()).is_err() {
        return Some(Err(Value::UNDEFINED));
    }
    let result = if !is_map && span.doubles {
        fill_set_from_doubles(vm, target, src)
    } else {
        fill_from(vm, target, src, is_map, from_map)
    };
    if result.is_ok() {
        finish_cursor(vm, vm.root_at(src));
    }
    Some(result.map_err(|_| vm.make_range_error("Out of memory")))
}

fn fill_set_from_doubles(vm: &mut Vm, target: usize, src: usize) -> Result<(), OutOfMemory> {
    let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
    let count = span.end.saturating_sub(span.first);
    if count == 0 {
        return Ok(());
    }
    let col_ptr = vm.root_at(target).as_ptr().unwrap();
    let empty_target = unsafe {
        let c = &*(vm.heap.ptr_to_raw(col_ptr) as *const CollectionCell);
        (c.entries.is_null() || initialized(vm, c.entries) == 0)
            && c.hash_table.is_null()
            && c.header.extra == 0
            && c.header.aux() == 0
            && c.header.flags() & ibex_heap::FLAG_COLL_HAS_ITER == 0
    };
    let ent_cap = count.max(8) as u32;
    let ht_cap = if count >= 4 {
        (count * 2).next_power_of_two().max(16) as u32
    } else {
        0
    };
    vm.sync_heap_from_state();
    let est_bytes = sv_array_size(ent_cap)
        .saturating_add(if ht_cap != 0 { sv_array_size(ht_cap) } else { 0 });
    let headroom = vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes());
    let all_smi = empty_target
        && count < (1 << 27)
        && est_bytes <= headroom / 2
        && unsafe { span.double_slots(vm) }.iter().all(|&d| {
            let norm = if d == 0.0 { 0.0 } else { d };
            SmallValue::try_pack_inline(Value::from_f64(norm)).is_ok()
        });
    if all_smi {
        let entries = vm.alloc_gc(sv_array_size(ent_cap))?;
        unsafe {
            let ea = vm.heap.ptr_to_raw(entries) as *mut SmallValueArrayCell;
            (*ea).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, ent_cap);
            (*ea).len = 0;
            (*ea).pad = 0;
            let slots = core::slice::from_raw_parts_mut(ea.add(1).cast::<SmallValue>(), ent_cap as usize);
            slots.fill(SmallValue::EMPTY);
        }
        let h_ent = vm.push_root(Value::from_cell(entries));
        let ht = if ht_cap != 0 {
            let ptr = vm.alloc_gc(sv_array_size(ht_cap)).inspect_err(|_| vm.pop_roots(h_ent))?;
            unsafe {
                let hta = vm.heap.ptr_to_raw(ptr) as *mut SmallValueArrayCell;
                (*hta).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, ht_cap);
                (*hta).len = ht_cap;
                (*hta).pad = 0;
                let buckets = core::slice::from_raw_parts_mut(hta.add(1).cast::<SmallValue>(), ht_cap as usize);
                buckets.fill(SmallValue::EMPTY);
            }
            ptr
        } else {
            HeapPtr32::NULL
        };
        let mut entries = vm.root_at(h_ent).as_ptr().unwrap();
        vm.pop_roots(h_ent);
        let mut ht = ht;
        let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
        let n = unsafe {
            let ea = vm.heap.ptr_to_raw(entries) as *mut SmallValueArrayCell;
            let ent_slots = core::slice::from_raw_parts_mut(ea.add(1).cast::<SmallValue>(), ent_cap as usize);
            let mut n = 0usize;
            if ht_cap != 0 {
                let hta = vm.heap.ptr_to_raw(ht) as *mut SmallValueArrayCell;
                let buckets = core::slice::from_raw_parts_mut(hta.add(1).cast::<SmallValue>(), ht_cap as usize);
                let mask = (ht_cap as usize) - 1;
                for &raw_d in span.double_slots(vm) {
                    let d = if raw_d == 0.0 { 0.0 } else { raw_d };
                    let sv = SmallValue::try_pack_inline(Value::from_f64(d)).unwrap_unchecked();
                    let mut pos = (crate::collection_hash::hash_f64_key(d) as usize) & mask;
                    loop {
                        let b = buckets[pos];
                        if b == SmallValue::EMPTY {
                            ent_slots[n] = sv;
                            buckets[pos] = SmallValue::from_smi(n as i32).unwrap_unchecked();
                            n += 1;
                            break;
                        }
                        if ent_slots[(b.0 as i32 >> 3) as usize] == sv {
                            break;
                        }
                        pos = (pos + 1) & mask;
                    }
                }
                (*hta).pad = n as u32;
            } else {
                for &raw_d in span.double_slots(vm) {
                    let d = if raw_d == 0.0 { 0.0 } else { raw_d };
                    let sv = SmallValue::try_pack_inline(Value::from_f64(d)).unwrap_unchecked();
                    if !ent_slots[..n].contains(&sv) {
                        ent_slots[n] = sv;
                        n += 1;
                    }
                }
            }
            (*ea).len = n as u32;
            n
        };
        // Avoid retaining oversized tables when input was dominated by duplicates.
        if ent_cap > 32 && n.saturating_mul(4) < ent_cap as usize {
            let new_ent_cap = n.max(8) as u32;
            let h_old = vm.push_root(Value::from_cell(entries));
            let new_ent = vm.alloc_gc(sv_array_size(new_ent_cap)).inspect_err(|_| vm.pop_roots(h_old))?;
            let old_ent = vm.root_at(h_old).as_ptr().unwrap();
            vm.pop_roots(h_old);
            unsafe {
                let dst = vm.heap.ptr_to_raw(new_ent) as *mut SmallValueArrayCell;
                let src_ea = vm.heap.ptr_to_raw(old_ent) as *const SmallValueArrayCell;
                (*dst).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, new_ent_cap);
                (*dst).len = n as u32;
                (*dst).pad = 0;
                let dst_slots = core::slice::from_raw_parts_mut(dst.add(1).cast::<SmallValue>(), new_ent_cap as usize);
                let src_slots = core::slice::from_raw_parts(src_ea.add(1).cast::<SmallValue>(), n);
                dst_slots[..n].copy_from_slice(src_slots);
                dst_slots[n..].fill(SmallValue::EMPTY);
            }
            let h_new = vm.push_root(Value::from_cell(new_ent));
            let new_ht_cap = if n >= 4 { (n * 2).next_power_of_two().max(16) as u32 } else { 0 };
            let new_ht = if new_ht_cap != 0 {
                let ptr = vm.alloc_gc(sv_array_size(new_ht_cap)).inspect_err(|_| vm.pop_roots(h_new))?;
                let ent_live = vm.root_at(h_new).as_ptr().unwrap();
                unsafe {
                    let hta = vm.heap.ptr_to_raw(ptr) as *mut SmallValueArrayCell;
                    (*hta).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, new_ht_cap);
                    (*hta).len = new_ht_cap;
                    (*hta).pad = n as u32;
                    let buckets = core::slice::from_raw_parts_mut(hta.add(1).cast::<SmallValue>(), new_ht_cap as usize);
                    buckets.fill(SmallValue::EMPTY);
                    let ea = vm.heap.ptr_to_raw(ent_live) as *const SmallValueArrayCell;
                    let ent_slots = core::slice::from_raw_parts(ea.add(1).cast::<SmallValue>(), n);
                    let mask = (new_ht_cap as usize) - 1;
                    for (idx, &sv) in ent_slots.iter().enumerate() {
                        let d = f64::from(sv.0 as i32 >> 3);
                        let mut pos = (crate::collection_hash::hash_f64_key(d) as usize) & mask;
                        while buckets[pos] != SmallValue::EMPTY {
                            pos = (pos + 1) & mask;
                        }
                        buckets[pos] = SmallValue::from_smi(idx as i32).unwrap_unchecked();
                    }
                }
                ptr
            } else {
                HeapPtr32::NULL
            };
            entries = vm.root_at(h_new).as_ptr().unwrap();
            vm.pop_roots(h_new);
            ht = new_ht;
        }
        let col_live = vm.root_at(target).as_ptr().unwrap();
        unsafe {
            let c = &mut *(vm.heap.ptr_to_raw(col_live) as *mut CollectionCell);
            c.entries = entries;
            c.hash_table = ht;
            c.header.extra = n as u32;
            c.pad = 0;
        }
        vm.heap.write_barrier_ptr(col_live, entries);
        if !ht.is_null() {
            vm.heap.write_barrier_ptr(col_live, ht);
        }
        return Ok(());
    }
    for offset in 0..count {
        let span = find(vm, vm.root_at(src)).ok_or(OutOfMemory)?;
        let d = unsafe { span.double_slots(vm)[offset] };
        let col = vm.root_at(target).as_ptr().unwrap();
        crate::collections::set_add(vm, col, Value::from_f64(d), false)?;
    }
    Ok(())
}

fn fill_from(vm: &mut Vm, target: usize, src: usize, is_map: bool, from_map: bool) -> Result<(), OutOfMemory> {
    // Inserting can collect, and that can compact a collection being read.
    let flat = flatten(vm, src)?;
    let result = (|| {
        let len = array_len(vm, vm.root_at(flat).as_ptr().unwrap());
        for i in (0..len).step_by(if from_map { 2 } else { 1 }) {
            let values = vm.root_at(flat).as_ptr().unwrap();
            let first = array_get(vm, values, i);
            let collection = vm.root_at(target).as_ptr().unwrap();
            if !is_map {
                crate::collections::set_add(vm, collection, first, false)?;
                continue;
            }
            let (key, value) = if from_map {
                (first, array_get(vm, values, i + 1))
            } else {
                let pair = first.as_ptr().unwrap();
                (array_get(vm, pair, 0), array_get(vm, pair, 1))
            };
            crate::collections::map_set(vm, collection, key, value, false)?;
        }
        Ok(())
    })();
    vm.pop_roots(flat);
    result
}

/// Each value is an array holding its own first two elements, so reading them runs no getter.
fn all_pairs(vm: &Vm, span: Span) -> bool {
    if span.doubles {
        return span.first >= span.end;
    }
    let pick = usize::from(span.kind == IterKind::MapValues);
    unsafe { span.slots(vm) }.chunks_exact(span.stride()).filter(|e| e[0] != SmallValue::EMPTY).all(|entry| {
        let value = vm.unpack_small_value(entry[pick]);
        value.as_ptr().filter(|_| value.is_object()).is_some_and(|p| {
            let hdr = header(vm, p);
            hdr.kind() == Some(CellKind::Array)
                && hdr.aux() <= ElementsKind::HoleyValues as u16
                && crate::array::array_get_dense(vm, p, 0).is_some()
                && crate::array::array_get_dense(vm, p, 1).is_some()
        })
    })
}

#[cfg(test)]
mod packed_double_and_set_tests {
    use super::*;
    use crate::array::{
        MAX_DENSE_ARRAY_CAP, alloc_array_filled_undefined, array_get, array_push_slice, array_set,
    };
    use crate::VmConfig;
    use ibex_compile::{CompileOptions, compile_source};

    fn make_vm(gc_stress: bool) -> Vm {
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm
    }

    #[test]
    fn array_push_slice_preserves_mixed_doubles_strings_and_objects_under_gc_stress() {
        for gc_stress in [false, true] {
            let mut vm = make_vm(gc_stress);

            // 1. Empty PackedDouble target receiving mixed boxed doubles + bool + string + object.
            let arr = alloc_array_filled_undefined(&mut vm, 0).expect("empty arr");
            let r_arr = vm.push_root(Value::from_object(arr));
            let s = vm.alloc_str("hello").expect("str");
            let r_s = vm.push_root(Value::from_string(s));
            let op = vm.roots.intrinsics.object_proto;
            let obj = crate::object::alloc_object_with_proto(&mut vm, op, 0).expect("obj");
            let r_obj = vm.push_root(Value::from_object(obj));

            let batch = [
                Value::from_f64(1.5),
                Value::from_f64(2.5),
                Value::TRUE,
                vm.root_at(r_s),
                vm.root_at(r_obj),
                Value::from_f64(3.25),
            ];
            let p = vm.root_at(r_arr).as_ptr().unwrap();
            assert_eq!(array_push_slice(&mut vm, p, &batch).expect("push mixed"), 6);
            vm.collect_minor().expect("minor gc");

            let p = vm.root_at(r_arr).as_ptr().unwrap();
            assert_eq!(array_get(&vm, p, 0).as_f64(), Some(1.5));
            assert_eq!(array_get(&vm, p, 1).as_f64(), Some(2.5));
            assert_eq!(array_get(&vm, p, 2), Value::TRUE);
            assert_eq!(array_get(&vm, p, 3), vm.root_at(r_s));
            assert_eq!(array_get(&vm, p, 4), vm.root_at(r_obj));
            assert_eq!(array_get(&vm, p, 5).as_f64(), Some(3.25));

            // 2. Full PackedValues array already holding boxed doubles grown by another mixed batch.
            let pv = alloc_array_filled_undefined(&mut vm, 4).expect("pv");
            let r_pv = vm.push_root(Value::from_object(pv));
            for (idx, num) in [10.5, 20.5, 30.5, 40.5].into_iter().enumerate() {
                let p = vm.root_at(r_pv).as_ptr().unwrap();
                array_set(&mut vm, p, idx, Value::from_f64(num)).expect("set");
            }
            let batch2 = [Value::from_f64(50.5), Value::from_f64(60.5), vm.root_at(r_s)];
            let p = vm.root_at(r_pv).as_ptr().unwrap();
            assert_eq!(array_push_slice(&mut vm, p, &batch2).expect("grow pv"), 7);
            vm.collect_minor().expect("minor gc 2");

            let p = vm.root_at(r_pv).as_ptr().unwrap();
            for (idx, expected) in [10.5, 20.5, 30.5, 40.5, 50.5, 60.5].into_iter().enumerate() {
                assert_eq!(array_get(&vm, p, idx).as_f64(), Some(expected));
            }
            assert_eq!(array_get(&vm, p, 6), vm.root_at(r_s));

            // 3. PackedDouble array stays PackedDouble on numeric pushes.
            let num_arr = alloc_array_filled_undefined(&mut vm, 0).expect("num arr");
            let r_num = vm.push_root(Value::from_object(num_arr));
            let nums = [Value::from_f64(1.0), Value::from_f64(2.5), Value::from_f64(-0.0)];
            let p = vm.root_at(r_num).as_ptr().unwrap();
            assert_eq!(array_push_slice(&mut vm, p, &nums).expect("push nums"), 3);
            let p = vm.root_at(r_num).as_ptr().unwrap();
            assert_eq!(header(&vm, p).aux(), ElementsKind::PackedDouble as u16);
            assert_eq!(array_get(&vm, p, 1).as_f64(), Some(2.5));

            vm.pop_roots(r_arr);
        }
    }

    #[test]
    fn alloc_array_filled_undefined_bounds_and_dense_elements() {
        let mut vm = make_vm(false);
        let a16 = alloc_array_filled_undefined(&mut vm, 16).expect("len 16");
        assert_eq!(array_len(&vm, a16), 16);
        for i in 0..16 {
            assert!(crate::array::array_has(&vm, a16, i));
            assert_eq!(array_get(&vm, a16, i), Value::UNDEFINED);
        }
        assert!(alloc_array_filled_undefined(&mut vm, MAX_DENSE_ARRAY_CAP + 1).is_err());
        assert!(!vm.heap.is_poisoned(), "rejecting oversized len must not poison heap");
        #[cfg(target_pointer_width = "64")]
        assert!(alloc_array_filled_undefined(&mut vm, 1usize << 32).is_err());
    }

    #[test]
    fn bulk_set_from_doubles_handles_edge_values_compaction_iter_flag_and_spread() {
        for gc_stress in [false, true] {
            let mut vm = make_vm(gc_stress);
            let ibc = compile_source(
                r#"
                // 1. Sizes 3, 4, 5 and duplicates + -0 normalization + has/add/delete.
                const s3 = new Set([1, 2, 1]);
                const s4 = new Set([1, 2, 3, -0]);
                const s5 = new Set([10, 20, 30, 40, 50]);
                const okSmall = s3.size === 2 && s3.has(1) && s3.has(2)
                    && s4.size === 4 && s4.has(0) && s4.has(-0) && Object.is([...s4][3], 0)
                    && s5.size === 5 && s5.delete(30) && !s5.has(30) && s5.add(60).size === 5;

                // 2. Fractions, NaN, and SMI boundary values fall back cleanly.
                const smiMin = -268435456;
                const smiMax = 268435455;
                const edge = new Set([
                    smiMin - 1, smiMin, smiMax, smiMax + 1,
                    1.5, NaN, NaN, -0, 0
                ]);
                const okEdge = edge.size === 7
                    && edge.has(smiMin - 1) && edge.has(smiMin)
                    && edge.has(smiMax) && edge.has(smiMax + 1)
                    && edge.has(1.5) && edge.has(NaN) && edge.has(0);

                // 3. Large duplicate-heavy input compacts cleanly and stays searchable.
                const dups = [];
                for (let i = 0; i < 400; i++) dups.push(i % 2);
                const sDup = new Set(dups);
                const okDup = sDup.size === 2 && sDup.has(0) && sDup.has(1) && !sDup.has(2)
                    && sDup.add(9).size === 3;

                // 4. Large unique input (1000 elements) with hash table lookup and delete.
                const big = [];
                for (let i = 0; i < 1000; i++) big.push(i);
                const sBig = new Set(big);
                const okBig = sBig.size === 1000 && sBig.has(0) && sBig.has(999)
                    && sBig.delete(500) && sBig.size === 999 && !sBig.has(500);

                // 5. Spread and Array.from of PackedDouble into PackedDouble and PackedValues.
                const src = [1.5, 2.5, 3.5];
                const sp1 = [...src];
                const sp2 = [0.5, ...src];
                const sp3 = ["head", ...src];
                const af = Array.from(src);
                const okSpread = sp1.length === 3 && sp1[1] === 2.5
                    && sp2.length === 4 && sp2[0] === 0.5 && sp2[3] === 3.5
                    && sp3.length === 4 && sp3[0] === "head" && sp3[2] === 2.5
                    && af.length === 3 && af[2] === 3.5;

                // 6. Accessor for Set.prototype.add that creates an iterator before fill.
                let capturedIter;
                const origAdd = Set.prototype.add;
                Object.defineProperty(Set.prototype, "add", {
                    configurable: true,
                    get() {
                        capturedIter = this.values();
                        return origAdd;
                    }
                });
                const sIter = new Set([7, 8, 9, 10]);
                Object.defineProperty(Set.prototype, "add", {
                    configurable: true,
                    writable: true,
                    value: origAdd
                });
                const iterated = [...capturedIter];
                const okIter = sIter.size === 4 && iterated.length === 4 && iterated[0] === 7 && iterated[3] === 10;

                globalThis.__out = (okSmall && okEdge && okDup && okBig && okSpread && okIter) ? 1 : 0;
                globalThis.__sDup = sDup;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile");
            vm.run_module(ibc).expect("run");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            let a_out = vm.roots.atoms.intern("__out");
            assert_eq!(
                crate::object::get_prop_by_atom(&mut vm, g, a_out).as_f64(),
                Some(1.0),
                "gc_stress={gc_stress}"
            );
            // Verify duplicate compaction kept sDup's backing storage small.
            let a_dup = vm.roots.atoms.intern("__sDup");
            let dup_set = crate::object::get_prop_by_atom(&mut vm, g, a_dup);
            let c = unsafe { &*(vm.heap.ptr_to_raw(dup_set.as_ptr().unwrap()) as *const CollectionCell) };
            assert!(header(&vm, c.entries).extra <= 16, "entries should be compacted");
            assert!(c.hash_table.is_null(), "2-element compacted Set should drop hash table");
        }
    }
}
