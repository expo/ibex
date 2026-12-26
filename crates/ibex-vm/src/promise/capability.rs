//! Reactions that settle a `PromiseCapability`, as `then` on a `Promise` subclass makes.
//!
//! The child of such a reaction is an internal promise in the state [`PROMISE_CAPABILITY`]. No
//! other code can reach it. Its one reaction holds the capability's `resolve` and `reject`.

use super::{add_reaction, alloc_promise, bind_to, enqueue_next, release_context};
use crate::vm::{MicrotaskJob, Vm};
use ibex_heap::{CellHeader, CellKind, OutOfMemory, PromiseCell, SmallValueArrayCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// The state of a promise that is only the child of a reaction with a capability.
pub const PROMISE_CAPABILITY: u16 = 3;

/// Make the child of a reaction whose result goes to `resolve` or `reject`.
pub(crate) fn capability_child(
    vm: &mut Vm,
    resolve: Value,
    reject: Value,
) -> Result<HeapPtr32, OutOfMemory> {
    let mut scope = vm.root_scope();
    let (resolve, reject) = (scope.root(resolve), scope.root(reject));
    let child = alloc_promise(scope.vm())?;
    let h_child = scope.root(Value::from_object(child));
    add_reaction(&mut scope, h_child, resolve, reject, None)?;
    let child = scope.get_ptr(h_child);
    // SAFETY: the scope roots the live promise.
    unsafe {
        let cell = scope.vm().heap.ptr_to_raw(child) as *mut PromiseCell;
        (*cell).header =
            CellHeader::new(CellKind::Promise, (*cell).header.flags(), PROMISE_CAPABILITY, 0);
    }
    Ok(child)
}

/// Pass the result of a finished job to the capability in `child`. The call is the next job, so
/// no other job can run between the handler and `resolve` or `reject`.
pub(super) fn settle_capability(
    vm: &mut Vm,
    child: HeapPtr32,
    is_reject: bool,
    val: Value,
) -> Result<(), OutOfMemory> {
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
    let callback = match context {
        Some(context) => bind_to(scope.vm(), context, callback)?,
        None => callback,
    };
    let arg = scope.get(h_val);
    enqueue_next(scope.vm(), MicrotaskJob {
        callback,
        arg,
        child: HeapPtr32::NULL,
        is_reject: false,
        host: false,
        is_failure_handler: false,
    })
}
