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
    ArrayCell, CellHeader, CellKind, CollectionCell, ElementsKind, FLAG_ARRAY_HAS_INDEX_PROPS,
    FLAG_FROZEN, OutOfMemory, SmallValueArrayCell, TypedArrayCell, sv_array_size,
};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// The unread slots of a source. Allocation invalidates the pointer.
#[derive(Clone, Copy)]
struct Span {
    storage: HeapPtr32,
    kind: IterKind,
    first: usize,
    end: usize,
}

impl Span {
    fn stride(self) -> usize {
        if matches!(self.kind, IterKind::MapKeys | IterKind::MapValues | IterKind::MapEntries) { 2 } else { 1 }
    }

    /// SAFETY: call only before the next allocation, on the span `find` returned.
    unsafe fn slots<'a>(self, vm: &Vm) -> &'a [SmallValue] {
        if self.storage.is_null() || self.first >= self.end {
            return &[];
        }
        unsafe {
            let base = vm.heap.ptr_to_raw(self.storage).add(core::mem::size_of::<SmallValueArrayCell>());
            core::slice::from_raw_parts(base.cast::<SmallValue>().add(self.first), self.end - self.first)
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
            Some(Span { storage, kind, first: 0, end: unsafe { initialized(vm, storage) } })
        }
        _ => {
            let (kind, target, storage, index) = direct_cursor(vm, ptr)?;
            if kind == IterKind::ArrayValues {
                return array_span(vm, target, index);
            }
            let mut span = Span { storage, kind, first: 0, end: unsafe { initialized(vm, storage) } };
            span.first = index.saturating_mul(span.stride());
            Some(span)
        }
    }
}

fn array_span(vm: &mut Vm, ptr: HeapPtr32, first: usize) -> Option<Span> {
    let hdr = header(vm, ptr);
    if hdr.kind() != Some(CellKind::Array)
        || hdr.meta & FLAG_ARRAY_HAS_INDEX_PROPS != 0
        || !matches!(hdr.aux(), k if k == ElementsKind::PackedValues as u16 || k == ElementsKind::HoleyValues as u16)
        || builtin_is_fast_array(vm, &[Value::from_object(ptr)]) != Value::TRUE
    {
        return None;
    }
    let storage = unsafe { (*vm.heap.ptr_to_raw(ptr).cast::<ArrayCell>()).storage };
    let span = Span { storage, kind: IterKind::ArrayValues, first, end: hdr.extra as usize };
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
    if hdr.kind() != Some(CellKind::Array)
        || hdr.meta & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS) != 0
        || !(values || hdr.extra == 0 && hdr.aux() == ElementsKind::PackedDouble as u16)
    {
        return None;
    }
    let Some(span) = span else {
        return Some(append_numbers(vm, dst, src, numbers?));
    };
    let result = if span.kind == IterKind::MapEntries { append_pairs(vm, dst, src) } else { copy(vm, dst, src) };
    if result.is_ok() {
        finish_cursor(vm, vm.root_at(src));
    }
    Some(result)
}

/// `Array.from(src)` for a source that needs no protocol.
pub(crate) fn to_array(vm: &mut Vm, src: Value) -> Option<Result<Value, Value>> {
    if let Err(stopped) = charge_source(vm, src)? {
        return Some(Err(stopped));
    }
    let saved = vm.push_root(src);
    let out = alloc_array(vm, 0, ElementsKind::PackedValues);
    let out = out.and_then(|array| {
        let dst = vm.push_root(Value::from_object(array));
        append(vm, dst, saved).unwrap_or(Err(OutOfMemory)).map(|()| vm.root_at(dst))
    });
    vm.pop_roots(saved);
    Some(out.map_err(|_| vm.make_range_error("Out of memory")))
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
    let flat = flatten(vm, src)?;
    let result = (|| {
        for i in (0..array_len(vm, vm.root_at(flat).as_ptr().unwrap())).step_by(2) {
            let pair = alloc_array(vm, 2, ElementsKind::PackedValues)?;
            let pair = vm.push_root(Value::from_object(pair));
            for i in [i, i + 1] {
                let value = array_get(vm, vm.root_at(flat).as_ptr().unwrap(), i);
                array_push(vm, vm.root_at(pair).as_ptr().unwrap(), value)?;
            }
            array_push(vm, vm.root_at(dst).as_ptr().unwrap(), vm.root_at(pair))?;
            vm.pop_roots(pair);
        }
        Ok(())
    })();
    vm.pop_roots(flat);
    result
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
    let result = fill_from(vm, target, src, is_map, from_map);
    if result.is_ok() {
        finish_cursor(vm, vm.root_at(src));
    }
    Some(result.map_err(|_| vm.make_range_error("Out of memory")))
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
