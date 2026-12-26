//! Move whole blocks of a plain array instead of one element at a time.
//!
//! A plain array has the original prototype, no named properties, and no hole
//! among the elements to move, so no script can observe the order of the moves.
//! @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch — the same storage checks as direct iteration

use crate::array::{MAX_DENSE_ARRAY_CAP, array_len, array_push, array_transition_double_to_values};
use crate::pic_cache::{refresh_array_push_clean_epoch, try_fast_array_slice};
use crate::vm::Vm;
use ibex_heap::{
    ArrayCell, CellHeader, CellKind, DoubleArrayCell, ElementsKind, FLAG_ARRAY_HAS_INDEX_PROPS,
    FLAG_FROZEN, SmallValueArrayCell,
};
use ibex_value::{HeapPtr32, SmallValue, Value};

enum Slots<'a> {
    Doubles(&'a mut [f64]),
    Values(&'a mut [SmallValue]),
}

/// The elements of a plain array that moves those from `start` on. Allocation invalidates the slice.
fn plain<'a>(vm: &mut Vm, value: Value, start: usize) -> Option<(HeapPtr32, Slots<'a>)> {
    let ptr = value.as_ptr().filter(|_| value.is_object())?;
    refresh_array_push_clean_epoch(vm);
    if vm.state.array_push_clean_epoch != vm.shapes.proto_epoch {
        return None;
    }
    // SAFETY: the kind is checked before the cell is read as an array, and the
    // storage length bounds the slice.
    unsafe {
        let raw = vm.heap.ptr_to_raw(ptr);
        let hdr = *raw.cast::<CellHeader>();
        if hdr.kind() != Some(CellKind::Array) || hdr.meta & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS) != 0 {
            return None;
        }
        let array = &*raw.cast::<ArrayCell>();
        if !array.props.is_null() || array.proto != vm.roots.intrinsics.array_proto || array.storage.is_null() {
            return None;
        }
        let len = hdr.extra as usize;
        let storage = vm.heap.ptr_to_raw(array.storage);
        if hdr.aux() == ElementsKind::PackedDouble as u16 {
            let cell = storage.cast::<DoubleArrayCell>();
            return ((*cell).len as usize >= len)
                .then(|| (ptr, Slots::Doubles(core::slice::from_raw_parts_mut(cell.add(1).cast(), len))));
        }
        if hdr.aux() != ElementsKind::PackedValues as u16 && hdr.aux() != ElementsKind::HoleyValues as u16 {
            return None;
        }
        let cell = storage.cast::<SmallValueArrayCell>();
        if ((*cell).len as usize) < len {
            return None;
        }
        let slots = core::slice::from_raw_parts_mut(cell.add(1).cast::<SmallValue>(), len);
        (!slots.get(start..)?.contains(&SmallValue::EMPTY)).then_some((ptr, Slots::Values(slots)))
    }
}

fn charge(vm: &mut Vm, moved: usize) -> Result<(), Value> {
    if moved >= 1024 {
        vm.charge_runtime_fuel(moved as u64 / 4).map_err(|_| Value::UNDEFINED)?;
    }
    Ok(())
}

pub(crate) fn reverse(vm: &mut Vm, this: Value) -> Result<bool, Value> {
    let Some((ptr, _)) = plain(vm, this, 0) else { return Ok(false) };
    charge(vm, array_len(vm, ptr))?;
    match plain(vm, this, 0) {
        Some((_, Slots::Doubles(s))) => s.reverse(),
        Some((_, Slots::Values(s))) => s.reverse(),
        None => return Ok(false),
    }
    Ok(true)
}

/// Insert `args` before the element at `start`: append them, then rotate them into place.
fn insert(vm: &mut Vm, this: Value, start: usize, args: &[Value]) -> Result<(), Value> {
    if args.is_empty() {
        return Ok(());
    }
    let saved = vm.push_root(this);
    for &arg in args {
        vm.push_root(arg);
    }
    for i in 1..=args.len() {
        let (array, value) = (vm.root_at(saved).as_ptr().unwrap(), vm.root_at(saved + i));
        if array_push(vm, array, value).is_err() {
            vm.pop_roots(saved);
            return Err(vm.make_range_error("Out of memory"));
        }
    }
    let this = vm.root_at(saved);
    vm.pop_roots(saved);
    match plain(vm, this, start) {
        Some((_, Slots::Doubles(s))) => s[start..].rotate_right(args.len()),
        Some((_, Slots::Values(s))) => s[start..].rotate_right(args.len()),
        None => unreachable!("appending to a plain array leaves it plain"),
    }
    Ok(())
}

pub(crate) fn unshift(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let Some((ptr, _)) = plain(vm, this, 0) else { return Ok(None) };
    let len = array_len(vm, ptr);
    if len + args.len() > MAX_DENSE_ARRAY_CAP {
        return Ok(None);
    }
    charge(vm, len)?;
    insert(vm, this, 0, args)?;
    Ok(Some(Value::from_f64((len + args.len()) as f64)))
}

/// `this.splice(start, count, ...items)`, with `start` and `count` already in range.
pub(crate) fn splice(
    vm: &mut Vm,
    this: Value,
    start: u64,
    count: u64,
    items: &[Value],
) -> Result<Option<Value>, Value> {
    let (start, count) = (start as usize, count as usize);
    let Some((ptr, _)) = plain(vm, this, start) else { return Ok(None) };
    let len = array_len(vm, ptr);
    // Converting the arguments can run script that shortens the array.
    if start + count > len || len + items.len() > MAX_DENSE_ARRAY_CAP {
        return Ok(None);
    }
    charge(vm, len - start)?;
    let saved = vm.push_root(this);
    for &item in items {
        vm.push_root(item);
    }
    let range = [Value::from_f64(start as f64), Value::from_f64((start + count) as f64)];
    let removed = match try_fast_array_slice(vm, this, &range) {
        Ok(Some(removed)) => removed,
        other => {
            vm.pop_roots(saved);
            return other;
        }
    };
    let this = vm.root_at(saved);
    let items: Vec<Value> = (1..=items.len()).map(|i| vm.root_at(saved + i)).collect();
    vm.pop_roots(saved);
    let saved = vm.push_root(removed);
    let array = vm.push_root(this);
    let inserted = insert(vm, this, start, &items);
    let (removed, this) = (vm.root_at(saved), vm.root_at(array));
    vm.pop_roots(saved);
    inserted?;
    if count != 0 {
        remove(vm, this, start + items.len(), count);
    }
    Ok(Some(removed))
}

fn remove(vm: &mut Vm, this: Value, start: usize, count: usize) {
    let Some((ptr, slots)) = plain(vm, this, start) else {
        unreachable!("inserting into a plain array leaves it plain")
    };
    let len = array_len(vm, ptr) - count;
    // SAFETY: `ptr` is an array, and `slots` shows which storage it has.
    unsafe {
        let array = vm.heap.ptr_to_raw(ptr).cast::<ArrayCell>();
        let storage = vm.heap.ptr_to_raw((*array).storage);
        match slots {
            Slots::Doubles(s) => {
                s.copy_within(start + count.., start);
                (*storage.cast::<DoubleArrayCell>()).len = len as u32;
            }
            Slots::Values(s) => {
                s.copy_within(start + count.., start);
                s[len..].fill(SmallValue::EMPTY);
                (*storage.cast::<SmallValueArrayCell>()).len = len as u32;
            }
        }
        (*array).header.extra = len as u32;
    }
}

/// Append the plain array at the root `src` to the plain array at the root `dst`,
/// if `dst` holds exactly `at` elements.
pub(crate) fn concat(vm: &mut Vm, dst: usize, src: usize, at: u64) -> Result<bool, Value> {
    let (target, source) = (vm.root_at(dst), vm.root_at(src));
    let (count, doubles) = match plain(vm, source, 0) {
        Some((_, Slots::Doubles(from))) => (from.len(), true),
        Some((_, Slots::Values(from))) => (from.len(), false),
        None => return Ok(false),
    };
    let Some((to, slots)) = plain(vm, target, 0) else { return Ok(false) };
    if array_len(vm, to) as u64 != at {
        return Ok(false);
    }
    if count == 0 {
        return Ok(true);
    }
    let to_doubles = matches!(slots, Slots::Doubles(_));
    charge(vm, count)?;
    // Keep numbers unboxed while there is nothing else, and box them before the first other value.
    if doubles && at == 0 && !to_doubles {
        let to = vm.root_at(dst).as_ptr().unwrap();
        // SAFETY: `plain` found an array. An empty one needs no storage.
        unsafe {
            let array = vm.heap.ptr_to_raw(to).cast::<ArrayCell>();
            (*array).header = CellHeader::new(CellKind::Array, (*array).header.flags(), ElementsKind::PackedDouble as u16, 0);
            (*array).storage = HeapPtr32::NULL;
        }
    } else if !doubles && to_doubles {
        let to = vm.root_at(dst).as_ptr().unwrap();
        array_transition_double_to_values(vm, to, ElementsKind::PackedValues, at as usize)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    match crate::direct_iter::append(vm, dst, src) {
        Some(done) => done.map(|()| true).map_err(|_| vm.make_range_error("Out of memory")),
        None => Ok(false),
    }
}
