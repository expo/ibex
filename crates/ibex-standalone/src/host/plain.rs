//! @ref LLP 0019.003#33-assertions — compare and copy plain data without guest
//! code. Undefined means that some value needs the complete JS algorithm: an
//! accessor, a hole, a cycle, an internal slot, a class with a tag, or a function.
use ibex_heap::{
    ArrayCell, CellHeader, CellKind, CollectionCell, ElementsKind, ObjectCell, TypedArrayCell,
};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::{
    Vm,
    array::{alloc_array, array_get, array_has, array_len, array_set, array_set_length},
    collections::{
        SYM_TO_STRING_TAG, alloc_collection, collection_entry_values, collection_size, map_get,
        map_set, same_value, set_add, set_has,
    },
    date::{construct_date_obj, read_own_date_ms},
    descriptor::order_own_prop_keys,
    object::{alloc_object_with_proto, put_own_prop_unchecked, read_own_slot, set_prototype_of},
    shape::{PROP_ACCESSOR, PROP_ENUMERABLE, SHAPE_FLAG_GENERATOR, SHAPE_FLAG_ITERATOR},
    string::AtomKind,
};
use std::{collections::HashMap, rc::Rc};

pub(super) const EQUAL: u16 = 193;
pub(super) const CLONE: u16 = 194;
pub(super) const OPS: &[(&str, u16)] = &[("plainEqual", EQUAL), ("plainClone", CLONE)];

const MAX_DEPTH: usize = 128;
type Keys = Rc<[(u32, u32)]>;

#[derive(Default)]
struct Walk {
    keys: HashMap<u32, Option<Keys>>,
    protos: Vec<HeapPtr32>,
    /// A root holding the runtime's own Date.prototype, which the shim passes to a copy.
    date_proto: usize,
    steps: u64,
    stopped: bool,
}

/// How many steps to compare before polling for a stop.
const POLL: u64 = 1 << 16;

fn header(vm: &Vm, ptr: HeapPtr32) -> CellHeader {
    // SAFETY: the callers hold a live object and copy its header before any allocation.
    unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) }
}

fn object_proto(vm: &Vm, ptr: HeapPtr32) -> HeapPtr32 {
    // SAFETY: the callers checked for CellKind::Object.
    unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ObjectCell)).proto }
}

fn is_dense(vm: &Vm, ptr: HeapPtr32) -> bool {
    // SAFETY: the callers checked for CellKind::Array.
    let array = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ArrayCell) };
    array.props.is_null()
        && array.proto == vm.roots.intrinsics.array_proto
        && (array.header.aux() <= ElementsKind::PackedValues as u16
            || (0..array_len(vm, ptr)).all(|i| array_has(vm, ptr, i)))
}

/// The entries of an ordinary Map or Set, and how many values each one takes.
fn entries(vm: &Vm, ptr: HeapPtr32, kind: CellKind) -> Option<(Vec<Value>, usize)> {
    let intrinsics = &vm.roots.intrinsics;
    let (proto, stride) = match kind {
        CellKind::Map => (intrinsics.map_proto, 2),
        CellKind::Set => (intrinsics.set_proto, 1),
        _ => return None,
    };
    // SAFETY: both kinds use this layout.
    let cell = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const CollectionCell) };
    (cell.proto == proto && cell.props.is_null())
        .then(|| (collection_entry_values(vm, ptr, stride), stride))
}

/// The time of a Date with no other properties.
fn date(vm: &Vm, value: Value, shape: u32) -> Option<f64> {
    let ms = read_own_date_ms(vm, value)?;
    (vm.shapes.own_keys_in_order(shape).len() == 1).then_some(ms)
}

impl Walk {
    /// Enumerable own names and slots in property order, or None for exotic layouts.
    fn keys(&mut self, vm: &Vm, shape: u32) -> Option<Keys> {
        if let Some(keys) = self.keys.get(&shape) {
            return keys.clone();
        }
        let flags = vm.shapes.get(shape).flags;
        let all = vm.shapes.own_keys_in_order(shape);
        let plain = flags & (SHAPE_FLAG_GENERATOR | SHAPE_FLAG_ITERATOR) == 0
            && all.iter().all(|&(atom, desc)| {
                desc.attrs & PROP_ACCESSOR == 0
                    && matches!(vm.roots.atoms.kind(atom), AtomKind::JsString)
            });
        let keys = plain.then(|| {
            order_own_prop_keys(&vm.roots.atoms, all)
                .into_iter()
                .filter(|(_, desc)| desc.attrs & PROP_ENUMERABLE != 0)
                .map(|(atom, desc)| (atom, desc.slot))
                .collect()
        });
        self.keys.insert(shape, keys.clone());
        keys
    }

    // Errors and tagged classes compare more than their enumerable properties.
    fn ordinary_proto(&mut self, vm: &Vm, proto: HeapPtr32) -> bool {
        if proto.is_null() || self.protos.contains(&proto) {
            return true;
        }
        let tag = vm.roots.atoms.lookup_symbol(SYM_TO_STRING_TAG);
        let mut next = proto;
        for _ in 0..32 {
            if next.is_null() {
                self.protos.push(proto);
                return true;
            }
            let h = header(vm, next);
            if h.kind() != Some(CellKind::Object)
                || next == vm.roots.intrinsics.error_proto
                || tag.is_some_and(|atom| vm.shapes.lookup(h.extra, atom).is_some())
            {
                return false;
            }
            next = object_proto(vm, next);
        }
        false
    }

    /// Shared references are compared once per path to them, so this can take
    /// exponential time. It allocates nothing in the VM's heap.
    fn equal(&mut self, vm: &mut Vm, a: Value, b: Value, path: &mut Vec<Value>) -> Option<bool> {
        self.steps += 1;
        if self.steps >= POLL {
            self.stopped = vm.charge_runtime_fuel(self.steps / 16).is_err();
            self.steps = 0;
            if self.stopped {
                return None;
            }
        }
        if !a.is_object() || !b.is_object() {
            return Some(same_value(vm, a, b));
        }
        if a == b {
            return Some(true);
        }
        let (pa, pb) = (a.as_ptr()?, b.as_ptr()?);
        let (ha, hb) = (header(vm, pa), header(vm, pb));
        if ha.kind() != hb.kind() || path.len() >= 2 * MAX_DEPTH {
            return None;
        }
        // Only the complete algorithm tracks cycles. A repeated value on one
        // side of the active path is enough to need it.
        if path.contains(&a) || path.contains(&b) {
            return None;
        }
        path.extend([a, b]);
        let result = match ha.kind()? {
            CellKind::Array => {
                if !is_dense(vm, pa) || !is_dense(vm, pb) {
                    return None;
                }
                let len = array_len(vm, pa);
                if len != array_len(vm, pb) {
                    return Some(false);
                }
                for i in 0..len {
                    let (x, y) = (array_get(vm, pa, i), array_get(vm, pb, i));
                    if !self.equal(vm, x, y, path)? {
                        return Some(false);
                    }
                }
                true
            }
            CellKind::Object => {
                let proto = object_proto(vm, pa);
                if let Some(time) = date(vm, a, ha.extra) {
                    let other = date(vm, b, hb.extra)?;
                    if proto != object_proto(vm, pb) || !self.ordinary_proto(vm, proto) {
                        return None;
                    }
                    path.truncate(path.len() - 2);
                    return Some(same_value(vm, Value::from_f64(time), Value::from_f64(other)));
                }
                if proto != object_proto(vm, pb) || !self.ordinary_proto(vm, proto) {
                    return None;
                }
                let left = self.keys(vm, ha.extra)?;
                let right = self.keys(vm, hb.extra)?;
                if left.len() != right.len() {
                    return Some(false);
                }
                for (i, &(atom, slot)) in left.iter().enumerate() {
                    let other = match right[i] {
                        (same, slot) if same == atom => slot,
                        _ => match right.iter().find(|key| key.0 == atom) {
                            Some(key) => key.1,
                            None => return Some(false),
                        },
                    };
                    let (x, y) = (read_own_slot(vm, pa, slot), read_own_slot(vm, pb, other));
                    if !self.equal(vm, x, y, path)? {
                        return Some(false);
                    }
                }
                true
            }
            kind @ (CellKind::Map | CellKind::Set) => {
                entries(vm, pa, kind)?;
                let (items, stride) = entries(vm, pb, kind)?;
                if collection_size(vm, pa) != collection_size(vm, pb) {
                    return Some(false);
                }
                for entry in items.chunks_exact(stride) {
                    // An object as a key can match any other. Only the
                    // complete algorithm searches for a pairing.
                    if entry[0].is_object() {
                        return None;
                    }
                    let same = if kind == CellKind::Set {
                        self.steps += 1;
                        set_has(vm, pa, entry[0])
                    } else {
                        match map_get(vm, pa, entry[0]) {
                            Some(value) => self.equal(vm, value, entry[1], path)?,
                            None => false,
                        }
                    };
                    if !same {
                        return Some(false);
                    }
                }
                true
            }
            CellKind::TypedArray => {
                // SAFETY: both headers have this kind.
                let cell = |ptr| unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
                let (x, y) = (cell(pa), cell(pb));
                if x.proto != y.proto || !x.props.is_null() || !y.props.is_null() {
                    return None;
                }
                let (x, y) = (super::bytes::bytes(vm, a)?, super::bytes::bytes(vm, b)?);
                self.steps += (x.len() / 16) as u64;
                x == y
            }
            _ => return None,
        };
        path.truncate(path.len() - 2);
        Some(result)
    }

    /// Whether `value` is a tree of plain data. A shared reference must stay
    /// shared in the copy, which needs the complete algorithm.
    fn is_tree(
        &mut self,
        vm: &Vm,
        value: Value,
        seen: &mut std::collections::HashSet<u32>,
        depth: usize,
    ) -> bool {
        self.steps += 1;
        if !value.is_object() {
            return !value.is_symbol();
        }
        let ptr = value.as_ptr().unwrap();
        if depth >= MAX_DEPTH || !seen.insert(ptr.raw()) {
            return false;
        }
        let h = header(vm, ptr);
        match h.kind() {
            Some(CellKind::Array) => {
                is_dense(vm, ptr)
                    && (0..array_len(vm, ptr))
                        .all(|i| self.is_tree(vm, array_get(vm, ptr, i), seen, depth + 1))
            }
            Some(kind @ (CellKind::Map | CellKind::Set)) => {
                entries(vm, ptr, kind).is_some_and(|(items, _)| {
                    items.iter().all(|&item| self.is_tree(vm, item, seen, depth + 1))
                })
            }
            Some(CellKind::Object) if date(vm, value, h.extra).is_some() => true,
            Some(CellKind::Object) => {
                let proto = object_proto(vm, ptr);
                (proto.is_null() || proto == vm.roots.intrinsics.object_proto)
                    && self.keys(vm, h.extra).is_some_and(|keys| {
                        keys.iter().all(|&(_, slot)| {
                            self.is_tree(vm, read_own_slot(vm, ptr, slot), seen, depth + 1)
                        })
                    })
            }
            _ => false,
        }
    }

    /// Copy a value accepted by [`Walk::is_tree`]. Every allocation may move both graphs.
    fn copy(&mut self, vm: &mut Vm, value: Value) -> Result<Value, ibex_heap::gc::OutOfMemory> {
        if !value.is_object() {
            return Ok(value);
        }
        let h = header(vm, value.as_ptr().unwrap());
        let source = vm.push_root(value);
        let live = |vm: &Vm, root| vm.root_at(root).as_ptr().unwrap();
        if h.kind() == Some(CellKind::Array) {
            let len = h.extra as usize;
            let out = alloc_array(vm, len, ElementsKind::PackedValues)?;
            let target = vm.push_root(Value::from_object(out));
            for i in 0..len {
                let item = array_get(vm, live(vm, source), i);
                let item = self.copy(vm, item)?;
                array_set(vm, live(vm, target), i, item)?;
            }
            array_set_length(vm, live(vm, target), len as u32)?;
            return Ok(vm.root_at(target));
        }
        if let Some(kind @ (CellKind::Map | CellKind::Set)) = h.kind() {
            let (items, stride) = entries(vm, live(vm, source), kind).unwrap_or_default();
            let first = vm.roots.handles.len();
            for &item in &items {
                vm.push_root(item);
            }
            let intrinsics = &vm.roots.intrinsics;
            let proto = if stride == 2 { intrinsics.map_proto } else { intrinsics.set_proto };
            let out = alloc_collection(vm, kind, proto)?;
            let target = vm.push_root(Value::from_object(out));
            for i in (first..first + items.len()).step_by(stride.max(1)) {
                let key = vm.root_at(i);
                let key = self.copy(vm, key)?;
                if stride == 1 {
                    set_add(vm, live(vm, target), key, false)?;
                    continue;
                }
                let key = vm.push_root(key);
                let item = vm.root_at(i + 1);
                let item = self.copy(vm, item)?;
                map_set(vm, live(vm, target), vm.root_at(key), item, false)?;
            }
            return Ok(vm.root_at(target));
        }
        if let Some(ms) = date(vm, value, h.extra) {
            let out = construct_date_obj(vm, &[Value::from_f64(ms)]);
            let out = out.map_err(|_| ibex_heap::gc::OutOfMemory)?;
            let proto = vm.root_at(self.date_proto).as_ptr();
            if let (Some(out), Some(proto)) = (out.as_ptr(), proto) {
                let _ = set_prototype_of(vm, out, proto);
            }
            return Ok(out);
        }
        let keys = self.keys(vm, h.extra).unwrap_or_default();
        let proto = vm.roots.intrinsics.object_proto;
        let out = alloc_object_with_proto(vm, proto, keys.len().clamp(4, 64) as u16)?;
        let target = vm.push_root(Value::from_object(out));
        for &(atom, slot) in keys.iter() {
            let item = read_own_slot(vm, live(vm, source), slot);
            let item = self.copy(vm, item)?;
            put_own_prop_unchecked(vm, live(vm, target), atom, item)?;
        }
        Ok(vm.root_at(target))
    }
}

pub(super) fn dispatch(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    let first = args.first().copied().unwrap_or(Value::UNDEFINED);
    let mut walk = Walk::default();
    let result = if op == EQUAL {
        let second = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let equal = walk.equal(vm, first, second, &mut Vec::new());
        if walk.stopped {
            return Err(Value::UNDEFINED);
        }
        equal.map_or(Value::UNDEFINED, Value::from_bool)
    } else if walk.is_tree(vm, first, &mut Default::default(), 0) {
        let roots = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
        walk.date_proto = roots;
        let copied = walk.copy(vm, first);
        let copied = copied.map_err(|_| vm.make_range_error("Out of memory"));
        vm.pop_roots(roots);
        copied?
    } else {
        Value::UNDEFINED
    };
    vm.charge_runtime_fuel(walk.steps / 16).map_err(|_| Value::UNDEFINED)?;
    Ok(result)
}
