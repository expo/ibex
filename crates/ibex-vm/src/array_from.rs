//! `Array.from`.
use crate::array::{alloc_array, alloc_array_filled_undefined, array_push, call_iter_cb, resolve_fast_closure};
use crate::collections::collections_builtins::{iter_close_abrupt, iter_step_value};
use crate::es2024_ops::{boxed_string_indices, is_constructor, to_object};
use crate::es2024_wave2::{construct_value, create_data_property_idx};
use crate::object::get_prop_result;
use crate::vm::Vm;
use ibex_heap::{CellKind, ElementsKind, ObjectCell};
use ibex_value::Value;

/// The state of an array-like that had no index properties, own or inherited.
#[derive(Clone, Copy, PartialEq)]
struct NoIndices {
    shape: u32,
    proto_epoch: u32,
}

impl NoIndices {
    /// The state of `obj`, if it is an ordinary object that inherits straight from `Object.prototype`.
    fn state(vm: &Vm, obj: Value) -> Option<Self> {
        let ptr = obj.as_ptr().filter(|_| obj.is_object())?;
        // SAFETY: a live cell, read as an object only once its kind says so.
        let cell = unsafe { &*vm.heap.ptr_to_raw(ptr).cast::<ObjectCell>() };
        let proto_epoch = vm.shapes.proto_epoch;
        let plain = cell.header.kind() == Some(CellKind::Object)
            && cell.proto == vm.roots.intrinsics.object_proto
            && proto_epoch != 0;
        plain.then_some(Self { shape: cell.header.extra, proto_epoch })
    }

    /// Check every key. A dictionary can gain one without changing its shape, so it never passes.
    fn find(vm: &Vm, obj: Value) -> Option<Self> {
        let state = Self::state(vm, obj)?;
        let proto = vm.roots.intrinsics.object_proto;
        let clean = !vm.shapes.is_dict(state.shape)
            && !vm.shapes.is_iterator(state.shape)
            && obj != Value::from_object(vm.roots.intrinsics.global_obj)
            && boxed_string_indices(vm, obj).is_none()
            && crate::iter_ops::is_tracked_root_proto(vm, proto)
            && !has_index_key(vm, state.shape)
            // SAFETY: the check above found an ordinary object.
            && !has_index_key(vm, unsafe { (*vm.heap.ptr_to_raw(proto).cast::<ObjectCell>()).header.extra });
        clean.then_some(state)
    }
}

fn has_index_key(vm: &Vm, shape: u32) -> bool {
    let index = |atom: u32| {
        vm.roots.atoms.try_get_str(atom).and_then(crate::descriptor::parse_array_index_str).is_some()
    };
    if vm.shapes.is_dict(shape) {
        return vm.shapes.get(shape).prop_map.as_ref().is_some_and(|map| map.keys().any(|&key| index(key)));
    }
    let mut at = shape;
    while at > 1 {
        let shape = vm.shapes.get(at);
        if shape.key != u32::MAX && index(shape.key) {
            return true;
        }
        at = shape.parent;
    }
    false
}

/// ES2024 §23.1.2.1 `Array.from(items [, mapfn [, thisArg]])` honoring `this` constructor.
///
/// @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch — read what no script can observe directly
pub(crate) fn builtin_array_from(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let items = args.first().copied().unwrap_or(Value::UNDEFINED);
    let map_fn = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let has_map = !map_fn.is_undefined();
    if has_map && !crate::proxy::is_callable(vm, map_fn) {
        return Err(vm.make_type_error("Array.from mapFn is not a function"));
    }
    let custom = this_val != Value::from_object(vm.roots.intrinsics.array_ctor) && is_constructor(vm, this_val);
    if !has_map
        && !custom
        && let Some(out) = crate::direct_iter::to_array(vm, items)
    {
        return out;
    }
    if items.is_null() || items.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let mut scope = vm.root_scope();
    let h_ctor = scope.root(this_val);
    let h_items = scope.root(items);
    let h_map = scope.root(map_fn);
    let h_ta = scope.root(this_arg);
    let fast = if has_map { resolve_fast_closure(scope.vm(), map_fn) } else { None };

    let a_iter = scope.vm().roots.atoms.intern_symbol(crate::collections::SYM_ITERATOR);
    let items = scope.get(h_items);
    let iter_fn = get_prop_result(scope.vm(), items, a_iter, None)?;
    if !iter_fn.is_undefined() && !iter_fn.is_null() {
        let h_iter_fn = scope.root(iter_fn);
        let out = if custom {
            let c = scope.get(h_ctor);
            construct_value(scope.vm(), c, &[])?
        } else {
            new_array(scope.vm(), 4)?
        };
        let h_out = scope.root(out);
        let items = scope.get(h_items);
        let iter_fn = scope.get(h_iter_fn);
        let iter = scope.vm().call_value(iter_fn, items, &[])?;
        if !iter.is_object() {
            return Err(scope.vm().make_type_error("Iterator result is not an object"));
        }
        let h_iter = scope.root(iter);
        let a_next = scope.vm_ref().wk.next;
        let next_fn = get_prop_result(scope.vm(), iter, a_next, None)?;
        let h_next = scope.root(next_fn);
        let mut count: u64 = 0;
        loop {
            if (count & 1023) == 1023 {
                scope.vm().charge_runtime_fuel(1024).map_err(|_| Value::UNDEFINED)?;
            }
            let (iter, next_fn) = (scope.get(h_iter), scope.get(h_next));
            let Some(mut v) = iter_step_value(scope.vm(), iter, next_fn)? else {
                break;
            };
            let (map, this, k) = (scope.get(h_map), scope.get(h_ta), Value::from_f64(count as f64));
            let mut stored = Ok(());
            if has_map {
                match call_iter_cb(scope.vm(), fast, map, this, &[v, k]) {
                    Ok(mapped) => v = mapped,
                    Err(e) => stored = Err(e),
                }
            }
            let out = scope.get(h_out);
            if let Err(e) = stored.and_then(|()| store(scope.vm(), out, count, v, custom)) {
                let iter = scope.get(h_iter);
                return Err(iter_close_abrupt(scope.vm(), iter, e));
            }
            count += 1;
        }
        let out = scope.get(h_out);
        crate::array_generic::set_length_prop(scope.vm(), out, count)?;
        return Ok(scope.get(h_out));
    }

    let items = scope.get(h_items);
    let array_like = to_object(scope.vm(), items)?;
    let h_al = scope.root(array_like);
    let len = crate::array_generic::to_length(scope.vm(), array_like)?;
    let array_like = scope.get(h_al);
    let mut absent = NoIndices::find(scope.vm_ref(), array_like);
    if absent.is_some() && !has_map && !custom && len <= 1 << 20 {
        for _ in 0..len / 1024 {
            scope.vm().charge_runtime_fuel(1024).map_err(|_| Value::UNDEFINED)?;
        }
        return alloc_array_filled_undefined(scope.vm(), len as usize)
            .map(Value::from_object)
            .map_err(|_| scope.vm().make_range_error("Out of memory"));
    }
    let out = if custom {
        let c = scope.get(h_ctor);
        construct_value(scope.vm(), c, &[Value::from_f64(len as f64)])?
    } else if len > u32::MAX as u64 {
        return Err(scope.vm().make_range_error("Invalid array length"));
    } else {
        new_array(scope.vm(), (len as usize).clamp(4, 1024))?
    };
    let h_out = scope.root(out);
    for k in 0..len {
        if (k & 1023) == 1023 {
            scope.vm().charge_runtime_fuel(1024).map_err(|_| Value::UNDEFINED)?;
        }
        let array_like = scope.get(h_al);
        // Any of the calls below can add an index.
        if absent.is_some() && absent != NoIndices::state(scope.vm_ref(), array_like) {
            absent = NoIndices::find(scope.vm_ref(), array_like);
        }
        let mut v = match absent {
            Some(_) => Value::UNDEFINED,
            None => crate::array_generic::elem_get(scope.vm(), array_like, k)?,
        };
        if has_map {
            let (map, this) = (scope.get(h_map), scope.get(h_ta));
            v = call_iter_cb(scope.vm(), fast, map, this, &[v, Value::from_f64(k as f64)])?;
        }
        let out = scope.get(h_out);
        store(scope.vm(), out, k, v, custom)?;
    }
    let out = scope.get(h_out);
    crate::array_generic::set_length_prop(scope.vm(), out, len)?;
    Ok(scope.get(h_out))
}

fn new_array(vm: &mut Vm, cap: usize) -> Result<Value, Value> {
    alloc_array(vm, cap, ElementsKind::PackedValues)
        .map(Value::from_object)
        .map_err(|_| vm.make_range_error("Out of memory"))
}

/// No script has seen the array this made for the default constructor, so its values only append.
fn store(vm: &mut Vm, out: Value, k: u64, v: Value, custom: bool) -> Result<(), Value> {
    if custom {
        return create_data_property_idx(vm, out, k, v);
    }
    array_push(vm, out.as_ptr().unwrap(), v).map(drop).map_err(|_| vm.make_range_error("Out of memory"))
}
