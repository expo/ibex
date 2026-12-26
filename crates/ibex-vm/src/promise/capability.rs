//! Reactions that settle a `PromiseCapability`, as `then` on a `Promise` subclass makes.
//!
//! The child of such a reaction is an internal promise in the state [`PROMISE_CAPABILITY`]. No
//! other code can reach it. Its one reaction holds the capability's `resolve` and `reject`.

use super::context::{bind_to, release_context};
use super::{add_reaction, alloc_promise_raw, enqueue_next, is_promise};
use crate::vm::{MicrotaskJob, Vm};
use ibex_heap::{CellHeader, CellKind, OutOfMemory, PromiseCell, SmallValueArrayCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// The state of a promise that is only the child of a reaction with a capability.
pub const PROMISE_CAPABILITY: u16 = 3;

/// Make the child of a reaction whose result goes to `resolve` or `reject`.
/// If `cap_promise` is a `Promise` (for example a `Promise` subclass), store it in slot 2 so
/// `async_hooks` can report `before`/`after` for that promise.
pub(crate) fn capability_child(
    vm: &mut Vm,
    resolve: Value,
    reject: Value,
    cap_promise: Value,
) -> Result<HeapPtr32, OutOfMemory> {
    let mut scope = vm.root_scope();
    let (resolve, reject) = (scope.root(resolve), scope.root(reject));
    let target = is_promise(scope.vm_ref(), cap_promise).then(|| scope.root(cap_promise));
    let child = alloc_promise_raw(scope.vm())?;
    let h_child = scope.root(Value::from_object(child));
    add_reaction(&mut scope, h_child, resolve, reject, target)?;
    let child = scope.get_ptr(h_child);
    // SAFETY: the scope roots the live promise.
    unsafe {
        let cell = scope.vm().heap.ptr_to_raw(child) as *mut PromiseCell;
        (*cell).header =
            CellHeader::new(CellKind::Promise, (*cell).header.flags(), PROMISE_CAPABILITY, 0);
    }
    Ok(child)
}

/// Return the subclass `Promise` tracked by a `PROMISE_CAPABILITY` sentinel, if any.
#[cfg(feature = "host-async-context")]
pub(super) fn capability_target(vm: &Vm, child: HeapPtr32) -> Option<Value> {
    let reactions = unsafe { (*(vm.heap.ptr_to_raw(child) as *const PromiseCell)).reactions };
    if reactions.is_null() {
        return None;
    }
    let slots = unsafe {
        vm.heap.ptr_to_raw(reactions).add(core::mem::size_of::<SmallValueArrayCell>())
            as *const SmallValue
    };
    let val = vm.unpack_small_value(unsafe { *slots.add(2) });
    is_promise(vm, val).then_some(val)
}

/// Pass the result of a finished job to the capability in `child`. The call is the next job, so
/// no other job can run between the handler and `resolve` or `reject`.
pub(super) fn settle_capability(
    vm: &mut Vm,
    child: HeapPtr32,
    is_reject: bool,
    val: Value,
) -> Result<(), OutOfMemory> {
    #[cfg(feature = "host-async-context")]
    let defer_after = !vm.roots.deferred_promise_hook.is_undefined();
    #[cfg(not(feature = "host-async-context"))]
    let defer_after = false;
    let context = release_context(vm, child);
    // SAFETY: `capability_child` gave the live child one reaction of three slots.
    let callback = unsafe {
        let reactions = (*(vm.heap.ptr_to_raw(child) as *const PromiseCell)).reactions;
        let slots = vm.heap.ptr_to_raw(reactions).add(core::mem::size_of::<SmallValueArrayCell>());
        *(slots as *const SmallValue).add(usize::from(is_reject))
    };
    let callback = vm.unpack_small_value(callback);
    let mut scope = vm.root_scope();
    let h_val = scope.root(val);
    // When a `before` hook is kept open for this follow-up job, the active frame already holds
    // the promise's async ID and the reaction's stores (including any `enterWith` change).
    let callback = match context {
        Some(context) if !defer_after => bind_to(scope.vm(), context, callback)?,
        _ => callback,
    };
    let arg = scope.get(h_val);
    enqueue_next(scope.vm(), MicrotaskJob {
        callback,
        arg,
        child: HeapPtr32::NULL,
        is_reject: false,
        host: false,
        is_failure_handler: false,
    })?;
    #[cfg(feature = "host-async-context")]
    if defer_after {
        scope.vm().deferred_hook_active = true;
    }
    Ok(())
}
