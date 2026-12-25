//! The async context of promise jobs.
//!
//! @ref LLP 0019.003#43-async-context — a dispatcher runs a callback in its context

use crate::builtins::BuiltinId;
use crate::object::alloc_native_fn;
use crate::promise::{PROMISE_CAPABILITY, PROMISE_PENDING};
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, OutOfMemory, PromiseCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

// @ref LLP 0019.003#43-async-context — a host can opt into registration-time
// binding. The atom is an index, never a heap pointer. The realm owns the
// current dispatcher and ordinary BoundFn callbacks keep older ones alive.
#[cfg(feature = "host-async-context")]
pub fn set_async_context(vm: &mut Vm, dispatch: Value) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern_internal("\0@asyncContext");
    let global = vm.roots.intrinsics.global_obj;
    crate::object::put_own_prop_with_attrs(vm, global, atom, dispatch, crate::shape::PROP_WRITABLE)?;
    vm.state.async_context_atom = if dispatch.is_undefined() { 0 } else { atom };
    Ok(())
}

/// Replace a dispatcher already in place, without allocating. False leaves
/// everything to [`set_async_context`].
#[cfg(feature = "host-async-context")]
pub fn replace_async_context(vm: &mut Vm, dispatch: Value) -> bool {
    let (atom, global) = (vm.state.async_context_atom, vm.roots.intrinsics.global_obj);
    if atom == 0 || !dispatch.is_object() {
        return false;
    }
    // SAFETY: the realm's global is always a live object cell.
    let shape = unsafe { (*(vm.heap.ptr_to_raw(global) as *const CellHeader)).extra };
    let Some(slot) = vm.shapes.lookup(shape, atom) else { return false };
    slot.attrs == crate::shape::PROP_WRITABLE
        && crate::object::write_own_slot(vm, global, slot.slot, dispatch).is_ok()
}

/// A dispatcher calls this before it restores the previous context, if its callback replaced
/// the context. The promise that the job settles then keeps `dispatch`, the replacement.
/// Dispatchers also run callbacks that are not jobs, so a job first drops what those left.
#[cfg(feature = "host-async-context")]
pub fn leave_async_context(vm: &mut Vm, dispatch: Value) {
    vm.roots.left_context = dispatch;
}

/// Give the context from [`leave_async_context`] to `promise`, which the callback settles.
pub(super) fn take_left_context(vm: &mut Vm, promise: Option<HeapPtr32>) {
    #[cfg(feature = "host-async-context")]
    {
        let left = core::mem::replace(&mut vm.roots.left_context, Value::UNDEFINED);
        if let (Some(context), Some(promise)) = (left.as_ptr(), promise) {
            store_context(vm, promise, SmallValue::from_object(context));
        }
    }
    let _ = (vm, promise);
}

/// The dispatcher of the current async context, or `undefined` without one.
pub(super) fn async_context(vm: &mut Vm) -> Value {
    #[cfg(feature = "host-async-context")]
    if vm.state.async_context_atom != 0 {
        let global = Value::from_object(vm.roots.intrinsics.global_obj);
        return crate::object::get_prop_by_atom(vm, global, vm.state.async_context_atom);
    }
    let _ = vm;
    Value::UNDEFINED
}

#[cfg(feature = "host-async-context")]
pub(super) fn bind_context(vm: &mut Vm, callback: Value) -> Result<Value, OutOfMemory> {
    if callback.is_undefined() {
        return Ok(callback);
    }
    let context = async_context(vm);
    bind_to(vm, context, callback)
}

pub(super) fn bind_to(vm: &mut Vm, context: Value, callback: Value) -> Result<Value, OutOfMemory> {
    let mut scope = vm.root_scope();
    let (context, callback) = (scope.root(context), scope.root(callback));
    let bound = alloc_native_fn(scope.vm(), BuiltinId::BoundCallback as u32, "", u32::MAX)?;
    let callback = BoundCallback::BoundFn {
        target: scope.get(context),
        this_arg: Value::UNDEFINED,
        preset_args: vec![scope.get(callback)],
    };
    scope.vm().attach_bound_callback(bound, callback);
    Ok(Value::from_object(bound))
}

/// Whether the result slot of `cell` is free for a context.
fn is_unsettled(cell: &PromiseCell) -> bool {
    matches!(cell.header.aux(), PROMISE_PENDING | PROMISE_CAPABILITY)
}

/// The async context that [`store_context`] put in a pending `promise`.
pub(super) fn kept_context(vm: &Vm, promise: HeapPtr32) -> Option<Value> {
    // SAFETY: the callers hold a live promise.
    let cell = unsafe { &*(vm.heap.ptr_to_raw(promise) as *const PromiseCell) };
    (is_unsettled(cell) && cell.result != SmallValue::UNDEFINED)
        .then(|| vm.unpack_small_value(cell.result))
}

/// A job settles `promise` later, so keep the async context in the result slot that is still free.
pub(super) fn keep_context(vm: &mut Vm, promise: HeapPtr32) {
    if kept_context(vm, promise).is_none()
        && let Some(context) = async_context(vm).as_ptr()
    {
        store_context(vm, promise, SmallValue::from_object(context));
    }
}

/// Remove the kept context of `promise`. Resolver functions settle it from now on, and they
/// run in a context of their own.
pub(super) fn release_context(vm: &mut Vm, promise: HeapPtr32) -> Option<Value> {
    let context = kept_context(vm, promise)?;
    store_context(vm, promise, SmallValue::UNDEFINED);
    Some(context)
}

fn store_context(vm: &mut Vm, promise: HeapPtr32, context: SmallValue) {
    // SAFETY: the callers hold a live promise, and nothing here allocates.
    let cell = unsafe { &mut *(vm.heap.ptr_to_raw(promise) as *mut PromiseCell) };
    if is_unsettled(cell) {
        cell.result = context;
        vm.heap.write_barrier_sv(promise, context);
    }
}

/// Whether a read of `then` on `val` can run user code: a getter or a proxy trap.
fn then_runs_code(vm: &Vm, val: Value) -> bool {
    let mut cur = val;
    for _ in 0..64 {
        let Some(ptr) = cur.as_ptr().filter(|p| !p.is_null()) else { return false };
        if crate::proxy::is_proxy(vm, cur) {
            return true;
        }
        let props = crate::object_es2024::aux_props_of(vm, ptr);
        if !props.is_null() {
            // SAFETY: a live object keeps its property cell alive.
            let shape = unsafe { (*(vm.heap.ptr_to_raw(props) as *const CellHeader)).extra };
            if let Some(slot) = vm.shapes.lookup(shape, vm.wk.then) {
                return slot.attrs & crate::shape::PROP_ACCESSOR != 0;
            }
        }
        cur = Value::from_object(crate::es2024_ops::prototype_of(vm, cur));
    }
    true
}

/// Read `then` of `val`. User code that the read runs sees the async context of `promise`.
pub(super) fn read_then(vm: &mut Vm, promise: HeapPtr32, val: Value) -> Result<Value, Value> {
    let then = vm.wk.then;
    let context = kept_context(vm, promise).filter(|_| then_runs_code(vm, val));
    let Some(context) = context else {
        return crate::object::get_prop_result(vm, val, then, None);
    };
    let mut scope = vm.root_scope();
    let (context, val) = (scope.root(context), scope.root(val));
    let promise = scope.root(Value::from_object(promise));
    let key = crate::proxy::key_val_from_atom(scope.vm(), then)?;
    let key = scope.root(key);
    let get = alloc_native_fn(scope.vm(), BuiltinId::ReflectGet as u32, "", 2)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let args = [Value::from_object(get), scope.get(val), scope.get(key)];
    let context = scope.get(context);
    take_left_context(scope.vm(), None);
    let then = scope.vm().call_value(context, Value::UNDEFINED, &args);
    let promise = scope.get_ptr(promise);
    take_left_context(scope.vm(), Some(promise));
    then
}
