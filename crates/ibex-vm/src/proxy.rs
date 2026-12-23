//! ES2024 `Proxy`, `Proxy.revocable`, and `Reflect.*` runtime implementation.
//!
//! Covers all 13 ECMAScript Proxy internal-method traps (`get`, `set`, `has`, `deleteProperty`,
//! `apply`, `construct`, `ownKeys`, `getOwnPropertyDescriptor`, `defineProperty`,
//! `getPrototypeOf`, `setPrototypeOf`, `isExtensible`, `preventExtensions`) with ES2024
//! invariant enforcement. Checked exclusively on slow paths; 0% overhead on normal PICs.
//!
//! @ref LLP 0003#1-gc-cell-extensions-ibex-heap--ibex-vm — Proxy & Reflect

use crate::array::{array_get, array_len};
use crate::builtins::BuiltinId;
use crate::collections::same_value;
use crate::descriptor::is_object_extensible;
use crate::object_es2024::prevent_extensions;
use crate::object::{
    alloc_array, alloc_native_fn, alloc_object_with_proto, array_push, delete_prop_by_atom,
    get_prop_by_atom, get_prop_result, has_prop_by_atom, prototype_of, put_own_prop_unchecked,
    set_prototype_of,
};
use crate::string::value_to_bool;
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, CellKind, ElementsKind, ProxyCell};
use ibex_value::{HeapPtr32, Value};

#[inline]
pub fn is_proxy(vm: &Vm, val: Value) -> bool {
    if let Some(p) = val.as_ptr()
        && val.is_object()
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
        return hdr.kind() == Some(CellKind::Proxy);
    }
    false
}

// @ref LLP 0019.003#3-built-in-identity-and-discovery — a trusted host may
// use one proxy to implement a plain record. Match by identity, never by
// checking user-controlled properties or unwrapping arbitrary proxies.
#[cfg(feature = "host-clone-record")]
pub fn register_clone_record(vm: &mut Vm, record: Value) -> Result<(), crate::VmError> {
    let key = vm.roots.atoms.intern_internal("\0@cloneRecord");
    let global = vm.roots.intrinsics.global_obj;
    crate::object::put_own_prop_with_attrs(vm, global, key, record, 0)
        .map_err(|_| crate::VmError::OutOfMemory)
}

#[cfg(feature = "host-clone-record")]
pub(super) fn is_clone_record(vm: &mut Vm, val: Value) -> bool {
    let key = vm.roots.atoms.intern_internal("\0@cloneRecord");
    let global = Value::from_object(vm.roots.intrinsics.global_obj);
    get_prop_by_atom(vm, global, key).as_ptr() == val.as_ptr()
}

/// Unified ECMAScript `IsCallable` check: true for `Closure`, `NativeFn`, and callable `Proxy`
/// (including revoked proxies whose original target was callable; safely handles nested proxies).
#[inline]
pub fn is_callable(vm: &Vm, val: Value) -> bool {
    let mut cur = val;
    for _ in 0..64 {
        let Some(p) = cur.as_ptr() else {
            return false;
        };
        if !cur.is_object() {
            return false;
        }
        let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Closure | CellKind::NativeFn) => return true,
            Some(CellKind::Object) if p == vm.roots.intrinsics.function_proto => return true,
            Some(CellKind::Proxy) => {
                if hdr.aux() != 0 {
                    return true;
                }
                let cell = unsafe { &*(vm.heap.ptr_to_raw(p) as *const ProxyCell) };
                if cell.header.extra != 0 || cell.target.is_null() {
                    return false;
                }
                cur = Value::from_object(cell.target);
            }
            _ => return false,
        }
    }
    false
}

pub fn alloc_proxy(vm: &mut Vm, target: Value, handler: Value) -> Result<HeapPtr32, Value> {
    if !target.is_object() || !handler.is_object() {
        return Err(
            vm.make_type_error("Cannot create proxy with a non-object as target or handler")
        );
    }
    let callable_flag = u16::from(is_callable(vm, target));
    let mut scope = vm.root_scope();
    let h_t = scope.root(target);
    let h_h = scope.root(handler);
    let ptr = scope
        .vm()
        .alloc_gc(core::mem::size_of::<ProxyCell>())
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let t_live = scope.get_ptr(h_t);
    let h_live = scope.get_ptr(h_h);
    unsafe {
        let cell = scope.vm_ref().heap.ptr_to_raw(ptr) as *mut ProxyCell;
        (*cell).header = CellHeader::new(CellKind::Proxy, 0, callable_flag, 0);
        (*cell).target = t_live;
        (*cell).handler = h_live;
    }
    Ok(ptr)
}

/// Mark a `ProxyCell` with `FLAG_PROXY_HOST` so `[[Get]]` and `[[Set]]` dispatch directly to
/// `Vm::host_ext.native_proxy_hooks`.
pub fn mark_proxy_host(vm: &mut Vm, proxy_ptr: HeapPtr32) {
    unsafe {
        let cell = vm.heap.ptr_to_raw(proxy_ptr) as *mut ProxyCell;
        let hdr = (*cell).header;
        if hdr.kind() == Some(CellKind::Proxy) {
            (*cell).header = CellHeader::new(
                CellKind::Proxy,
                hdr.flags() | ibex_heap::FLAG_PROXY_HOST,
                hdr.aux(),
                hdr.extra,
            );
        }
    }
}

pub(super) fn proxy_parts(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<(HeapPtr32, HeapPtr32), Value> {
    let (revoked, target, handler) = unsafe {
        let c = &*(vm.heap.ptr_to_raw(proxy_ptr) as *const ProxyCell);
        (c.header.extra, c.target, c.handler)
    };
    if revoked != 0 || target.is_null() || handler.is_null() {
        return Err(vm.make_type_error("Cannot perform operation on a proxy that has been revoked"));
    }
    Ok((target, handler))
}

/// ES2024 `GetMethod(handler, trapName)`: propagates getter throws and throws TypeError if non-callable.
pub(super) fn get_trap_atom(vm: &mut Vm, handler: Value, atom: u32, name: &str) -> Result<Option<Value>, Value> {
    let trap = get_prop_result(vm, handler, atom, None)?;
    if trap.is_undefined() || trap.is_null() {
        return Ok(None);
    }
    if !is_callable(vm, trap) {
        return Err(vm.make_type_error(&format!("Proxy '{name}' trap is not a function")));
    }
    Ok(Some(trap))
}

pub(super) fn get_trap(vm: &mut Vm, handler: Value, name: &str) -> Result<Option<Value>, Value> {
    let a = vm.roots.atoms.intern(name);
    get_trap_atom(vm, handler, a, name)
}

pub(crate) fn key_val_from_atom(vm: &mut Vm, atom: u32) -> Result<Value, Value> {
    if let Some(sym) = vm.roots.atoms.symbol_for_atom(atom) {
        return Ok(Value::from_symbol(sym));
    }
    let p = vm
        .get_atom_str_cell(atom)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

pub(super) fn target_is_extensible(vm: &mut Vm, target: Value) -> Result<bool, Value> {
    if is_proxy(vm, target) {
        return proxy_is_extensible(vm, target.as_ptr().unwrap());
    }
    Ok(is_object_extensible(vm, target.as_ptr().unwrap()))
}

pub(super) fn target_get_proto(vm: &mut Vm, target: Value) -> Result<Value, Value> {
    if is_proxy(vm, target) {
        return proxy_get_proto(vm, target.as_ptr().unwrap());
    }
    let p = prototype_of(vm, target);
    Ok(if p.is_null() {
        Value::NULL
    } else {
        Value::from_object(p)
    })
}

pub(super) fn target_get_own_desc(vm: &mut Vm, target: Value, key_val: Value) -> Result<Value, Value> {
    crate::descriptor::builtin_get_own_property_descriptor(vm, target, key_val)
}

pub(super) fn desc_prop_bool(vm: &mut Vm, desc: Value, name: &str) -> bool {
    let a = vm.roots.atoms.intern(name);
    let v = get_prop_by_atom(vm, desc, a);
    unsafe { value_to_bool(vm.heap.cage_base(), v) }
}

pub(super) fn desc_has_prop(vm: &mut Vm, desc: Value, name: &str) -> bool {
    let a = vm.roots.atoms.intern(name);
    has_prop_by_atom(vm, desc, a)
}

// @ref LLP 0003#1 — only a guest descriptor can inherit its fields.
enum DescriptorSource {
    Stored,
    Trap,
}

impl DescriptorSource {
    fn is_accessor(&self, vm: &mut Vm, desc: Value) -> bool {
        match self {
            // FromPropertyDescriptor always writes both fields for an accessor.
            Self::Stored => matches!(
                crate::object_fast::fast_own_prop_desc(vm, desc, vm.wk.get),
                crate::object_fast::FastOwnProp::Data { .. }
            ),
            Self::Trap => desc_has_prop(vm, desc, "get") || desc_has_prop(vm, desc, "set"),
        }
    }
}

fn invariant_descriptor(
    vm: &mut Vm,
    target: Value,
    atom: u32,
    key: Value,
) -> Result<(Value, DescriptorSource), Value> {
    if is_proxy(vm, target) {
        return proxy_reflect::proxy_descriptor(vm, target.as_ptr().unwrap(), atom);
    }
    Ok((target_get_own_desc(vm, target, key)?, DescriptorSource::Stored))
}

/// Return the installed native proxy hooks when `ptr` is an unrevoked `FLAG_PROXY_HOST` proxy.
#[inline(always)]
pub(crate) fn host_proxy_hooks(
    vm: &Vm,
    ptr: HeapPtr32,
) -> Option<crate::host::NativeProxyHooks> {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() == Some(CellKind::Proxy)
        && (hdr.meta & ibex_heap::FLAG_PROXY_HOST) != 0
        && hdr.extra == 0
    {
        vm.host_ext.native_proxy_hooks
    } else {
        None
    }
}

/// ES2024 §10.5.8 `[[Get]](P, Receiver)`
pub fn proxy_get(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    receiver: Value,
) -> Result<Value, Value> {
    if let Some(hooks) = host_proxy_hooks(vm, proxy_ptr) {
        return (hooks.get)(vm, proxy_ptr, atom, receiver);
    }
    match begin_proxy_get(vm, proxy_ptr, atom, receiver)? {
        ProxyGet::Done(v) => Ok(v),
        ProxyGet::Trap(call) => call_proxy_get(vm, atom, call),
    }
}

pub(crate) enum ProxyGet {
    Done(Value),
    Trap([Value; 5]),
}

/// Resolve the handler and property key exactly once, including any getter effects.
/// @ref LLP 0001#8 — cold and cached reads can transfer to the same trap frame
pub(crate) fn begin_proxy_get(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    receiver: Value,
) -> Result<ProxyGet, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_r = scope.root(receiver);
    let h_val = scope.get(h_h);
    let a_get = scope.vm_ref().wk.get;
    let Some(trap) = get_trap_atom(scope.vm(), h_val, a_get, "get")? else {
        let t = scope.get(h_t);
        let r = scope.get(h_r);
        if is_proxy(scope.vm_ref(), t) {
            return proxy_get(scope.vm(), t.as_ptr().unwrap(), atom, r).map(ProxyGet::Done);
        }
        let kv = key_val_from_atom(scope.vm(), atom)?;
        let t = scope.get(h_t);
        let r = scope.get(h_r);
        return builtin_reflect(scope.vm(), 0, &[t, kv, r]).map(ProxyGet::Done);
    };
    let h_trap = scope.root(trap);
    let hv_cache = scope.get(h_h);
    crate::object_fast::record_proxy_get_handler_shape(scope.vm(), hv_cache, trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_key = scope.root(key_v);
    Ok(ProxyGet::Trap([h_trap, h_h, h_t, h_key, h_r].map(|h| scope.get(h))))
}

pub(crate) fn call_proxy_get(vm: &mut Vm, atom: u32, call: [Value; 5]) -> Result<Value, Value> {
    let [trap, handler, target, key, receiver] = call;
    let mut scope = vm.root_scope();
    let h_t = scope.root(target);
    let h_key = scope.root(key);
    let res = scope.vm().call_value(trap, handler, &[target, key, receiver])?;
    let (target, key) = (scope.get(h_t), scope.get(h_key));
    verify_proxy_get_invariants(scope.vm(), target, atom, key, res)
}

/// ES2024 §10.5.8 checks the descriptor *after* a successful trap.
pub(crate) fn verify_proxy_get_invariants(
    vm: &mut Vm,
    target: Value,
    atom: u32,
    key: Value,
    result: Value,
) -> Result<Value, Value> {
    if crate::object_fast::check_proxy_get_fast(vm, target, atom, result)? {
        return Ok(result);
    }
    let mut scope = vm.root_scope();
    let h_res = scope.root(result);
    let (td, source) = invariant_descriptor(scope.vm(), target, atom, key)?;
    if td.is_object() {
        let h_td = scope.root(td);
        let configurable = desc_prop_bool(scope.vm(), td, "configurable");
        if !configurable {
            let td = scope.get(h_td);
            if !source.is_accessor(scope.vm(), td) {
                let writable = desc_prop_bool(scope.vm(), td, "writable");
                if !writable {
                    let a_val = scope.vm().roots.atoms.intern("value");
                    let tval = get_prop_by_atom(scope.vm(), td, a_val);
                    let r = scope.get(h_res);
                    if !same_value(scope.vm_ref(), r, tval) {
                        return Err(scope.vm().make_type_error(
                            "'get' on proxy: property is read-only and non-configurable",
                        ));
                    }
                }
            } else {
                let a_get = scope.vm().roots.atoms.intern("get");
                let tget = get_prop_by_atom(scope.vm(), td, a_get);
                if tget.is_undefined() && !scope.get(h_res).is_undefined() {
                    return Err(scope.vm().make_type_error(
                        "'get' on proxy: non-configurable accessor has undefined getter",
                    ));
                }
            }
        }
    }
    Ok(scope.get(h_res))
}

/// ES2024 §10.5.9 `[[Set]](P, V, Receiver)`
pub fn proxy_set(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    val: Value,
    receiver: Value,
) -> Result<bool, Value> {
    if let Some(hooks) = host_proxy_hooks(vm, proxy_ptr) {
        return (hooks.set)(vm, proxy_ptr, atom, val, receiver);
    }
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_v = scope.root(val);
    let h_r = scope.root(receiver);
    let hv = scope.get(h_h);
    let a_set = scope.vm_ref().wk.set;
    let Some(trap) = get_trap_atom(scope.vm(), hv, a_set, "set")? else {
        let tv = scope.get(h_t);
        let vv = scope.get(h_v);
        let rv = scope.get(h_r);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_set(scope.vm(), tv.as_ptr().unwrap(), atom, vv, rv);
        }
        let kv = key_val_from_atom(scope.vm(), atom)?;
        let tv = scope.get(h_t);
        let vv = scope.get(h_v);
        let rv = scope.get(h_r);
        let ok = builtin_reflect(scope.vm(), 1, &[tv, kv, vv, rv])?;
        return Ok(ok.as_bool().unwrap_or(false));
    };
    let h_trap = scope.root(trap);
    let hv_cache = scope.get(h_h);
    crate::fast_paths_w21::record_proxy_set_handler_shape(scope.vm(), hv_cache, trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_key = scope.root(key_v);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let vv = scope.get(h_v);
    let rv = scope.get(h_r);
    let res = scope.vm().call_value(tr, hv, &[tv, kv, vv, rv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let (tv, kv, vv_chk) = (scope.get(h_t), scope.get(h_key), scope.get(h_v));
    verify_proxy_set_invariants(scope.vm(), tv, atom, kv, vv_chk)?;
    Ok(true)
}

/// ES2024 §10.5.9 steps 11–12 post-trap invariant check for `Proxy [[Set]]`.
pub(crate) fn verify_proxy_set_invariants(
    vm: &mut Vm,
    target: Value,
    atom: u32,
    key: Value,
    val: Value,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_t = scope.root(target);
    let h_k = scope.root(key);
    let h_v = scope.root(val);
    if crate::object_fast::check_proxy_set_fast(scope.vm(), target, atom, val)? {
        return Ok(());
    }
    let (tv, kv) = (scope.get(h_t), scope.get(h_k));
    let (td, source) = invariant_descriptor(scope.vm(), tv, atom, kv)?;
    if td.is_object() {
        let h_td = scope.root(td);
        if !desc_prop_bool(scope.vm(), td, "configurable") {
            let td = scope.get(h_td);
            if !source.is_accessor(scope.vm(), td) {
                if !desc_prop_bool(scope.vm(), td, "writable") {
                    let a_val = scope.vm().roots.atoms.intern("value");
                    let tval = get_prop_by_atom(scope.vm(), td, a_val);
                    let vv = scope.get(h_v);
                    if !same_value(scope.vm_ref(), vv, tval) {
                        return Err(scope.vm().make_type_error(
                            "'set' on proxy: trap returned truish for non-writable non-configurable property",
                        ));
                    }
                }
            } else {
                let a_set = scope.vm().roots.atoms.intern("set");
                if get_prop_by_atom(scope.vm(), td, a_set).is_undefined() {
                    return Err(scope.vm().make_type_error(
                        "'set' on proxy: trap returned truish for non-configurable accessor with undefined setter",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// ES2024 §10.5.7 `[[HasProperty]](P)`
pub fn proxy_has(vm: &mut Vm, proxy_ptr: HeapPtr32, atom: u32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "has")? else {
        let tv = scope.get(h_t);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_has(scope.vm(), tv.as_ptr().unwrap(), atom);
        }
        return Ok(has_prop_by_atom(scope.vm(), tv, atom));
    };
    let h_trap = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_key = scope.root(key_v);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let res = scope.vm().call_value(tr, hv, &[tv, kv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        let tv = scope.get(h_t);
        let kv = scope.get(h_key);
        let td = target_get_own_desc(scope.vm(), tv, kv)?;
        if td.is_object() {
            let configurable = desc_prop_bool(scope.vm(), td, "configurable");
            if !configurable {
                return Err(scope.vm().make_type_error(
                    "'has' on proxy: trap returned falsish for non-configurable property",
                ));
            }
            let tv = scope.get(h_t);
            if !target_is_extensible(scope.vm(), tv)? {
                return Err(scope.vm().make_type_error(
                    "'has' on proxy: trap returned falsish for own property of non-extensible target",
                ));
            }
        }
    }
    Ok(ok)
}

/// ES2024 §10.5.10 `[[Delete]](P)`
pub fn proxy_delete(vm: &mut Vm, proxy_ptr: HeapPtr32, atom: u32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "deleteProperty")? else {
        let tv = scope.get(h_t);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_delete(scope.vm(), tv.as_ptr().unwrap(), atom);
        }
        return Ok(delete_prop_by_atom(scope.vm(), tv, atom));
    };
    let h_trap = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_key = scope.root(key_v);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let res = scope.vm().call_value(tr, hv, &[tv, kv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let td = target_get_own_desc(scope.vm(), tv, kv)?;
    if td.is_object() {
        let configurable = desc_prop_bool(scope.vm(), td, "configurable");
        if !configurable {
            return Err(scope.vm().make_type_error(
                "'deleteProperty' on proxy: trap returned truish for non-configurable property",
            ));
        }
        let tv = scope.get(h_t);
        if !target_is_extensible(scope.vm(), tv)? {
            return Err(scope.vm().make_type_error(
                "'deleteProperty' on proxy: trap returned truish for own property of non-extensible target",
            ));
        }
    }
    Ok(true)
}

/// ES2024 §10.5.12 `[[Call]](thisArgument, argumentsList)`
pub fn proxy_apply(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    this_arg: Value,
    args: &[Value],
) -> Result<Value, Value> {
    match begin_proxy_apply(vm, proxy_ptr, this_arg, args)? {
        ProxyApply::Done(v) => Ok(v),
        ProxyApply::Trap([trap, handler, target, this, list]) => vm.call_value(trap, handler, &[target, this, list]),
    }
}

pub(crate) enum ProxyApply {
    /// There is no trap. This is the result of calling the target.
    Done(Value),
    /// `[trap, handler, target, thisArgument, argumentsList]`, not yet called.
    Trap([Value; 5]),
}

/// The part of `[[Call]]` before the trap runs, including the observable trap lookup.
pub(crate) fn begin_proxy_apply(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    this_arg: Value,
    args: &[Value],
) -> Result<ProxyApply, Value> {
    if !is_callable(vm, Value::from_object(proxy_ptr)) {
        return Err(vm.make_type_error("value is not a function"));
    }
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_this = scope.root(this_arg);
    let h_args = scope.root_slice(args);
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "apply")? else {
        let tv = scope.get(h_t);
        let th = scope.get(h_this);
        let live_args = scope
            .try_slice_to_scratch(h_args)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let res = scope.vm().call_value(tv, th, live_args.as_slice());
        live_args.release(&mut scope.vm().heap);
        return res.map(ProxyApply::Done);
    };
    let h_trap = scope.root(trap);
    let hv_cache = scope.get(h_h);
    if hv_cache.is_object() && trap.is_object() {
        let hp = hv_cache.as_ptr().unwrap();
        let tp = trap.as_ptr().unwrap();
        let (hhdr, thdr) = unsafe {
            (
                *(scope.vm_ref().heap.ptr_to_raw(hp) as *const CellHeader),
                *(scope.vm_ref().heap.ptr_to_raw(tp) as *const CellHeader),
            )
        };
        if hhdr.kind() == Some(CellKind::Object)
            && thdr.kind() == Some(CellKind::Closure)
            && hhdr.extra != 0
            && !scope.vm_ref().shapes.is_dict(hhdr.extra)
        {
            let a_apply = scope.vm().roots.atoms.intern("apply");
            if let Some(desc) = scope.vm_ref().shapes.lookup(hhdr.extra, a_apply)
                && (desc.attrs & crate::shape::PROP_ACCESSOR) == 0
                && desc.slot < 0x10000
            {
                crate::pic_cache::record_by_val_get_raw(
                    scope.vm(),
                    hhdr.extra,
                    0xFFFF_FFFB,
                    desc.slot,
                    0,
                );
            }
        }
    }
    let arr = alloc_array(scope.vm(), args.len().max(2), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_arr = scope.root(Value::from_object(arr));
    for i in 0..scope.slice_len(h_args) {
        let a = scope.get_ptr(h_arr);
        let v = scope.slice_get(h_args, i);
        array_push(scope.vm(), a, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let th = scope.get(h_this);
    let av = scope.get(h_arr);
    Ok(ProxyApply::Trap([tr, hv, tv, th, av]))
}

/// ES2024 §10.5.13 `[[Construct]](argumentsList, newTarget)`
pub fn proxy_construct(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    args: &[Value],
    new_target: Value,
) -> Result<Value, Value> {
    if !crate::es2024_ops::is_constructor(vm, Value::from_object(proxy_ptr)) {
        return Err(vm.make_type_error("Proxy target is not a constructor"));
    }
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_nt = scope.root(new_target);
    let h_args = scope.root_slice(args);
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "construct")? else {
        let arr = alloc_array(scope.vm(), args.len().max(2), ElementsKind::PackedValues)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let h_arr = scope.root(Value::from_object(arr));
        for i in 0..scope.slice_len(h_args) {
            let a = scope.get_ptr(h_arr);
            let v = scope.slice_get(h_args, i);
            array_push(scope.vm(), a, v)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        }
        let tv = scope.get(h_t);
        let av = scope.get(h_arr);
        let nt = scope.get(h_nt);
        return crate::es2024_ops::builtin_reflect_construct(scope.vm(), &[tv, av, nt]);
    };
    let h_trap = scope.root(trap);
    let arr = alloc_array(scope.vm(), args.len().max(2), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_arr = scope.root(Value::from_object(arr));
    for i in 0..scope.slice_len(h_args) {
        let a = scope.get_ptr(h_arr);
        let v = scope.slice_get(h_args, i);
        array_push(scope.vm(), a, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let av = scope.get(h_arr);
    let nt = scope.get(h_nt);
    let res = scope.vm().call_value(tr, hv, &[tv, av, nt])?;
    if !res.is_object() {
        return Err(scope
            .vm()
            .make_type_error("'construct' on proxy: trap returned non-object"));
    }
    Ok(res)
}

/// ES2024 §10.5.1 `[[GetPrototypeOf]]()`
pub fn proxy_get_proto(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<Value, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "getPrototypeOf")? else {
        let tv = scope.get(h_t);
        return target_get_proto(scope.vm(), tv);
    };
    let h_trap = scope.root(trap);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let res = scope.vm().call_value(tr, hv, &[tv])?;
    if !res.is_object() && !res.is_null() {
        return Err(scope
            .vm()
            .make_type_error("'getPrototypeOf' on proxy: trap returned neither object nor null"));
    }
    let h_res = scope.root(res);
    let tv = scope.get(h_t);
    if !target_is_extensible(scope.vm(), tv)? {
        let tv = scope.get(h_t);
        let tp = target_get_proto(scope.vm(), tv)?;
        let rv = scope.get(h_res);
        if !same_value(scope.vm_ref(), rv, tp) {
            return Err(scope.vm().make_type_error(
                "'getPrototypeOf' on proxy: proxy target is non-extensible and trap did not return its actual prototype",
            ));
        }
    }
    Ok(scope.get(h_res))
}

/// ES2024 §10.5.2 `[[SetPrototypeOf]](V)`
pub fn proxy_set_proto(vm: &mut Vm, proxy_ptr: HeapPtr32, proto: Value) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_p = scope.root(proto);
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "setPrototypeOf")? else {
        let tv = scope.get(h_t);
        let pv = scope.get(h_p);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_set_proto(scope.vm(), tv.as_ptr().unwrap(), pv);
        }
        let p_ptr = if pv.is_null() {
            HeapPtr32::NULL
        } else {
            pv.as_ptr().unwrap()
        };
        return Ok(set_prototype_of(scope.vm(), tv.as_ptr().unwrap(), p_ptr).is_ok());
    };
    let h_trap = scope.root(trap);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let pv = scope.get(h_p);
    let res = scope.vm().call_value(tr, hv, &[tv, pv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let tv = scope.get(h_t);
    if !target_is_extensible(scope.vm(), tv)? {
        let tv = scope.get(h_t);
        let tp = target_get_proto(scope.vm(), tv)?;
        let pv = scope.get(h_p);
        if !same_value(scope.vm_ref(), pv, tp) {
            return Err(scope.vm().make_type_error(
                "'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on non-extensible target",
            ));
        }
    }
    Ok(true)
}

/// ES2024 §10.5.3 `[[IsExtensible]]()`
pub fn proxy_is_extensible(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "isExtensible")? else {
        let tv = scope.get(h_t);
        return target_is_extensible(scope.vm(), tv);
    };
    let h_trap = scope.root(trap);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let res = scope.vm().call_value(tr, hv, &[tv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    let tv = scope.get(h_t);
    let target_ext = target_is_extensible(scope.vm(), tv)?;
    if ok != target_ext {
        return Err(scope.vm().make_type_error(
            "'isExtensible' on proxy: trap result does not reflect extensibility of proxy target",
        ));
    }
    Ok(ok)
}

/// ES2024 §10.5.4 `[[PreventExtensions]]()`
pub fn proxy_prevent_extensions(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "preventExtensions")? else {
        let tv = scope.get(h_t);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_prevent_extensions(scope.vm(), tv.as_ptr().unwrap());
        }
        return Ok(prevent_extensions(scope.vm(), tv.as_ptr().unwrap()));
    };
    let h_trap = scope.root(trap);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let res = scope.vm().call_value(tr, hv, &[tv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if ok {
        let tv = scope.get(h_t);
        if target_is_extensible(scope.vm(), tv)? {
            return Err(scope.vm().make_type_error(
                "'preventExtensions' on proxy: trap returned truish but proxy target is extensible",
            ));
        }
    }
    Ok(ok)
}

/// ES2024 `ValidateAndApplyPropertyDescriptor` compatibility check for Proxy invariants
/// (`[[DefineOwnProperty]]` §10.5.6 and `[[GetOwnProperty]]` §10.5.5) when `targetDesc` is non-configurable.
pub(super) fn check_non_config_desc_compatible(
    vm: &mut Vm,
    desc: Value,
    td: Value,
    trap_name: &str,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_d = scope.root(desc);
    let h_td = scope.root(td);
    let dv = scope.get(h_d);
    if desc_has_prop(scope.vm(), dv, "configurable") && desc_prop_bool(scope.vm(), dv, "configurable")
    {
        return Err(scope.vm().make_type_error(&format!(
            "'{trap_name}' on proxy: incompatible configurable descriptor for non-configurable property"
        )));
    }
    let dv = scope.get(h_d);
    let tdv = scope.get(h_td);
    if desc_has_prop(scope.vm(), dv, "enumerable")
        && desc_prop_bool(scope.vm(), dv, "enumerable")
            != desc_prop_bool(scope.vm(), tdv, "enumerable")
    {
        return Err(scope.vm().make_type_error(&format!(
            "'{trap_name}' on proxy: incompatible enumerable descriptor for non-configurable property"
        )));
    }
    let dv = scope.get(h_d);
    let tdv = scope.get(h_td);
    let d_is_acc = desc_has_prop(scope.vm(), dv, "get") || desc_has_prop(scope.vm(), dv, "set");
    let d_is_data =
        desc_has_prop(scope.vm(), dv, "value") || desc_has_prop(scope.vm(), dv, "writable");
    let t_is_acc = desc_has_prop(scope.vm(), tdv, "get") || desc_has_prop(scope.vm(), tdv, "set");
    if (d_is_acc || d_is_data) && (d_is_acc != t_is_acc) {
        return Err(scope.vm().make_type_error(&format!(
            "'{trap_name}' on proxy: accessor/data kind mismatch for non-configurable property"
        )));
    }
    if !t_is_acc {
        let tdv = scope.get(h_td);
        let t_writable = desc_prop_bool(scope.vm(), tdv, "writable");
        if !t_writable {
            let dv = scope.get(h_d);
            if desc_has_prop(scope.vm(), dv, "writable")
                && desc_prop_bool(scope.vm(), dv, "writable")
            {
                return Err(scope.vm().make_type_error(&format!(
                    "'{trap_name}' on proxy: incompatible writable descriptor for non-configurable property"
                )));
            }
            let dv = scope.get(h_d);
            if desc_has_prop(scope.vm(), dv, "value") {
                let a_val = scope.vm().roots.atoms.intern("value");
                let d_val = get_prop_by_atom(scope.vm(), dv, a_val);
                let tdv = scope.get(h_td);
                let t_val = get_prop_by_atom(scope.vm(), tdv, a_val);
                if !same_value(scope.vm_ref(), d_val, t_val) {
                    return Err(scope.vm().make_type_error(&format!(
                        "'{trap_name}' on proxy: incompatible value for non-writable non-configurable property"
                    )));
                }
            }
        }
    } else {
        let dv = scope.get(h_d);
        if desc_has_prop(scope.vm(), dv, "get") {
            let a_get = scope.vm().roots.atoms.intern("get");
            let d_get = get_prop_by_atom(scope.vm(), dv, a_get);
            let tdv = scope.get(h_td);
            let t_get = get_prop_by_atom(scope.vm(), tdv, a_get);
            if !same_value(scope.vm_ref(), d_get, t_get) {
                return Err(scope.vm().make_type_error(&format!(
                    "'{trap_name}' on proxy: incompatible getter for non-configurable accessor"
                )));
            }
        }
        let dv = scope.get(h_d);
        if desc_has_prop(scope.vm(), dv, "set") {
            let a_set = scope.vm().roots.atoms.intern("set");
            let d_set = get_prop_by_atom(scope.vm(), dv, a_set);
            let tdv = scope.get(h_td);
            let t_set = get_prop_by_atom(scope.vm(), tdv, a_set);
            if !same_value(scope.vm_ref(), d_set, t_set) {
                return Err(scope.vm().make_type_error(&format!(
                    "'{trap_name}' on proxy: incompatible setter for non-configurable accessor"
                )));
            }
        }
    }
    Ok(())
}

/// ES2024 §10.5.6 `[[DefineOwnProperty]](P, Desc)`
pub fn proxy_define_property(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    key: Value,
    desc: Value,
) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_desc = scope.root(desc);
    let atom = crate::es2024_wave2::to_property_key_atom(scope.vm(), key)?;
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_key = scope.root(key_v);
    let hv = scope.get(h_h);
    let Some(trap) = get_trap(scope.vm(), hv, "defineProperty")? else {
        let tv = scope.get(h_t);
        let kv = scope.get(h_key);
        let dv = scope.get(h_desc);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_define_property(scope.vm(), tv.as_ptr().unwrap(), kv, dv);
        }
        return Ok(crate::descriptor::builtin_define_property(scope.vm(), tv, kv, dv).is_ok());
    };
    let h_trap = scope.root(trap);
    let tr = scope.get(h_trap);
    let hv = scope.get(h_h);
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let dv = scope.get(h_desc);
    let res = scope.vm().call_value(tr, hv, &[tv, kv, dv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let tv = scope.get(h_t);
    let kv = scope.get(h_key);
    let td = target_get_own_desc(scope.vm(), tv, kv)?;
    let h_td = scope.root(td);
    let tv = scope.get(h_t);
    let extensible = target_is_extensible(scope.vm(), tv)?;
    let dv = scope.get(h_desc);
    let setting_non_config = desc_has_prop(scope.vm(), dv, "configurable")
        && !desc_prop_bool(scope.vm(), dv, "configurable");
    let td = scope.get(h_td);
    if td.is_undefined() {
        if !extensible {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for adding property to non-extensible target",
            ));
        }
        if setting_non_config {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining non-configurable property that does not exist on target",
            ));
        }
    } else {
        let t_config = desc_prop_bool(scope.vm(), td, "configurable");
        if setting_non_config && t_config {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining non-configurable property that is configurable on target",
            ));
        }
        if !t_config {
            let dv = scope.get(h_desc);
            let td = scope.get(h_td);
            check_non_config_desc_compatible(scope.vm(), dv, td, "defineProperty")?;
            // ES2024 §10.5.6 step 16.c: non-configurable writable target cannot be redefined
            // with `writable: false` unless `configurable: false` was also explicitly requested.
            let dv = scope.get(h_desc);
            let td = scope.get(h_td);
            let t_is_acc =
                desc_has_prop(scope.vm(), td, "get") || desc_has_prop(scope.vm(), td, "set");
            if !setting_non_config
                && !t_is_acc
                && desc_prop_bool(scope.vm(), td, "writable")
                && desc_has_prop(scope.vm(), dv, "writable")
                && !desc_prop_bool(scope.vm(), dv, "writable")
            {
                return Err(scope.vm().make_type_error(
                    "'defineProperty' on proxy: trap returned truish for setting non-writable on non-configurable writable target property",
                ));
            }
        }
    }
    Ok(true)
}


#[path = "proxy_reflect.rs"]
mod proxy_reflect;
pub use proxy_reflect::{
    builtin_proxy_ctor, builtin_proxy_revocable, builtin_reflect, prop_key_to_atom,
    proxy_get_own_prop_desc, proxy_keys_values_entries_within, proxy_own_keys,
    proxy_own_keys_within,
};

#[cfg(test)]
mod host_proxy_and_external_native_tests {
    use super::*;
    use crate::host::{
        NativeProxyHooks, alloc_external_native_fn, register_external_native,
    };
    use crate::{InterruptHandle, VmConfig};
    use ibex_compile::{CompileOptions, compile_source};
    use std::cell::RefCell;

    struct ProxyState {
        last_receiver_was_proxy: bool,
        reads: usize,
        writes: usize,
        reject_write: bool,
        values: std::collections::HashMap<u32, f64>,
        abort_on_call: Option<InterruptHandle>,
        deadline_on_call: bool,
        native_calls: usize,
    }

    fn test_hook_get(
        vm: &mut Vm,
        proxy_ptr: HeapPtr32,
        atom: u32,
        receiver: Value,
    ) -> Result<Value, Value> {
        let mut scope = vm.root_scope();
        let h_proxy = scope.root(Value::from_object(proxy_ptr));
        let h_recv = scope.root(receiver);
        let state_ptr = scope.vm_ref().host_ext.fast_ctx as *const RefCell<ProxyState>;
        let stored = {
            let mut st = unsafe { (*state_ptr).borrow_mut() };
            st.reads += 1;
            st.last_receiver_was_proxy =
                scope.get(h_recv) == Value::from_object(scope.get_ptr(h_proxy));
            st.values.get(&atom).copied()
        };
        // Allocate a string inside the hook to stress GC rooting across calls.
        let s = scope
            .vm()
            .alloc_str("hook_alloc")
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        if atom == scope.vm_ref().roots.atoms.lookup("allocStr").unwrap_or(u32::MAX) {
            return Ok(Value::from_string(s));
        }
        Ok(stored.map_or(Value::UNDEFINED, Value::from_f64))
    }

    fn test_hook_set(
        vm: &mut Vm,
        proxy_ptr: HeapPtr32,
        atom: u32,
        val: Value,
        receiver: Value,
    ) -> Result<bool, Value> {
        let mut scope = vm.root_scope();
        let h_proxy = scope.root(Value::from_object(proxy_ptr));
        let h_val = scope.root(val);
        let h_recv = scope.root(receiver);
        // Allocate inside hook to verify GC safety under gc_stress.
        let _ = scope.vm().alloc_str("set_alloc");
        let val_live = scope.get(h_val);
        let state_ptr = scope.vm_ref().host_ext.fast_ctx as *const RefCell<ProxyState>;
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.writes += 1;
        st.last_receiver_was_proxy =
            scope.get(h_recv) == Value::from_object(scope.get_ptr(h_proxy));
        if st.reject_write {
            return Ok(false);
        }
        if let Some(n) = val_live.as_f64() {
            st.values.insert(atom, n);
        }
        Ok(true)
    }

    fn test_external_native(
        vm: &mut Vm,
        _this: Value,
        args: &[Value],
        op_id: u16,
    ) -> Result<Value, Value> {
        let state_ptr = vm.host_ext.fast_ctx as *const RefCell<ProxyState>;
        let (abort_handle, expire_deadline) = {
            let mut st = unsafe { (*state_ptr).borrow_mut() };
            st.native_calls += 1;
            (st.abort_on_call.clone(), st.deadline_on_call)
        };
        if let Some(h) = abort_handle {
            h.request_abort();
        }
        if expire_deadline {
            vm.set_deadline(Some(
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            ));
        }
        if op_id == 1 {
            // Allocate on the heap with both primitive and object/string arguments.
            let mut scope = vm.root_scope();
            let h_args = scope.root_slice(args);
            let s = scope
                .vm()
                .alloc_str("ext_ok")
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let n = scope.slice_len(h_args);
            if n == 0 {
                return Ok(Value::from_string(s));
            }
            let a0 = scope.slice_get(h_args, 0);
            if a0.is_number() {
                return Ok(Value::from_f64(a0.as_f64_unchecked() + 10.0));
            }
            return Ok(a0);
        }
        Ok(Value::from_f64(
            args.first().and_then(|v| v.as_f64()).unwrap_or(0.0) * 2.0,
        ))
    }

    fn new_vm(gc_stress: bool) -> Vm {
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm
    }

    fn install_host_proxy(vm: &mut Vm, name: &str) -> HeapPtr32 {
        let ibc = compile_source(
            &format!(
                "globalThis.{name} = new Proxy({{}}, {{ get() {{ return 999; }}, set() {{ return true; }} }});"
            ),
            &CompileOptions::default(),
        )
        .expect("compile proxy");
        vm.run_module(ibc).expect("create proxy");
        let a = vm.roots.atoms.intern(name);
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        let pv = crate::object::get_prop_by_atom(vm, g, a);
        let ptr = pv.as_ptr().unwrap();
        mark_proxy_host(vm, ptr);
        ptr
    }

    #[test]
    fn host_proxy_hooks_handle_named_computed_symbol_length_proto_strict_sloppy_and_gc_stress() {
        for gc_stress in [false, true] {
            let mut vm = new_vm(gc_stress);
            let state = Box::new(RefCell::new(ProxyState {
                last_receiver_was_proxy: false,
                reads: 0,
                writes: 0,
                reject_write: false,
                values: std::collections::HashMap::new(),
                abort_on_call: None,
                deadline_on_call: false,
                native_calls: 0,
            }));
            vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
            vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
                get: test_hook_get,
                set: test_hook_set,
            });

            install_host_proxy(&mut vm, "hp");

            // Named, computed string, symbol, length, allocating hook, and prototype-chain receiver.
            let ibc = compile_source(
                r#"
                const k = "dyn";
                const sym = Symbol("s");
                hp.foo = 11;
                hp[k] = 22;
                hp[sym] = 33;
                hp.length = 44;
                const directOk = hp.foo === 11 && hp[k] === 22 && hp[sym] === 33
                    && hp.length === 44 && hp.allocStr === "hook_alloc";
                const child = Object.create(hp);
                const protoGet = child.foo;
                globalThis.__out = (directOk && protoGet === 11) ? 1 : 0;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile");
            vm.run_module(ibc).expect("run");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            let a_out = vm.roots.atoms.intern("__out");
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_out).as_f64(), Some(1.0));
            assert!(!state.borrow().last_receiver_was_proxy, "prototype-chain read must pass child receiver");

            // Strict vs sloppy falsish set, with consistent TypeError message.
            state.borrow_mut().reject_write = true;
            let strict_ibc = compile_source(
                r#"
                let m1 = "", m2 = "";
                try { hp.x = 1; } catch (e) { m1 = e.message; }
                try { hp["x"] = 1; } catch (e) { m2 = e.message; }
                globalThis.__strictOk = (m1 === "'set' on proxy: trap returned falsish" && m1 === m2) ? 1 : 0;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile strict");
            vm.run_module(strict_ibc).expect("run strict");
            let a_strict = vm.roots.atoms.intern("__strictOk");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_strict).as_f64(), Some(1.0));

            let sloppy_ibc = compile_source(
                "hp.x = 1; hp[\"x\"] = 2; hp[Symbol(\"s\")] = 3; 99;",
                &CompileOptions {
                    is_script: true,
                    shared_script_realm: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile sloppy");
            assert_eq!(vm.run_module(sloppy_ibc).expect("run sloppy").as_f64(), Some(99.0));

            // Flagged proxy with hooks cleared falls back to JS handler traps.
            vm.host_ext.native_proxy_hooks = None;
            let fb_ibc = compile_source("globalThis.__fb = hp.foo;", &CompileOptions::default())
                .expect("compile fb");
            vm.run_module(fb_ibc).expect("run fb");
            let a_fb = vm.roots.atoms.intern("__fb");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_fb).as_f64(), Some(999.0));

            // Revoked flagged proxy must throw TypeError even with hooks installed.
            vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
                get: test_hook_get,
                set: test_hook_set,
            });
            let rev_setup = compile_source(
                "globalThis.__rev = Proxy.revocable({}, {});",
                &CompileOptions::default(),
            )
            .expect("compile rev");
            vm.run_module(rev_setup).expect("run rev");
            let a_rev = vm.roots.atoms.intern("__rev");
            let a_proxy = vm.roots.atoms.intern("proxy");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            let rev_obj = crate::object::get_prop_by_atom(&mut vm, g, a_rev);
            let rev_proxy = crate::object::get_prop_by_atom(&mut vm, rev_obj, a_proxy);
            mark_proxy_host(&mut vm, rev_proxy.as_ptr().unwrap());
            let reads_before = state.borrow().reads;
            let rev_test = compile_source(
                r#"
                __rev.revoke();
                let threw = false;
                try { void __rev.proxy.foo; } catch (e) { threw = e instanceof TypeError; }
                globalThis.__revOk = threw ? 1 : 0;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile rev test");
            vm.run_module(rev_test).expect("run rev test");
            let a_rev_ok = vm.roots.atoms.intern("__revOk");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_rev_ok).as_f64(), Some(1.0));
            assert_eq!(state.borrow().reads, reads_before, "revoked proxy must never reach native hook");

            // save_snapshot must reject heaps containing a FLAG_PROXY_HOST proxy.
            let snap_err = vm.save_snapshot().expect_err("snapshot should reject host proxy");
            assert!(
                format!("{snap_err:?}").contains("host-hooked Proxy"),
                "unexpected snapshot error: {snap_err:?}"
            );
        }
    }

    #[test]
    fn external_native_fast_path_respects_gc_stress_deadline_and_interrupt_abort() {
        for gc_stress in [false, true] {
            let mut vm = new_vm(gc_stress);
            let state = Box::new(RefCell::new(ProxyState {
                last_receiver_was_proxy: false,
                reads: 0,
                writes: 0,
                reject_write: false,
                values: std::collections::HashMap::new(),
                abort_on_call: None,
                deadline_on_call: false,
                native_calls: 0,
            }));
            vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
            let mod_id = register_external_native(&mut vm, test_external_native);
            let f0 = alloc_external_native_fn(&mut vm, "extMul", mod_id, 0).expect("f0");
            let r_f0 = vm.push_root(Value::from_object(f0));
            let f1 = alloc_external_native_fn(&mut vm, "extAlloc", mod_id, 1).expect("f1");
            let r_f1 = vm.push_root(Value::from_object(f1));
            let a0 = vm.roots.atoms.intern("extMul");
            let a1 = vm.roots.atoms.intern("extAlloc");
            let g = vm.roots.intrinsics.global_obj;
            let v0 = vm.root_at(r_f0);
            crate::object::put_own_prop_unchecked(&mut vm, g, a0, v0).unwrap();
            let g = vm.roots.intrinsics.global_obj;
            let v1 = vm.root_at(r_f1);
            crate::object::put_own_prop_unchecked(&mut vm, g, a1, v1).unwrap();
            vm.pop_roots(r_f0);

            // Primitive and object/string arguments under gc_stress.
            let ibc = compile_source(
                r#"
                const a = extMul(21);
                const b = extAlloc(5);
                const obj = { k: 7 };
                const c = extAlloc(obj);
                const d = extAlloc();
                globalThis.__extOk = (a === 42 && b === 15 && c === obj && d === "ext_ok") ? 1 : 0;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile");
            vm.run_module(ibc).expect("run");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            let a_ok = vm.roots.atoms.intern("__extOk");
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_ok).as_f64(), Some(1.0));

            // Interrupt abort triggered during an external native stops the loop immediately.
            let handle = InterruptHandle::new();
            vm.set_interrupt_handle(Some(handle.clone()));
            state.borrow_mut().abort_on_call = Some(handle.clone());
            state.borrow_mut().native_calls = 0;
            let loop_ibc = compile_source(
                "for (let i = 0; i < 100; i++) extMul(i);",
                &CompileOptions::default(),
            )
            .expect("compile loop");
            let err = vm.run_module(loop_ibc.clone()).expect_err("abort must stop loop");
            assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
            assert_eq!(state.borrow().native_calls, 1, "loop must stop right after aborting call");

            // Deadline triggered during an external native stops the loop immediately.
            handle.clear();
            vm.set_interrupt_handle(None);
            state.borrow_mut().abort_on_call = None;
            state.borrow_mut().deadline_on_call = true;
            state.borrow_mut().native_calls = 0;
            let err2 = vm.run_module(loop_ibc).expect_err("deadline must stop loop");
            assert!(matches!(err2, crate::VmError::BudgetExceeded), "got {err2:?}");
            assert_eq!(state.borrow().native_calls, 1, "loop must stop right after deadline expiry");
        }
    }
}
