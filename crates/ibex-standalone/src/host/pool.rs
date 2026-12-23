//! Short Buffers carved from the shared slab without entering the shim.
//!
//! @ref LLP 0019.003#32-binary-data — the shim and these leaves share one state
//! array, hidden on `Buffer`. A detached call, a subclass or a copy of the
//! statics has no such property and runs the shim.
use super::bytes::{ascii, bytes, charge, index, plain, read_target, subview, with_proto};
use ibex_heap::{CellHeader, CellKind, ClosureCell, ObjectCell, TypedArrayKind};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::Vm;
use ibex_vm::array::{array_get, array_len, array_set};
use ibex_vm::typed_array::alloc_typed_array;

pub(super) const STATE: &str = "\0@bufferPool";

// Keep in sync with `slab` in cli_buffer.js.
const BYTES: usize = 0;
const PROTOTYPE: usize = 1;
const NEXT: usize = 2;
const SIZE: usize = 3;
const FULL: usize = 4;

/// Offsets up to here fit an array slot, so storing one never allocates.
const MAX_POOL: usize = 1 << 28;

/// Whether to allocate this size here. The shim makes larger Buffers itself,
/// and reports a size that the heap could never hold.
fn small(vm: &Vm, len: usize) -> bool {
    len <= 1 << 20 && len < vm.heap.max_heap_bytes / 4
}

/// An own data property of a function.
fn own(vm: &Vm, object: Value, atom: u32) -> Option<Value> {
    let ptr = object.as_ptr().filter(|_| object.is_object())?;
    // SAFETY: an object value refers to a live cell, checked for the closure
    // layout, whose properties are null or a live object.
    let (props, shape) = unsafe {
        let raw = vm.heap.ptr_to_raw(ptr);
        if (*(raw as *const CellHeader)).kind() != Some(CellKind::Closure) {
            return None;
        }
        let props = (*(raw as *const ClosureCell)).props;
        if props.is_null() {
            return None;
        }
        (props, (*(vm.heap.ptr_to_raw(props) as *const ObjectCell)).header.extra)
    };
    let desc = vm.shapes.lookup(shape, atom)?;
    (desc.attrs & ibex_vm::shape::PROP_ACCESSOR == 0)
        .then(|| ibex_vm::object::read_own_slot(vm, props, desc.slot))
}

fn state(vm: &Vm, buffer: Value) -> Option<HeapPtr32> {
    own(vm, buffer, vm.roots.atoms.lookup_internal(STATE)?)?.as_ptr()
}

struct Room {
    state: HeapPtr32,
    bytes: Value,
    start: usize,
    len: usize,
}

/// Find room for `len` bytes under the rules that the slab was built with.
/// They hold while `Buffer.poolSize` is unchanged.
fn room(vm: &Vm, buffer: Value, state: HeapPtr32, len: usize) -> Option<Room> {
    let size = array_get(vm, state, SIZE);
    if own(vm, buffer, vm.roots.atoms.lookup("poolSize")?)?.as_f64() != size.as_f64() {
        return None;
    }
    let size = index(size).filter(|&size| size <= MAX_POOL)?;
    let start = index(array_get(vm, state, NEXT))?;
    (len > 0 && len < size / 2 && start + len <= size).then(|| Room {
        state,
        bytes: array_get(vm, state, BYTES),
        start,
        len,
    })
}

fn oom(vm: &mut Vm) -> Value {
    super::throw_io(vm, "Out of memory allocating Buffer")
}

/// Reserve the room and return a Buffer over it. The arguments may have moved
/// by the time this fails, so the call can no longer fall back.
fn take(vm: &mut Vm, room: Room) -> Result<Option<Value>, Value> {
    let proto = array_get(vm, room.state, PROTOTYPE);
    let next = (room.start + room.len).next_multiple_of(8);
    if array_set(vm, room.state, NEXT, Value::from_f64(next as f64)).is_err() {
        return Err(oom(vm));
    }
    charge(vm, room.len)?;
    match subview(vm, room.bytes, room.start, room.len, proto) {
        Some(view) => Ok(Some(view)),
        None => Err(oom(vm)),
    }
}

fn fresh(vm: &mut Vm, state: HeapPtr32, len: usize) -> Result<Value, Value> {
    let proto = array_get(vm, state, PROTOTYPE);
    with_proto(vm, proto, |vm| alloc_typed_array(vm, TypedArrayKind::Uint8, len)).ok_or_else(|| oom(vm))
}

/// `Buffer.alloc(size)`: zeroed storage of its own.
pub(super) fn alloc(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let &[size] = args else { return Ok(None) };
    let found = index(size).filter(|&n| small(vm, n)).zip(state(vm, this));
    let Some((len, state)) = found else {
        return Ok(None);
    };
    fresh(vm, state, len).map(Some)
}

/// `Buffer.allocUnsafe(size)` inside the slab.
pub(super) fn alloc_unsafe(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let &[size] = args else { return Ok(None) };
    let room = index(size).zip(state(vm, this)).and_then(|(len, state)| room(vm, this, state, len));
    match room {
        Some(room) => take(vm, room),
        None => Ok(None),
    }
}

/// `Buffer.from` for ASCII text or a byte view that fits the slab.
pub(super) fn from(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let source = match *args {
        [source] => source,
        [source, encoding] if encoding.is_undefined() => source,
        // ASCII text has the same bytes in all of these.
        [source, encoding]
            if source.is_string()
                && matches!(ascii(vm, encoding), Some(b"utf8" | b"utf-8" | b"latin1" | b"binary" | b"ascii")) =>
        {
            source
        }
        _ => return Ok(None),
    };
    let copied = (|| {
        let data = if source.is_string() { ascii(vm, source) } else { plain(vm, source) }?;
        let (from, len) = (data.as_ptr(), data.len());
        let room = room(vm, this, state(vm, this)?, len)?;
        let target = read_target(vm, room.bytes, room.start + len)?;
        // SAFETY: both ranges were just checked, nothing has run since, and no
        // other view covers a part of the slab that is not reserved yet.
        unsafe { std::ptr::copy_nonoverlapping(from, target[room.start..].as_mut_ptr(), len) };
        Some(room)
    })();
    match copied {
        Some(room) => take(vm, room),
        None => Ok(None),
    }
}

/// Copy the views in an array to `target` in order. The caller has measured them.
fn gather(vm: &mut Vm, list: HeapPtr32, target: Value, mut at: usize, end: usize) -> Option<()> {
    for i in 0..array_len(vm, list) {
        let source = bytes(vm, array_get(vm, list, i))?;
        let (from, len) = (source.as_ptr(), source.len());
        let to = read_target(vm, target, end)?.get_mut(at..at + len)?;
        // SAFETY: both ranges were just checked and nothing has run since.
        // The target is new storage or an unreserved part of the slab.
        unsafe { std::ptr::copy_nonoverlapping(from, to.as_mut_ptr(), len) };
        at += len;
    }
    Some(())
}

/// `Buffer.concat(list)` for an array of plain views.
pub(super) fn concat(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let &[list] = args else { return Ok(None) };
    let measured = (|| {
        let state = state(vm, this)?;
        let array = list.as_ptr().filter(|_| list.is_object())?;
        let mut sum = 0;
        for i in 0..array_len(vm, array) {
            sum += bytes(vm, array_get(vm, array, i))?.len();
        }
        Some((state, array, sum)).filter(|_| sum > 0 && small(vm, sum))
    })();
    let Some((state, array, sum)) = measured else {
        return Ok(None);
    };
    charge(vm, array_len(vm, array) * 16)?;
    if let Some(room) = room(vm, this, state, sum) {
        return match gather(vm, array, room.bytes, room.start, room.start + sum) {
            Some(()) => take(vm, room),
            None => Ok(None),
        };
    }
    // The result belongs in a slab. Ask the shim for a new one, or a first one.
    if index(array_get(vm, state, SIZE)).is_none_or(|size| size == 0 || sum < size / 2) {
        // The slot holds a small integer, so this store never allocates.
        let _ = array_set(vm, state, FULL, Value::from_f64(1.0));
        return Ok(None);
    }
    let root = vm.push_root(list);
    let out = fresh(vm, state, sum);
    let list = vm.root_at(root).as_ptr();
    vm.pop_roots(root);
    let (out, list) = (out?, list.ok_or(Value::UNDEFINED)?);
    charge(vm, sum)?;
    match gather(vm, list, out, 0, sum) {
        Some(()) => Ok(Some(out)),
        None => Err(super::throw_io(vm, "Buffer.concat list changed")),
    }
}
