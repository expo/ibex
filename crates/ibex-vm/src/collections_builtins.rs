//! ES2024 `Map`, `Set`, `WeakMap`, `WeakSet` constructors, methods, and iterable collection helpers.

use super::*;
use crate::vm::IterKind;

#[inline]
pub(crate) fn is_intrinsic_native(vm: &Vm, val: Value, expected: BuiltinId) -> bool {
    is_native_op(vm, val, expected, 0)
}

/// Whether `val` is the built-in function `expected`, made with operation code `op`.
#[inline]
pub(crate) fn is_native_op(vm: &Vm, val: Value, expected: BuiltinId, op: u32) -> bool {
    if let Some(p) = val.as_ptr()
        && val.is_object()
    {
        let nf = unsafe { &*(vm.heap.ptr_to_raw(p) as *const ibex_heap::NativeFnCell) };
        return nf.header.kind() == Some(CellKind::NativeFn)
            && nf.header.extra == expected as u32
            && nf.bound_cap == op;
    }
    false
}

/// Collect all values from any JS iterable after consulting `[Symbol.iterator]` (own or inherited),
/// only taking direct storage fast paths when the resolved iterator method is the unmodified intrinsic.
pub fn collect_iterable(vm: &mut Vm, iterable: Value) -> Result<Vec<Value>, Value> {
    if iterable.is_null() || iterable.is_undefined() {
        return Err(vm.make_type_error("Value is not iterable"));
    }
    let saved = vm.push_root(iterable);
    let a_iter = vm.roots.atoms.intern_symbol(SYM_ITERATOR);
    let iter_fn = match get_prop_result(vm, vm.root_at(saved), a_iter, None) {
        Ok(f) => f,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let res = collect_iterable_with_method(vm, vm.root_at(saved), iter_fn);
    vm.pop_roots(saved);
    res
}

/// Allocate a `Vec<Value>` with upfront `Heap::max_heap_bytes` (`T2`) cap & fallible
/// `try_reserve_exact` so sparse/huge JS iterables (`a.length = 0x7fffffff; new Set(a)`) fail
/// cleanly with `RangeError("Out of memory")` instead of host-aborting (`LLP 0028.002` §2.2).
///
/// @ref LLP 0028.002#22-fix-sparse-array-32-gib-dos--close-t2-unbudgeted-vecvalue-copies-rootrs-collections_builtinsrs-vm_execrs-fuelrs-slow_callsrs — T2-bounded iterable Vec allocation
fn try_alloc_iterable_vec<T>(vm: &mut Vm, len: usize) -> Result<Vec<T>, Value> {
    let bytes = len.checked_mul(core::mem::size_of::<T>()).ok_or_else(|| {
        vm.heap.latch_oom();
        vm.state.status = crate::abi::DISPATCH_OOM;
        vm.make_range_error("Out of memory")
    })?;
    if vm.heap.charged_bytes().saturating_add(bytes) > vm.heap.max_heap_bytes {
        vm.heap.latch_oom();
        vm.state.status = crate::abi::DISPATCH_OOM;
        return Err(vm.make_range_error("Out of memory"));
    }
    let mut v = Vec::new();
    if v.try_reserve_exact(len).is_err() {
        vm.heap.latch_oom();
        vm.state.status = crate::abi::DISPATCH_OOM;
        return Err(vm.make_range_error("Out of memory"));
    }
    Ok(v)
}

/// @ref LLP 0028.002#2.2 — the complete output is rooted. We can
/// reclaim dead cells before the bounded copy without advancing the
/// iterator again. Direct storage readers hold raw pointers and cannot.
fn finish_rooted_iterable(
    vm: &mut Vm,
    saved: usize,
    base: usize,
    count: usize,
) -> Result<Vec<Value>, Value> {
    let bytes = count.saturating_mul(core::mem::size_of::<Value>());
    if bytes <= vm.heap.max_heap_bytes
        && bytes > vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes())
        && vm.collect_for_aux().is_err()
    {
        vm.pop_roots(saved);
        return Err(Value::UNDEFINED);
    }
    let result = try_alloc_iterable_vec(vm, count).map(|mut values| {
        values.extend_from_slice(&vm.roots.handles[base..base + count]);
        values
    });
    vm.pop_roots(saved);
    result
}

/// Collect values given an already-resolved `[Symbol.iterator]` property `iter_fn`.
pub fn collect_iterable_with_method(
    vm: &mut Vm,
    iterable: Value,
    iter_fn: Value,
) -> Result<Vec<Value>, Value> {
    if !crate::proxy::is_callable(vm, iter_fn) {
        return Err(vm.make_type_error("Value is not iterable"));
    }
    let saved = vm.push_root(iterable);
    let fn_root = vm.push_root(iter_fn);
    let live = vm.root_at(saved);

    if live.is_string() && is_intrinsic_native(vm, iter_fn, BuiltinId::StringIterator) {
        // Walk code units: text would lose an unpaired surrogate.
        let units = unsafe { crate::string::heap_string_to_utf16_units(&vm.heap, live.as_ptr().unwrap()) };
        let out_base = vm.roots.handles.len();
        let mut count = 0usize;
        let mut rest = units.as_slice();
        while let Some(&unit) = rest.first() {
            let paired = matches!(rest, [0xD800..=0xDBFF, 0xDC00..=0xDFFF, ..]);
            let (point, tail) = rest.split_at(1 + usize::from(paired));
            rest = tail;
            let p = match u8::try_from(unit) {
                Ok(b) if b < 128 => vm.get_ascii_char_str(b),
                Ok(b) => vm.alloc_ascii_fast(&[b]),
                Err(_) => vm.alloc_utf16(point),
            }
            .map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("Out of memory")
            })?;
            vm.push_root(Value::from_string(p));
            count += 1;
        }
        return finish_rooted_iterable(vm, saved, out_base, count);
    }

    if live.is_object() {
        let ptr = live.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        match hdr.kind() {
            // @ref LLP 0019.003#35-large-argument-lists — reading an indexed
            // accessor can throw or change the length before the next step.
            Some(CellKind::Array)
                if hdr.meta & ibex_heap::FLAG_ARRAY_HAS_INDEX_PROPS == 0
                    && is_intrinsic_native(vm, iter_fn, BuiltinId::ArrayValues)
                    && crate::iter_ops::array_iter_next_is_default(vm) =>
            {
                let len = array_len(vm, ptr);
                let mut res = match try_alloc_iterable_vec::<Value>(vm, len) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                res.extend((0..len).map_while(|i| crate::array::array_get_dense(vm, ptr, i)));
                // A hole reads through the prototype chain.
                if res.len() == len {
                    vm.pop_roots(saved);
                    return Ok(res);
                }
            }
            Some(CellKind::TypedArray)
                if is_intrinsic_native(vm, iter_fn, BuiltinId::ArrayValues) =>
            {
                let len = unsafe {
                    (*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell))
                        .header
                        .extra as usize
                };
                let mut res = match try_alloc_iterable_vec::<Value>(vm, len) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                for i in 0..len {
                    res.push(typed_array_get(vm, ptr, i));
                }
                vm.pop_roots(saved);
                return Ok(res);
            }
            Some(CellKind::Set) if is_intrinsic_native(vm, iter_fn, BuiltinId::SetValues) => {
                let entries =
                    unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CollectionCell)).entries };
                let (len, ecap) = if !entries.is_null() {
                    let raw = vm.heap.ptr_to_raw(entries);
                    let sva = unsafe { &*(raw as *const SmallValueArrayCell) };
                    (sva.len as usize, sva.header.extra as usize)
                } else {
                    (0, 0)
                };
                let bounded_len = len.min(ecap);
                let mut res = match try_alloc_iterable_vec::<Value>(vm, bounded_len) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                if !entries.is_null() && bounded_len > 0 {
                    let raw = vm.heap.ptr_to_raw(entries);
                    let slots = unsafe {
                        core::slice::from_raw_parts(
                            raw.add(core::mem::size_of::<SmallValueArrayCell>())
                                as *const SmallValue,
                            bounded_len,
                        )
                    };
                    for &s in slots {
                        if s != SmallValue::EMPTY {
                            res.push(vm.unpack_small_value(s));
                        }
                    }
                }
                vm.pop_roots(saved);
                return Ok(res);
            }
            Some(CellKind::Map) if is_intrinsic_native(vm, iter_fn, BuiltinId::MapEntries) => {
                let entries =
                    unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CollectionCell)).entries };
                let (len, ecap) = if !entries.is_null() {
                    let raw = vm.heap.ptr_to_raw(entries);
                    let sva = unsafe { &*(raw as *const SmallValueArrayCell) };
                    (sva.len as usize, sva.header.extra as usize)
                } else {
                    (0, 0)
                };
                let bounded_len = len.min(ecap);
                let mut pairs = match try_alloc_iterable_vec::<(Value, Value)>(vm, bounded_len / 2) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                if !entries.is_null() && bounded_len >= 2 {
                    let raw = vm.heap.ptr_to_raw(entries);
                    let slots = unsafe {
                        core::slice::from_raw_parts(
                            raw.add(core::mem::size_of::<SmallValueArrayCell>())
                                as *const SmallValue,
                            bounded_len,
                        )
                    };
                    let mut i = 0;
                    while i + 2 <= bounded_len {
                        if slots[i] != SmallValue::EMPTY {
                            pairs.push((
                                vm.unpack_small_value(slots[i]),
                                vm.unpack_small_value(slots[i + 1]),
                            ));
                        }
                        i += 2;
                    }
                }
                let base_r = vm.roots.handles.len();
                for &(k, v) in &pairs {
                    vm.push_root(k);
                    vm.push_root(v);
                }
                let out_base = vm.roots.handles.len();
                for idx in 0..pairs.len() {
                    let pair = alloc_array(vm, 2, ElementsKind::PackedValues).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("Out of memory")
                    })?;
                    let pr = vm.push_root(Value::from_object(pair));
                    if array_push(
                        vm,
                        vm.root_at(pr).as_ptr().unwrap(),
                        vm.root_at(base_r + idx * 2),
                    )
                    .is_err()
                        || array_push(
                            vm,
                            vm.root_at(pr).as_ptr().unwrap(),
                            vm.root_at(base_r + idx * 2 + 1),
                        )
                        .is_err()
                    {
                        vm.pop_roots(saved);
                        return Err(vm.make_range_error("Out of memory"));
                    }
                }
                return finish_rooted_iterable(vm, saved, out_base, pairs.len());
            }
            _ => {}
        }
    }

    // Generic protocol: invoke `[Symbol.iterator]()` then `.next()` loop!
    let iter_obj = match vm.call_value(vm.root_at(fn_root), vm.root_at(saved), &[]) {
        Ok(o) => o,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !iter_obj.is_object() {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Iterator result is not an object"));
    }
    let iter_root = vm.push_root(iter_obj);
    let a_next = vm.roots.atoms.intern("next");
    let next_fn = match get_prop_result(vm, vm.root_at(iter_root), a_next, None) {
        Ok(f) => f,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let next_root = vm.push_root(next_fn);
    let out_base = vm.roots.handles.len();
    let mut count = 0usize;
    loop {
        // The roots live outside the heap. Once they alone exceed its limit the
        // copy cannot fit, so stop an unbounded iterator with an error.
        if count & 1023 == 1023 && count * core::mem::size_of::<Value>() > vm.heap.max_heap_bytes {
            vm.pop_roots(saved);
            return try_alloc_iterable_vec(vm, count);
        }
        let val = match iter_step_value(vm, vm.root_at(iter_root), vm.root_at(next_root)) {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(e) => {
                vm.pop_roots(saved);
                return Err(e);
            }
        };
        vm.push_root(val);
        count += 1;
    }
    finish_rooted_iterable(vm, saved, out_base, count)
}

/// `IteratorStepValue`. No script can see the result object of an original built-in `next`, so
/// those are stepped without one.
pub(crate) fn iter_step_value(vm: &mut Vm, iter: Value, next_fn: Value) -> Result<Option<Value>, Value> {
    let native = if is_intrinsic_native(vm, next_fn, BuiltinId::IteratorNext) {
        Some(crate::iter_ops::step_iterator_raw as fn(&mut Vm, Value) -> Result<Option<Value>, Value>)
    } else if is_intrinsic_native(vm, next_fn, BuiltinId::RegExpStringIterNext) {
        Some(crate::regexp_es2024::step_regexp_string_iter as _)
    } else {
        None
    };
    if let Some(step) = native {
        // @ref LLP 0031.017#execution-mode — as `call_value` does, finish a step the traversal cannot retry.
        return if vm.runtime_charge == crate::fuel::RuntimeCharge::Traversal {
            vm.continue_after_effects(|vm| step(vm, iter))
        } else {
            step(vm, iter)
        };
    }
    let step = vm.call_value(next_fn, iter, &[])?;
    if !step.is_object() {
        return Err(vm.make_type_error("Iterator result is not an object"));
    }
    let r_step = vm.push_root(step);
    let done = get_prop_result(vm, step, vm.wk.done, None).inspect_err(|_| vm.pop_roots(r_step))?;
    let step = vm.root_at(r_step);
    vm.pop_roots(r_step);
    if unsafe { value_to_bool(vm.heap.cage_base(), done) } {
        return Ok(None);
    }
    get_prop_result(vm, step, vm.wk.value, None).map(Some)
}

/// `IteratorClose(iter, throw err)`: call `return` if there is one, ignore how it ends, keep `err`.
pub(crate) fn iter_close_abrupt(vm: &mut Vm, iter: Value, err: Value) -> Value {
    if vm.state.status != crate::abi::DISPATCH_THROW && vm.state.status != crate::abi::DISPATCH_OK {
        return err;
    }
    vm.state.status = crate::abi::DISPATCH_OK;
    vm.state.exception = Value::UNDEFINED;
    vm.roots.pending_exception = Value::UNDEFINED;
    let r_err = vm.push_root(err);
    let r_it = vm.push_root(iter);
    if let Ok(ret_fn) = get_prop_result(vm, vm.root_at(r_it), vm.wk.return_, None)
        && !ret_fn.is_undefined()
        && !ret_fn.is_null()
        && crate::proxy::is_callable(vm, ret_fn)
    {
        let _ = vm.call_value(ret_fn, vm.root_at(r_it), &[]);
    }
    let orig = vm.root_at(r_err);
    vm.pop_roots(r_err);
    orig
}

/// Hand each value of `iterable` to `f` with its index, closing the iterator when `f` fails
/// (`IfAbruptCloseIterator`). Built-in strings, arrays, typed arrays, Maps and Sets are
/// snapshotted by [`collect_iterable`]; any other iterable is stepped lazily, so `f` runs
/// between `next()` calls and an unbounded iterator can be stopped by `f`.
pub(crate) fn for_each_iterated(
    vm: &mut Vm,
    iterable: Value,
    f: &mut dyn FnMut(&mut Vm, Value, usize) -> Result<(), Value>,
) -> Result<(), Value> {
    let builtin = iterable.is_string()
        || iterable.as_ptr().filter(|_| iterable.is_object()).is_some_and(|p| {
            let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
            matches!(
                hdr.kind(),
                Some(CellKind::Array | CellKind::TypedArray | CellKind::Set | CellKind::Map)
            )
        });
    if builtin {
        let items = collect_iterable(vm, iterable)?;
        let base = vm.roots.handles.len();
        for &v in &items {
            vm.push_root(v);
        }
        let mut res = Ok(());
        for i in 0..items.len() {
            let item = vm.root_at(base + i);
            res = f(vm, item, i);
            if res.is_err() {
                break;
            }
        }
        vm.pop_roots(base);
        return res;
    }
    if iterable.is_null() || iterable.is_undefined() {
        return Err(vm.make_type_error("Value is not iterable"));
    }
    let saved = vm.push_root(iterable);
    let a_iter = vm.roots.atoms.intern_symbol(SYM_ITERATOR);
    let iter_fn = get_prop_result(vm, vm.root_at(saved), a_iter, None)
        .inspect_err(|_| vm.pop_roots(saved))?;
    if !crate::proxy::is_callable(vm, iter_fn) {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Value is not iterable"));
    }
    let iter = vm
        .call_value(iter_fn, vm.root_at(saved), &[])
        .inspect_err(|_| vm.pop_roots(saved))?;
    if !iter.is_object() {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Iterator result is not an object"));
    }
    let r_it = vm.push_root(iter);
    let next_fn = get_prop_result(vm, vm.root_at(r_it), vm.wk.next, None)
        .inspect_err(|_| vm.pop_roots(saved))?;
    let r_next = vm.push_root(next_fn);
    let mut i = 0usize;
    let res = loop {
        let val = match iter_step_value(vm, vm.root_at(r_it), vm.root_at(r_next)) {
            Ok(Some(v)) => v,
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        };
        if let Err(e) = f(vm, val, i) {
            let it = vm.root_at(r_it);
            break Err(iter_close_abrupt(vm, it, e));
        }
        i += 1;
    };
    vm.pop_roots(saved);
    res
}

// =============================================================================
// Map / Set / WeakMap / WeakSet / Symbol Builtins
// =============================================================================

/// ES2024 §24.1.1.2 `AddEntriesFromIterable` / Set/WeakSet iterable population with `IteratorClose`.
fn populate_collection_es2024(
    vm: &mut Vm,
    coll: Value,
    init: Value,
    is_map: bool,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_coll = scope.root(coll);
    let h_init = scope.root(init);
    let a_adder = scope
        .vm()
        .roots
        .atoms
        .intern(if is_map { "set" } else { "add" });
    let adder = get_prop_result(scope.vm(), coll, a_adder, None)?;
    if !crate::proxy::is_callable(scope.vm_ref(), adder) {
        return Err(scope.vm().make_type_error(if is_map {
            "Map.prototype.set is not callable"
        } else {
            "Set.prototype.add is not callable"
        }));
    }
    let h_adder = scope.root(adder);
    if is_map {
        crate::fast_paths_w18::warm_map_set_slot(scope.vm(), a_adder);
    } else {
        crate::fast_paths_w18::warm_set_add_slot(scope.vm(), a_adder);
    }

    let original = if is_map { BuiltinId::MapSet } else { BuiltinId::SetAdd };
    if is_intrinsic_native(scope.vm_ref(), adder, original) {
        let (coll, init) = (scope.get(h_coll), scope.get(h_init));
        let vm = scope.vm();
        let target = vm.push_root(coll);
        let src = vm.push_root(init);
        let done = crate::direct_iter::fill(vm, target, src, is_map);
        vm.pop_roots(target);
        if let Some(done) = done {
            return done;
        }
    }

    let a_sym_iter = scope.vm().roots.atoms.intern_symbol(SYM_ITERATOR);
    let iv = scope.get(h_init);
    let iter_method = get_prop_result(scope.vm(), iv, a_sym_iter, None)?;
    if !crate::proxy::is_callable(scope.vm_ref(), iter_method) {
        return Err(scope.vm().make_type_error("Object is not iterable"));
    }
    let iv = scope.get(h_init);
    let iter_obj = scope.vm().call_value(iter_method, iv, &[])?;
    if !iter_obj.is_object() {
        return Err(scope
            .vm()
            .make_type_error("Iterator result is not an object"));
    }
    let h_iter = scope.root(iter_obj);
    let a_next = scope.vm().roots.atoms.intern("next");
    let next_fn = get_prop_result(scope.vm(), iter_obj, a_next, None)?;
    let h_next = scope.root(next_fn);
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");
    let a0 = scope.vm().roots.atoms.intern("0");
    let a1 = scope.vm().roots.atoms.intern("1");
    let a_ret = scope.vm().roots.atoms.intern("return");

    let mut steps = 0usize;
    loop {
        if (steps & 1023) == 1023 {
            scope
                .vm()
                .charge_runtime_fuel(1024)
                .map_err(|_| Value::UNDEFINED)?;
        }
        steps += 1;
        // @ref LLP 0031.017#execution-mode — keep the iterator and adder
        // across steps, but drop this step's roots after insertion or close.
        let mut scope = scope.sub_scope();
        let nf = scope.get(h_next);
        let it = scope.get(h_iter);
        let step = scope.vm().call_value(nf, it, &[])?;
        if !step.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_step = scope.root(step);
        let done_v = get_prop_result(scope.vm(), step, a_done, None)?;
        if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), done_v) } {
            break;
        }
        let sv = scope.get(h_step);
        let item = get_prop_result(scope.vm(), sv, a_val, None)?;
        let h_item = scope.root(item);

        let body_res: Result<(), Value> = if is_map {
            (|| {
                let entry = scope.get(h_item);
                if !entry.is_object() {
                    return Err(scope
                        .vm()
                        .make_type_error("Iterator value is not an entry object"));
                }
                let k = get_prop_result(scope.vm(), entry, a0, None)?;
                let h_k = scope.root(k);
                let entry = scope.get(h_item);
                let v = get_prop_result(scope.vm(), entry, a1, None)?;
                let h_v = scope.root(v);
                let af = scope.get(h_adder);
                let cv = scope.get(h_coll);
                let kv = scope.get(h_k);
                let vv = scope.get(h_v);
                let _ = scope.vm().call_value(af, cv, &[kv, vv])?;
                Ok(())
            })()
        } else {
            let af = scope.get(h_adder);
            let cv = scope.get(h_coll);
            let iv2 = scope.get(h_item);
            scope.vm().call_value(af, cv, &[iv2]).map(|_| ())
        };

        if let Err(err) = body_res {
            let h_err = scope.root(err);
            let it = scope.get(h_iter);
            scope.vm().state.exception = Value::UNDEFINED;
            scope.vm().roots.pending_exception = Value::UNDEFINED;
            if let Ok(ret_fn) = get_prop_result(scope.vm(), it, a_ret, None)
                && !ret_fn.is_undefined()
                && !ret_fn.is_null()
            {
                let it2 = scope.get(h_iter);
                let _ = scope.vm().call_value(ret_fn, it2, &[]);
                scope.vm().state.exception = Value::UNDEFINED;
                scope.vm().roots.pending_exception = Value::UNDEFINED;
            }
            return Err(scope.get(h_err));
        }
    }
    Ok(())
}

/// `Some(is_map)` when the constructor fills itself from an iterable.
pub(crate) fn entries_kind(id: BuiltinId) -> Option<bool> {
    match id {
        BuiltinId::MapCtor | BuiltinId::WeakMapCtor => Some(true),
        BuiltinId::SetCtor | BuiltinId::WeakSetCtor => Some(false),
        _ => None,
    }
}

/// A subclass may override `set` or `add`, so its constructor builds an empty
/// collection, applies `newTarget.prototype` and only then adds the entries.
pub(crate) fn add_entries(vm: &mut Vm, coll: Value, init: Value, is_map: bool) -> Result<(), Value> {
    if init.is_undefined() || init.is_null() {
        return Ok(());
    }
    vm.in_traversal(|vm| populate_collection_es2024(vm, coll, init, is_map))
}

pub fn builtin_map_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let mp = vm.roots.intrinsics.map_proto;
    let m = alloc_collection(vm, CellKind::Map, mp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let m_root = vm.push_root(Value::from_object(m));
    let init = vm.root_at(saved);
    if !init.is_undefined() && !init.is_null() {
        let mv = vm.root_at(m_root);
        populate_collection_es2024(vm, mv, init, true).inspect_err(|_| vm.pop_roots(saved))?;
    }
    let out = vm.root_at(m_root);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_set_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let sp = vm.roots.intrinsics.set_proto;
    let s = alloc_collection(vm, CellKind::Set, sp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let s_root = vm.push_root(Value::from_object(s));
    let init = vm.root_at(saved);
    if !init.is_undefined() && !init.is_null() {
        let sv = vm.root_at(s_root);
        populate_collection_es2024(vm, sv, init, false).inspect_err(|_| vm.pop_roots(saved))?;
    }
    let out = vm.root_at(s_root);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_weakmap_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let wp = vm.roots.intrinsics.weakmap_proto;
    let wm = alloc_collection(vm, CellKind::WeakMap, wp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let wm_root = vm.push_root(Value::from_object(wm));
    let init = vm.root_at(saved);
    if !init.is_undefined() && !init.is_null() {
        let wmv = vm.root_at(wm_root);
        populate_collection_es2024(vm, wmv, init, true).inspect_err(|_| vm.pop_roots(saved))?;
    }
    let out = vm.root_at(wm_root);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_weakset_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let wp = vm.roots.intrinsics.weakset_proto;
    let ws = alloc_collection(vm, CellKind::WeakSet, wp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let ws_root = vm.push_root(Value::from_object(ws));
    let init = vm.root_at(saved);
    if !init.is_undefined() && !init.is_null() {
        let wsv = vm.root_at(ws_root);
        populate_collection_es2024(vm, wsv, init, false).inspect_err(|_| vm.pop_roots(saved))?;
    }
    let out = vm.root_at(ws_root);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_map_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::Map) else {
        return Err(vm.make_type_error("Map method called on non-Map"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => Ok(crate::collection_hash::map_get_refresh(vm, ptr, k).unwrap_or(Value::UNDEFINED)),
        1 => {
            let saved = vm.push_root(this);
            map_set(vm, ptr, k, v, false).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        2 => Ok(Value::from_bool(crate::collection_hash::map_get_refresh(vm, ptr, k).is_some())),
        3 => Ok(Value::from_bool(map_delete(vm, ptr, k))),
        4 => {
            collection_clear(vm, ptr).map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::UNDEFINED)
        }
        5 => {
            // forEach(cb, thisArg) — GC-visible native cursor with tombstone-chain resolution
            // @ref LLP 0036#22-native-cursors — Map.prototype.forEach cursor
            crate::iter_ops::ensure_iter_obj_shape(vm);
            let cb = k;
            if !crate::proxy::is_callable(vm, cb) {
                return Err(vm.make_type_error("Map.prototype.forEach callback is not a function"));
            }
            let this_arg = v;
            let saved = vm.push_root(this);
            vm.push_root(cb);
            vm.push_root(this_arg);
            let cursor = super::ActiveCollCursor::push(vm, ptr);
            let res: Result<Value, Value> = loop {
                let (entries, entry_idx) = cursor.resolve(vm);
                if entries.is_null() {
                    break Ok(Value::UNDEFINED);
                }
                let raw = vm.heap.ptr_to_raw(entries);
                let len = unsafe { (*(raw as *const SmallValueArrayCell)).len as usize };
                let slot_i = (entry_idx as usize).saturating_mul(2);
                if slot_i + 2 > len {
                    break Ok(Value::UNDEFINED);
                }
                let (sk, sv) = unsafe {
                    let s =
                        raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue;
                    (*s.add(slot_i), *s.add(slot_i + 1))
                };
                cursor.set_idx(vm, entry_idx + 1);
                if sk != SmallValue::EMPTY {
                    let kv = vm.unpack_small_value(sk);
                    let vv = vm.unpack_small_value(sv);
                    if let Err(e) = vm.call_value(
                        vm.root_at(saved + 1),
                        vm.root_at(saved + 2),
                        &[vv, kv, vm.root_at(saved)],
                    ) {
                        break Err(e);
                    }
                }
            };
            cursor.pop(vm);
            vm.pop_roots(saved);
            res
        }
        6 => make_iterator_obj(vm, IterKind::MapKeys, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        7 => make_iterator_obj(vm, IterKind::MapValues, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        8 => make_iterator_obj(vm, IterKind::MapEntries, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_set_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::Set) else {
        return Err(vm.make_type_error("Set method called on non-Set"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => {
            let saved = vm.push_root(this);
            set_add(vm, ptr, k, false).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        1 => Ok(Value::from_bool(crate::collection_hash::set_has_refresh(vm, ptr, k))),
        2 => Ok(Value::from_bool(set_delete(vm, ptr, k))),
        3 => {
            collection_clear(vm, ptr).map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::UNDEFINED)
        }
        4 => {
            // forEach(cb, thisArg) — GC-visible native cursor with tombstone-chain resolution
            // @ref LLP 0036#22-native-cursors — Set.prototype.forEach cursor
            crate::iter_ops::ensure_iter_obj_shape(vm);
            if !crate::proxy::is_callable(vm, k) {
                return Err(vm.make_type_error("Set.prototype.forEach callback is not a function"));
            }
            let saved = vm.push_root(this);
            vm.push_root(k);
            vm.push_root(this_arg);
            let cursor = super::ActiveCollCursor::push(vm, ptr);
            let res: Result<Value, Value> = loop {
                let (entries, entry_idx) = cursor.resolve(vm);
                if entries.is_null() {
                    break Ok(Value::UNDEFINED);
                }
                let raw = vm.heap.ptr_to_raw(entries);
                let len = unsafe { (*(raw as *const SmallValueArrayCell)).len as usize };
                let slot_i = entry_idx as usize;
                if slot_i >= len {
                    break Ok(Value::UNDEFINED);
                }
                let sv = unsafe {
                    *(raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue)
                        .add(slot_i)
                };
                cursor.set_idx(vm, entry_idx + 1);
                if sv != SmallValue::EMPTY {
                    let vv = vm.unpack_small_value(sv);
                    if let Err(e) = vm.call_value(
                        vm.root_at(saved + 1),
                        vm.root_at(saved + 2),
                        &[vv, vv, vm.root_at(saved)],
                    ) {
                        break Err(e);
                    }
                }
            };
            cursor.pop(vm);
            vm.pop_roots(saved);
            res
        }
        5 => make_iterator_obj(vm, IterKind::SetValues, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        6 => make_iterator_obj(vm, IterKind::SetEntries, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_weakmap_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::WeakMap) else {
        return Err(vm.make_type_error("WeakMap method called on non-WeakMap"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => Ok(if can_be_held_weakly(vm, k) {
            crate::collection_hash::map_get_refresh(vm, ptr, k).unwrap_or(Value::UNDEFINED)
        } else {
            Value::UNDEFINED
        }),
        1 => {
            if !can_be_held_weakly(vm, k) {
                return Err(vm.make_type_error("Invalid value used as weak map key"));
            }
            let saved = vm.push_root(this);
            map_set(vm, ptr, k, v, true).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        2 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && crate::collection_hash::map_get_refresh(vm, ptr, k).is_some(),
        )),
        3 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && map_delete(vm, ptr, k),
        )),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_weakset_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::WeakSet) else {
        return Err(vm.make_type_error("WeakSet method called on non-WeakSet"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => {
            if !can_be_held_weakly(vm, k) {
                return Err(vm.make_type_error("Invalid value used in weak set"));
            }
            let saved = vm.push_root(this);
            set_add(vm, ptr, k, true).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        1 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && crate::collection_hash::set_has_refresh(vm, ptr, k),
        )),
        2 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && set_delete(vm, ptr, k),
        )),
        _ => Ok(Value::UNDEFINED),
    }
}

#[test]
fn rooted_iterator_output_reclaims_space_but_respects_the_cap() {
    for keep_live in [false, true] {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let p = vm.alloc_str("yielded").unwrap();
        let live = vm.push_root(Value::from_string(p));
        let pad = vm.alloc_str(&"x".repeat(8192)).unwrap();
        let garbage = vm.push_root(Value::from_string(pad));
        vm.collect_major().unwrap();
        if !keep_live {
            vm.pop_roots(garbage);
        }
        let before = vm.heap.major_gcs;
        let value = vm.root_at(live);
        let saved = vm.push_root(Value::UNDEFINED);
        let base = vm.roots.handles.len();
        for _ in 0..9 {
            vm.push_root(value);
        }
        vm.heap.charge_aux(vm.heap.max_heap_bytes - vm.heap.charged_bytes() - 32).unwrap();
        vm.sync_state_from_heap();
        let result = finish_rooted_iterable(&mut vm, saved, base, 9);
        assert_eq!(vm.roots.handles.len(), saved);
        assert_eq!(vm.heap.major_gcs, before + 1);
        if keep_live {
            assert!(result.is_err() && vm.memory_exhausted());
        } else {
            assert_ne!(vm.root_at(live), value);
            assert_eq!(result.unwrap(), [vm.root_at(live); 9]);
        }
    }
}
