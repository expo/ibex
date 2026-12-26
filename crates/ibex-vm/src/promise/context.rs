//! The async context of promise jobs.
//!
//! @ref LLP 0019.003#43-async-context — a dispatcher runs a callback in its context

use crate::builtins::BuiltinId;
use crate::object::alloc_native_fn;
use crate::promise::{PROMISE_CAPABILITY, PROMISE_PENDING};
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, OutOfMemory, PromiseCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// High bit on `VmState::async_context_flags` signaling that `async_hooks` promise lifecycle hooks
/// are active without expanding `VmState` or shifting any tail offsets.
#[cfg(feature = "host-async-context")]
pub const PROMISE_HOOK_FLAG: u32 = 1 << 31;

// @ref LLP 0019.003#43-async-context — a host can opt into registration-time
// binding. `VmRoots::async_context_fn` owns the current dispatcher, ordinary
// `BoundFn` callbacks keep older ones alive, and bit 0 of
// `VmState::async_context_flags` lets C fast paths guard with a single integer test.
#[cfg(feature = "host-async-context")]
pub fn set_async_context(vm: &mut Vm, dispatch: Value) {
    let hook_bit = vm.state.async_context_flags & PROMISE_HOOK_FLAG;
    vm.roots.async_context_fn = dispatch;
    vm.state.async_context_flags = if dispatch.is_undefined() { hook_bit } else { 1 | hook_bit };
}

/// The active dispatcher, for a host that calls back later.
#[cfg(feature = "host-async-context")]
pub fn current_async_context(vm: &Vm) -> Option<Value> {
    let context = vm.roots.async_context_fn;
    context.is_object().then_some(context)
}

/// Bitmask flag for `promiseResolve` listener presence on `Vm::promise_hook_mask`.
#[cfg(feature = "host-async-context")]
pub const PROMISE_HOOK_RESOLVE: u8 = 1 << 3;

/// Install or clear the host callback for `async_hooks` `PROMISE` lifecycle events
/// (`0 = init`, `1 = before`, `2 = after`, `3 = promiseResolve`) along with its active event mask.
#[cfg(feature = "host-async-context")]
pub fn set_promise_hook(vm: &mut Vm, hook: Value, mask: u8) {
    if hook.is_undefined() {
        vm.roots.promise_hook_fn = Value::UNDEFINED;
        vm.promise_hook_mask = 0;
        vm.state.async_context_flags &= !PROMISE_HOOK_FLAG;
    } else {
        vm.roots.promise_hook_fn = hook;
        vm.promise_hook_mask = mask;
        vm.state.async_context_flags |= PROMISE_HOOK_FLAG;
    }
}

/// Whether `async_hooks` promise lifecycle hooks are active (or a deferred `after` is pending).
#[inline(always)]
pub(crate) fn promise_hooks_active(vm: &Vm) -> bool {
    #[cfg(feature = "host-async-context")]
    {
        (vm.state.async_context_flags & PROMISE_HOOK_FLAG) != 0 || vm.deferred_hook_active
    }
    #[cfg(not(feature = "host-async-context"))]
    {
        let _ = vm;
        false
    }
}

#[cfg(feature = "host-async-context")]
fn invoke_promise_hook(vm: &mut Vm, hook: Value, args: &[Value]) -> Option<Value> {
    if hook.is_undefined() || vm.state.status != crate::abi::DISPATCH_OK || vm.memory_exhausted() {
        return None;
    }
    match vm.call_value(hook, Value::UNDEFINED, args) {
        Ok(v) => Some(v),
        Err(_) => {
            if vm.state.status == crate::abi::DISPATCH_THROW && !vm.interrupted_abort {
                vm.state.status = crate::abi::DISPATCH_OK;
                vm.state.exception = Value::UNDEFINED;
                vm.roots.pending_exception = Value::UNDEFINED;
                vm.last_throw_frames.clear();
            }
            None
        }
    }
}

#[cfg(feature = "host-async-context")]
fn bound_cb_of(vm: &Vm, val: Value) -> Option<&BoundCallback> {
    let ptr = val.as_ptr().filter(|_| val.is_object())?;
    let raw = vm.heap.ptr_to_raw(ptr);
    // SAFETY: `val` is a live object pointer in the VM heap.
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(ibex_heap::CellKind::NativeFn)
        || hdr.extra != BuiltinId::BoundCallback as u32
    {
        return None;
    }
    let id = unsafe { (*(raw as *const ibex_heap::NativeFnCell)).bound_cap } as usize;
    vm.roots.bound_callbacks.get(id)
}

/// If `job_cb` is a `PromiseResolveThenableJob` built by [`thenable_job`], return the
/// adopting promise and its captured async context dispatcher (or `undefined`).
#[cfg(feature = "host-async-context")]
fn thenable_job_target(vm: &Vm, job_cb: Value) -> Option<(Value, Value)> {
    let (inner, context) = match bound_cb_of(vm, job_cb)? {
        BoundCallback::BoundFn { target, this_arg, preset_args }
            if this_arg.is_undefined() && preset_args.len() == 1 =>
        {
            (bound_cb_of(vm, preset_args[0])?, *target)
        }
        cb => (cb, Value::UNDEFINED),
    };
    let BoundCallback::BoundFn { target, preset_args, .. } = inner else {
        return None;
    };
    if preset_args.len() != 3 {
        return None;
    }
    let helper_ptr = target.as_ptr().filter(|_| target.is_object())?;
    // SAFETY: `helper_ptr` is a live object pointer referenced by the active job closure.
    let helper_hdr = unsafe { *(vm.heap.ptr_to_raw(helper_ptr) as *const CellHeader) };
    if helper_hdr.kind() != Some(ibex_heap::CellKind::NativeFn)
        || helper_hdr.extra != BuiltinId::PromiseResolve as u32
    {
        return None;
    }
    let BoundCallback::PromiseResolve { promise: p1, .. } = bound_cb_of(vm, preset_args[1])? else {
        return None;
    };
    let BoundCallback::PromiseReject { promise: p2, .. } = bound_cb_of(vm, preset_args[2])? else {
        return None;
    };
    (p1 == p2).then_some((Value::from_object(*p1), context))
}

/// Fire the promise `init` hook if active and return the GC-relocated promise pointer.
#[inline]
pub(crate) fn notify_promise_init(vm: &mut Vm, promise: HeapPtr32, parent: Value) -> HeapPtr32 {
    #[cfg(feature = "host-async-context")]
    if (vm.state.async_context_flags & PROMISE_HOOK_FLAG) != 0 {
        let hook = vm.roots.promise_hook_fn;
        if !hook.is_undefined() {
            let mut scope = vm.root_scope();
            let h_p = scope.root(Value::from_object(promise));
            let args = [Value::from_f64(0.0), Value::from_object(promise), parent];
            invoke_promise_hook(scope.vm(), hook, &args);
            return scope.get_ptr(h_p);
        }
    }
    let _ = (vm, parent);
    promise
}

/// Fire the `promiseResolve` hook if active and at least one hook listens to `promiseResolve`.
#[inline]
pub(crate) fn notify_promise_resolve(vm: &mut Vm, promise: HeapPtr32) {
    #[cfg(feature = "host-async-context")]
    if (vm.state.async_context_flags & PROMISE_HOOK_FLAG) != 0
        && (vm.promise_hook_mask & PROMISE_HOOK_RESOLVE) != 0
    {
        let hook = vm.roots.promise_hook_fn;
        if !hook.is_undefined() {
            let args = [Value::from_f64(3.0), Value::from_object(promise)];
            invoke_promise_hook(vm, hook, &args);
        }
    }
    let _ = (vm, promise);
}

/// Outcome of entering a promise job's `before` hook.
pub(super) struct EnteredHook {
    pub(super) hook: Value,
    /// When `Some(ctx)`, `before` already installed `ctx` with no `domain` active, so a reaction
    /// bound directly to `ctx` can unwrap and invoke its inner callback without re-entering JS.
    pub(super) entered_ctx: Option<Value>,
}

/// Enter a promise reaction or thenable job's `before` hook, or claim a deferred hook kept
/// open across a `PROMISE_CAPABILITY` settle job.
#[inline]
pub(crate) fn enter_job_hook(
    vm: &mut Vm,
    child: Option<HeapPtr32>,
    job_cb: Value,
) -> Option<EnteredHook> {
    #[cfg(feature = "host-async-context")]
    {
        if vm.deferred_hook_active {
            vm.deferred_hook_active = false;
            let hook = core::mem::replace(&mut vm.roots.deferred_promise_hook, Value::UNDEFINED);
            return (!hook.is_undefined()).then_some(EnteredHook { hook, entered_ctx: None });
        }
        if (vm.state.async_context_flags & PROMISE_HOOK_FLAG) == 0 {
            return None;
        }
        let hook = vm.roots.promise_hook_fn;
        if hook.is_undefined() {
            return None;
        }
        let (target, kept) = match child {
            Some(c) => {
                // SAFETY: `c` is a live PromiseCell (real Promise or PROMISE_CAPABILITY).
                let aux = unsafe { (*(vm.heap.ptr_to_raw(c) as *const CellHeader)).aux() };
                let target = if aux == PROMISE_CAPABILITY {
                    super::capability::capability_target(vm, c)?
                } else {
                    Value::from_object(c)
                };
                (target, kept_context(vm, c).unwrap_or(Value::UNDEFINED))
            }
            None => thenable_job_target(vm, job_cb)?,
        };
        let mut scope = vm.root_scope();
        let h_hook = scope.root(hook);
        let h_kept = (!kept.is_undefined()).then(|| scope.root(kept));
        let args = [Value::from_f64(1.0), target, kept];
        let direct = invoke_promise_hook(scope.vm(), hook, &args).and_then(|v| v.as_bool()) == Some(true);
        let entered_ctx = direct.then(|| h_kept.map(|h| scope.get(h))).flatten();
        Some(EnteredHook { hook: scope.get(h_hook), entered_ctx })
    }
    #[cfg(not(feature = "host-async-context"))]
    {
        let _ = (vm, child, job_cb);
        None
    }
}

/// Invoke a non-plain-closure microtask callback, unwrapping a 1-preset `BoundFn` wrapper
/// directly into `call_value`, and bypassing the async-context dispatcher when `before` already
/// entered that exact context with no `domain` active.
#[inline]
pub(super) fn invoke_job_cb(
    vm: &mut Vm,
    cb: Value,
    arg: Value,
    entered_ctx: Option<Value>,
) -> Result<Value, Value> {
    #[cfg(feature = "host-async-context")]
    if let Some(BoundCallback::BoundFn { target, this_arg, preset_args }) = bound_cb_of(vm, cb)
        && preset_args.len() == 1
    {
        let (target, this_arg, inner) = (*target, *this_arg, preset_args[0]);
        if this_arg.is_undefined() && entered_ctx == Some(target) {
            let mut scope = vm.root_scope();
            let h_ctx = scope.root(target);
            let res = scope.vm().call_value(inner, Value::UNDEFINED, &[arg]);
            let ctx_after = scope.vm_ref().roots.async_context_fn;
            if ctx_after != scope.get(h_ctx) {
                leave_async_context(scope.vm(), ctx_after);
            }
            return res;
        }
        return vm.call_value(target, this_arg, &[inner, arg]);
    }
    #[cfg(not(feature = "host-async-context"))]
    let _ = entered_ctx;
    vm.call_value(cb, Value::UNDEFINED, &[arg])
}

/// Resolve or reject `child`, handing off an open `before` hook to `settle_capability` when
/// `child` is a `PROMISE_CAPABILITY` sentinel so `promiseResolve` fires inside `before`..`after`.
#[inline]
pub(crate) fn settle_child_hooked(
    vm: &mut Vm,
    child: HeapPtr32,
    val: Value,
    is_reject: bool,
    hook: Option<Value>,
) -> Result<(), OutOfMemory> {
    #[cfg(feature = "host-async-context")]
    if let Some(h) = hook {
        // SAFETY: `child` is a live rooted PromiseCell.
        let aux = unsafe { (*(vm.heap.ptr_to_raw(child) as *const CellHeader)).aux() };
        if aux == PROMISE_CAPABILITY {
            vm.roots.deferred_promise_hook = h;
        }
    }
    #[cfg(not(feature = "host-async-context"))]
    let _ = hook;
    let res = if is_reject {
        super::settle_promise(vm, child, super::PROMISE_REJECTED, val)
    } else {
        super::resolve_promise(vm, child, val)
    };
    #[cfg(feature = "host-async-context")]
    if !vm.deferred_hook_active {
        vm.roots.deferred_promise_hook = Value::UNDEFINED;
    }
    res
}

/// Fire the paired `after` hook unless it was deferred onto a `PROMISE_CAPABILITY` follow-up job.
#[inline]
pub(crate) fn finish_job_hook(vm: &mut Vm, hook: Option<Value>) {
    #[cfg(feature = "host-async-context")]
    if let Some(h) = hook
        && !vm.deferred_hook_active
    {
        invoke_promise_hook(vm, h, &[Value::from_f64(2.0)]);
    }
    #[cfg(not(feature = "host-async-context"))]
    let _ = (vm, hook);
}

/// Allocate a child `PromiseCell` linked to `parent` for `async_hooks` `triggerAsyncId`.
#[inline]
pub(crate) fn alloc_promise_with_parent(vm: &mut Vm, parent: Value) -> Result<HeapPtr32, OutOfMemory> {
    if promise_hooks_active(vm) {
        let mut scope = vm.root_scope();
        let h_parent = scope.root(parent);
        let ptr = super::alloc_promise_raw(scope.vm())?;
        let parent_live = scope.get(h_parent);
        return Ok(notify_promise_init(scope.vm(), ptr, parent_live));
    }
    super::alloc_promise_raw(vm)
}

/// Make the function that runs `PromiseResolveThenableJob` for `promise` in its async context.
pub(super) fn thenable_job(
    vm: &mut Vm,
    promise: HeapPtr32,
    thenable: Value,
    then_fn: Value,
) -> Result<Value, OutOfMemory> {
    let mut scope = vm.root_scope();
    let h_promise = scope.root(Value::from_object(promise));
    let h_val = scope.root(thenable);
    let h_then = scope.root(then_fn);
    let (res_fn, rej_fn) = super::make_resolver_pair(scope.vm(), promise)?;
    let h_res = scope.root(res_fn);
    let h_rej = scope.root(rej_fn);
    let helper_fn = alloc_native_fn(scope.vm(), BuiltinId::PromiseResolve as u32, "", 1)?;
    let h_helper = scope.root(Value::from_object(helper_fn));
    let job_fn = alloc_native_fn(scope.vm(), BuiltinId::BoundCallback as u32, "", u32::MAX)?;
    let bound = BoundCallback::BoundFn {
        target: scope.get(h_helper),
        this_arg: scope.get(h_val),
        preset_args: vec![scope.get(h_then), scope.get(h_res), scope.get(h_rej)],
    };
    scope.vm().attach_bound_callback(job_fn, bound);
    let promise = scope.get_ptr(h_promise);
    let kept = release_context(scope.vm(), promise);
    let context = kept.unwrap_or_else(|| async_context(scope.vm()));
    if context.is_undefined() {
        return Ok(Value::from_object(job_fn));
    }
    bind_to(scope.vm(), context, Value::from_object(job_fn))
}

/// Replace a dispatcher already in place, without allocating. False leaves
/// everything to [`set_async_context`].
#[cfg(feature = "host-async-context")]
pub fn replace_async_context(vm: &mut Vm, dispatch: Value) -> bool {
    if (vm.state.async_context_flags & !PROMISE_HOOK_FLAG) == 0 || !dispatch.is_object() {
        return false;
    }
    vm.roots.async_context_fn = dispatch;
    true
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
    {
        if (vm.state.async_context_flags & !PROMISE_HOOK_FLAG) != 0 {
            return vm.roots.async_context_fn;
        }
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
    if context.is_undefined() {
        return Ok(callback);
    }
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
