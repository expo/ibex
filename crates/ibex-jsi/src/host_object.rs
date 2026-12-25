//! JSI HostObject bridge: Proxy-backed HostObject creation, fast direct `NativeProxyHooks`
//! get/set dispatch, and ES Proxy trap dispatch.

use crate::error::{
    IBEX_JSI_BOOL, IBEX_JSI_NULL, IBEX_JSI_NUMBER, IBEX_JSI_OK, IBEX_JSI_RAW_VALUE,
    IBEX_JSI_UNDEFINED, IbexJsiError, IbexJsiValue, set_js_error, set_native_error,
    take_callback_error,
};
use crate::handles::{
    CB_MAX_DEPTH, CB_SLOTS_PER_FRAME, CppOwnerGuard, IbexJsiHandle, IbexJsiRuntime,
};
use crate::host_bridge::{
    HostObjectSlot, IbexJsiDestroyFn, IbexJsiHostObjGetFn, IbexJsiHostObjKeysFn,
    IbexJsiHostObjSetFn, box_immediate_value, release_c_value_if_handle,
};
use crate::values::atom_to_js_value;
use ibex_heap::{CellHeader, CellKind, ElementsKind, FLAG_PROXY_HOST, ObjectCell, ProxyCell};
use ibex_value::{HeapPtr32, SmallValue, Value};
use ibex_vm::Vm;
use ibex_vm::array::{alloc_array, array_push};
use ibex_vm::host::{alloc_external_native_fn, register_external_native};
use ibex_vm::object::{alloc_object_with_proto, js_strict_eq, put_own_prop_unchecked};
use ibex_vm::proxy::{alloc_proxy, is_proxy, mark_proxy_host};
use std::ffi::c_void;
use std::ptr;

#[inline(always)]
fn read_host_obj_slot_from_target(vm: &Vm, target_ptr: HeapPtr32) -> Option<usize> {
    let raw = vm.heap.ptr_to_raw(target_ptr);
    let hdr = unsafe { *raw.cast::<CellHeader>() };
    if hdr.kind() != Some(CellKind::Object) || hdr.aux() < 1 {
        return None;
    }
    let sv = unsafe { *(raw.add(std::mem::size_of::<ObjectCell>()) as *const SmallValue) };
    let idx = sv.as_smi()?;
    usize::try_from(idx).ok()
}

#[inline(always)]
pub(crate) fn read_host_obj_slot_id(vm: &Vm, proxy_ptr: HeapPtr32) -> Option<usize> {
    let proxy = unsafe { &*(vm.heap.ptr_to_raw(proxy_ptr) as *const ProxyCell) };
    if proxy.header.kind() != Some(CellKind::Proxy)
        || (proxy.header.meta & FLAG_PROXY_HOST) == 0
        || proxy.header.extra != 0
        || proxy.target.is_null()
    {
        return None;
    }
    read_host_obj_slot_from_target(vm, proxy.target)
}

/// Direct `Vm::host_ext.native_proxy_hooks.get` entry point for `FLAG_PROXY_HOST` proxies.
pub fn fast_host_object_get(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    _receiver: Value,
) -> Result<Value, Value> {
    let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
        return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
    };
    if rt.check_native_stack(vm) {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    let Some(slot_id) = read_host_obj_slot_id(vm, proxy_ptr) else {
        return Err(vm.make_type_error("Invalid HostObject proxy"));
    };
    let (get_fn, user_data) = {
        let slots = unsafe { &*rt.host_obj_slots.get() };
        let Some(slot) = slots.get(slot_id).and_then(|s| s.as_ref()) else {
            return Err(vm.make_type_error("HostObject slot is no longer valid"));
        };
        (slot.get_fn, slot.guard.ptr)
    };
    let encoded_atom = atom.wrapping_add(1);
    rt.with_active_vm(vm, || {
        let mut out_val = IbexJsiValue::UNDEFINED;
        let mut out_err_uninit = std::mem::MaybeUninit::<IbexJsiError>::uninit();
        let out_err_ptr = out_err_uninit.as_mut_ptr();
        unsafe { (*out_err_ptr).status = IBEX_JSI_OK };
        unsafe { get_fn(user_data, 0, encoded_atom, &mut out_val, out_err_ptr) };
        if unsafe { (*out_err_ptr).status } != IBEX_JSI_OK {
            release_c_value_if_handle(rt, out_val);
            let out_err = unsafe { &mut *out_err_ptr };
            return Err(take_callback_error(rt, out_err, "HostObject::get"));
        }
        match out_val.kind {
            IBEX_JSI_NUMBER => Ok(Value::from_f64(unsafe { out_val.data.number })),
            IBEX_JSI_UNDEFINED => Ok(Value::UNDEFINED),
            IBEX_JSI_BOOL => Ok(Value::from_bool(unsafe { out_val.data.boolean })),
            IBEX_JSI_NULL => Ok(Value::NULL),
            IBEX_JSI_RAW_VALUE => Ok(Value(unsafe { out_val.data.handle })),
            _ => {
                let res = rt.unbox_value(out_val);
                release_c_value_if_handle(rt, out_val);
                Ok(res)
            }
        }
    })
}

/// Direct `Vm::host_ext.native_proxy_hooks.set` entry point for `FLAG_PROXY_HOST` proxies.
pub fn fast_host_object_set(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    val: Value,
    receiver: Value,
) -> Result<bool, Value> {
    if let Some(rt) = IbexJsiRuntime::from_vm_fast(vm)
        && rt.check_native_stack(vm)
    {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    // If this HostObject sits on `receiver`'s prototype chain (as React Native's
    // TurboModuleBinding does with `jsRepresentation.__proto__ = hostObject`),
    // setting a property on `receiver` must define an own property on `receiver`
    // rather than forwarding to `HostObject::set`.
    if receiver != Value::from_object(proxy_ptr) {
        let Some(recv_ptr) = receiver.as_ptr().filter(|_| receiver.is_object()) else {
            return Ok(false);
        };
        if !ibex_vm::descriptor::is_object_extensible(vm, recv_ptr) {
            return Ok(false);
        }
        let mut scope = vm.root_scope();
        let h_recv = scope.root(receiver);
        let h_val = scope.root(val);
        let prop = match atom_to_js_value(scope.vm(), atom) {
            Ok(v) => v,
            Err(_) => return Err(scope.vm().make_range_error("Out of memory")),
        };
        const FLAGS_CREATE_DATA_PROP: u8 = ibex_bc::spec::DEFINE_KIND_VALUE
            | ibex_bc::spec::DEFINE_ENUMERABLE
            | ibex_bc::spec::DEFINE_HAS_WRITABLE
            | ibex_bc::spec::DEFINE_WRITABLE;
        let recv_live = scope.get(h_recv);
        let val_live = scope.get(h_val);
        ibex_vm::compact_slow::define_own(
            scope.vm(),
            recv_live,
            prop,
            val_live,
            FLAGS_CREATE_DATA_PROP,
        )?;
        return Ok(true);
    }
    let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
        return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
    };
    let Some(slot_id) = read_host_obj_slot_id(vm, proxy_ptr) else {
        return Err(vm.make_type_error("Invalid HostObject proxy"));
    };
    let (set_fn, user_data) = {
        let slots = unsafe { &*rt.host_obj_slots.get() };
        let Some(slot) = slots.get(slot_id).and_then(|s| s.as_ref()) else {
            return Err(vm.make_type_error("HostObject slot is no longer valid"));
        };
        (slot.set_fn, slot.guard.ptr)
    };
    let encoded_atom = atom.wrapping_add(1);
    rt.with_active_vm(vm, || {
        let mut out_err_uninit = std::mem::MaybeUninit::<IbexJsiError>::uninit();
        let out_err_ptr = out_err_uninit.as_mut_ptr();
        unsafe { (*out_err_ptr).status = IBEX_JSI_OK };
        if let Some(c_val) = box_immediate_value(val) {
            unsafe { set_fn(user_data, 0, encoded_atom, c_val, out_err_ptr) };
        } else {
            let depth = rt.cb_depth.get();
            if depth < CB_MAX_DEPTH {
                rt.cb_depth.set(depth + 1);
                let slot_idx = depth * CB_SLOTS_PER_FRAME;
                let use_slab = !rt.cb_slab_base.get().is_null();
                let mut wrote = false;
                let c_val = if use_slab {
                    rt.box_borrowed_slab_value(val, slot_idx, &mut wrote)
                } else {
                    let cb_handles = unsafe { &*rt.cb_root_handles.get() };
                    rt.box_borrowed_value(val, cb_handles[slot_idx], &mut wrote)
                };
                unsafe { set_fn(user_data, 0, encoded_atom, c_val, out_err_ptr) };
                if wrote {
                    if use_slab {
                        rt.write_cb_slab_slot(slot_idx, Value::UNDEFINED);
                    } else {
                        let cb_handles = unsafe { &*rt.cb_root_handles.get() };
                        rt.write_borrowed_slot(cb_handles[slot_idx], Value::UNDEFINED);
                    }
                }
                rt.cb_depth.set(depth);
            } else {
                let c_val = rt.box_value(val);
                unsafe { set_fn(user_data, 0, encoded_atom, c_val, out_err_ptr) };
            }
        }
        if unsafe { (*out_err_ptr).status } != IBEX_JSI_OK {
            let out_err = unsafe { &mut *out_err_ptr };
            return Err(take_callback_error(rt, out_err, "HostObject::set"));
        }
        Ok(true)
    })
}

/// Direct `Vm::host_ext.native_proxy_hooks.has` entry point for `FLAG_PROXY_HOST` proxies.
///
/// Matches Hermes `HostObject` semantics: JSI `HostObject` has no `has` hook, so property
/// existence checks return `true` without invoking `HostObject::get`.
pub fn fast_host_object_has(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    _atom: u32,
) -> Result<bool, Value> {
    let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
        return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
    };
    let Some(slot_id) = read_host_obj_slot_id(vm, proxy_ptr) else {
        return Err(vm.make_type_error("Invalid HostObject proxy"));
    };
    let slots = unsafe { &*rt.host_obj_slots.get() };
    if slots.get(slot_id).and_then(|s| s.as_ref()).is_none() {
        return Err(vm.make_type_error("HostObject slot is no longer valid"));
    }
    Ok(true)
}

/// Direct `Vm::host_ext.native_proxy_hooks.own_prop_enumerable` entry point for `FLAG_PROXY_HOST`
/// proxies. Reports every key on a live `HostObject` as an own enumerable property without calling
/// `HostObject::get`.
pub fn fast_host_object_own_enumerable(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
) -> Result<Option<bool>, Value> {
    fast_host_object_has(vm, proxy_ptr, atom).map(Some)
}

unsafe extern "C" fn push_key_handle(ctx: *mut c_void, handle: IbexJsiHandle) {
    if !ctx.is_null() && handle != 0 {
        let list = unsafe { &mut *ctx.cast::<Vec<IbexJsiHandle>>() };
        list.push(handle);
    }
}

fn host_object_trap_dispatch(
    vm: &mut Vm,
    _this_val: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
        return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
    };
    if rt.check_native_stack(vm) {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    let target = args.first().copied().unwrap_or(Value::UNDEFINED);
    let (get_fn, set_fn, keys_fn, user_data) = {
        let Some(target_ptr) = target.as_ptr().filter(|_| target.is_object()) else {
            return Err(vm.make_type_error("Invalid HostObject target"));
        };
        let Some(slot_id) = read_host_obj_slot_from_target(vm, target_ptr) else {
            return Err(vm.make_type_error("Invalid HostObject target"));
        };
        let slots = unsafe { &*rt.host_obj_slots.get() };
        let Some(ho) = slots.get(slot_id).and_then(|s| s.as_ref()) else {
            return Err(vm.make_type_error("HostObject slot is no longer valid"));
        };
        (ho.get_fn, ho.set_fn, ho.keys_fn, ho.guard.ptr)
    };

    match op_id {
        // 0: get(target, prop, receiver)
        0 => {
            let prop = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let encoded_atom = prop_to_encoded_atom(vm, prop);
            rt.with_active_vm(vm, || {
                let prop_h = if encoded_atom == 0 {
                    rt.pin_value(prop)
                } else {
                    0
                };
                let mut out_val = IbexJsiValue::UNDEFINED;
                let mut out_err = IbexJsiError::EMPTY;
                // Ownership of `prop_h` (when non-zero) is transferred to `get_fn`.
                unsafe { get_fn(user_data, prop_h, encoded_atom, &mut out_val, &mut out_err) };
                if out_err.status != IBEX_JSI_OK {
                    release_c_value_if_handle(rt, out_val);
                    return Err(take_callback_error(rt, &mut out_err, "HostObject::get"));
                }
                if out_val.kind == IBEX_JSI_RAW_VALUE {
                    return Ok(Value(unsafe { out_val.data.handle }));
                }
                let res = rt.unbox_value(out_val);
                release_c_value_if_handle(rt, out_val);
                Ok(res)
            })
        }
        // 1: set(target, prop, val, receiver)
        1 => {
            let prop = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let val = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let receiver = args.get(3).copied().unwrap_or(Value::UNDEFINED);
            // If this HostObject sits on `receiver`'s prototype chain (as React Native's
            // TurboModuleBinding does with `jsRepresentation.__proto__ = hostObject`),
            // setting a property on `receiver` must define an own property on `receiver`
            // rather than forwarding to `HostObject::set`.
            let is_direct_receiver = target.as_ptr().is_some_and(|target_ptr| {
                receiver
                    .as_ptr()
                    .filter(|_| receiver.is_object() && is_proxy(vm, receiver))
                    .is_some_and(|p| unsafe {
                        (*(vm.heap.ptr_to_raw(p) as *const ProxyCell)).target == target_ptr
                    })
            });
            if !is_direct_receiver {
                let Some(recv_ptr) = receiver.as_ptr().filter(|_| receiver.is_object()) else {
                    return Ok(Value::FALSE);
                };
                if !ibex_vm::descriptor::is_object_extensible(vm, recv_ptr) {
                    return Ok(Value::FALSE);
                }
                const FLAGS_CREATE_DATA_PROP: u8 = ibex_bc::spec::DEFINE_KIND_VALUE
                    | ibex_bc::spec::DEFINE_ENUMERABLE
                    | ibex_bc::spec::DEFINE_HAS_WRITABLE
                    | ibex_bc::spec::DEFINE_WRITABLE;
                ibex_vm::compact_slow::define_own(vm, receiver, prop, val, FLAGS_CREATE_DATA_PROP)?;
                return Ok(Value::TRUE);
            }
            let encoded_atom = prop_to_encoded_atom(vm, prop);
            rt.with_active_vm(vm, || {
                let prop_h = if encoded_atom == 0 {
                    rt.pin_value(prop)
                } else {
                    0
                };
                let c_val = rt.box_value(val);
                let mut out_err = IbexJsiError::EMPTY;
                // Ownership of `prop_h` and `c_val` is transferred to `set_fn`.
                unsafe { set_fn(user_data, prop_h, encoded_atom, c_val, &mut out_err) };
                if out_err.status != IBEX_JSI_OK {
                    return Err(take_callback_error(rt, &mut out_err, "HostObject::set"));
                }
                Ok(Value::TRUE)
            })
        }
        // 2: ownKeys(target)
        2 => rt.with_active_vm(vm, || {
            let mut key_handles: Vec<IbexJsiHandle> = Vec::new();
            let mut out_err = IbexJsiError::EMPTY;
            unsafe {
                keys_fn(
                    user_data,
                    (&mut key_handles as *mut Vec<IbexJsiHandle>).cast(),
                    push_key_handle,
                    &mut out_err,
                );
            }
            if out_err.status != IBEX_JSI_OK {
                for h in key_handles {
                    rt.release_handle_immediate(h);
                }
                return Err(take_callback_error(
                    rt,
                    &mut out_err,
                    "HostObject::getPropertyNames",
                ));
            }
            // Deduplicate keys preserving order (required by ES Proxy ownKeys invariant & JSI HostObjectTest).
            let vm = rt.vm_mut();
            let Ok(arr_ptr) = alloc_array(vm, key_handles.len(), ElementsKind::PackedValues) else {
                for h in key_handles {
                    rt.release_handle_immediate(h);
                }
                return Err(rt.vm_mut().make_range_error("Out of memory"));
            };
            let arr_h = rt.pin_value(Value::from_object(arr_ptr));
            let mut unique_vals: Vec<IbexJsiHandle> = Vec::with_capacity(key_handles.len());
            for h in key_handles {
                let Some(val) = rt.read_handle(h) else {
                    rt.release_handle_immediate(h);
                    continue;
                };
                if !val.is_string() && !val.is_symbol() {
                    rt.release_handle_immediate(h);
                    continue;
                }
                let is_dup = {
                    let vm_r = rt.vm_ref();
                    unique_vals
                        .iter()
                        .filter_map(|&uh| rt.read_handle(uh))
                        .any(|u| js_strict_eq(vm_r, u, val))
                };
                if is_dup {
                    rt.release_handle_immediate(h);
                    continue;
                }
                unique_vals.push(h);
                let arr_live = rt.read_handle(arr_h).and_then(|v| v.as_ptr()).unwrap();
                let val_live = rt.read_handle(h).unwrap();
                if array_push(rt.vm_mut(), arr_live, val_live).is_err() {
                    for uh in unique_vals {
                        rt.release_handle_immediate(uh);
                    }
                    rt.release_handle_immediate(arr_h);
                    return Err(rt.vm_mut().make_range_error("Out of memory"));
                }
            }
            let arr_val = rt.read_handle(arr_h).unwrap_or(Value::UNDEFINED);
            for uh in unique_vals {
                rt.release_handle_immediate(uh);
            }
            rt.release_handle_immediate(arr_h);
            Ok(arr_val)
        }),
        // 3: getOwnPropertyDescriptor(target, prop)
        3 => {
            let prop = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let value = host_object_trap_dispatch(vm, Value::UNDEFINED, &[target, prop], 0)?;
            let mut scope = vm.root_scope();
            let h_val = scope.root(value);
            let op = scope.vm_ref().roots.intrinsics.object_proto;
            let Ok(desc) = alloc_object_with_proto(scope.vm(), op, 4) else {
                return Err(scope.vm().make_range_error("Out of memory"));
            };
            let h_desc = scope.root(Value::from_object(desc));
            for (k, v) in [
                ("value", scope.get(h_val)),
                ("writable", Value::TRUE),
                ("enumerable", Value::TRUE),
                ("configurable", Value::TRUE),
            ] {
                let atom = scope.vm().roots.atoms.intern(k);
                let p = scope.get_ptr(h_desc);
                if put_own_prop_unchecked(scope.vm(), p, atom, v).is_err() {
                    return Err(scope.vm().make_range_error("Out of memory"));
                }
            }
            Ok(scope.get(h_desc))
        }
        // 4: has(target, prop)
        // Match Hermes HostObject semantics without calling HostObject::get.
        4 => Ok(Value::TRUE),
        _ => Ok(Value::UNDEFINED),
    }
}

fn ensure_host_object_handler(rt: &IbexJsiRuntime) -> Result<Value, String> {
    if let Some(root) = rt.host_obj_handler.borrow().as_ref()
        && let Some(val) = rt.vm_ref().read_host_root(root)
    {
        return Ok(val);
    }
    let vm = rt.vm_mut();
    let mod_id = register_external_native(vm, host_object_trap_dispatch);
    let op = vm.roots.intrinsics.object_proto;
    let handler_ptr =
        alloc_object_with_proto(vm, op, 8).map_err(|_| "Out of memory allocating Proxy handler")?;
    let mut scope = vm.root_scope();
    let h_handler = scope.root(Value::from_object(handler_ptr));
    for (trap_name, trap_op) in [
        ("get", 0u16),
        ("set", 1u16),
        ("ownKeys", 2u16),
        ("getOwnPropertyDescriptor", 3u16),
        ("has", 4u16),
    ] {
        let fn_ptr = alloc_external_native_fn(scope.vm(), trap_name, mod_id, trap_op)
            .map_err(|_| "Out of memory allocating Proxy trap")?;
        let h_fn = scope.root(Value::from_object(fn_ptr));
        let atom = scope.vm().roots.atoms.intern(trap_name);
        let p = scope.get_ptr(h_handler);
        let fv = scope.get(h_fn);
        put_own_prop_unchecked(scope.vm(), p, atom, fv)
            .map_err(|_| "Out of memory installing Proxy trap")?;
    }
    let handler_val = scope.get(h_handler);
    drop(scope);
    let root = rt.pin_root_sync(handler_val);
    *rt.host_obj_handler.borrow_mut() = Some(root);
    Ok(handler_val)
}

fn prop_to_encoded_atom(vm: &mut Vm, prop: Value) -> u32 {
    if let Some(sid) = prop.as_symbol() {
        return vm.roots.atoms.intern_symbol(sid).wrapping_add(1);
    }
    if prop.is_string()
        && let Some(p) = prop.as_ptr()
    {
        let (raw, is_two_byte, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, p) };
        // Avoid colliding with internal `\0`-prefixed atoms.
        if (!is_two_byte && raw.first() == Some(&0))
            || (is_two_byte && raw.len() >= 2 && raw[0] == 0 && raw[1] == 0)
        {
            return 0;
        }
        let atom = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, p) };
        if vm.roots.atoms.sync_to_heap(&mut vm.heap).is_ok() {
            return atom.wrapping_add(1);
        }
    }
    0
}

/// @ref LLP 0038#2-c-abi-ownership-rules -- caller retains `user_data` ownership on any error
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_host_object_create(
    rt: *mut IbexJsiRuntime,
    user_data: *mut c_void,
    get_fn: Option<IbexJsiHostObjGetFn>,
    set_fn: Option<IbexJsiHostObjSetFn>,
    keys_fn: Option<IbexJsiHostObjKeysFn>,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || get_fn.is_none() || set_fn.is_none() || keys_fn.is_none() {
        return unsafe { set_native_error(err, "Invalid argument to host_object_create") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let handler_val = match ensure_host_object_handler(rt) {
        Ok(v) => v,
        Err(msg) => return unsafe { set_native_error(err, &msg) },
    };
    let handler_h = rt.pin_value(handler_val);

    let slot_id = {
        let mut free_list = rt.host_obj_free.borrow_mut();
        if let Some(id) = free_list.pop() {
            id as usize
        } else {
            let slots = unsafe { &mut *rt.host_obj_slots.get() };
            let id = slots.len();
            if id > (ibex_value::SMI_MAX as usize) {
                rt.release_handle_immediate(handler_h);
                return unsafe { set_native_error(err, "Too many live HostObjects") };
            }
            slots.push(None);
            id
        }
    };

    let ho_atom = {
        let cached = rt.host_obj_atom.get();
        if cached != 0 {
            cached
        } else {
            let a = rt.vm_mut().roots.atoms.intern_internal("\0@ibex_ho");
            rt.host_obj_atom.set(a);
            a
        }
    };
    let op = rt.vm_ref().roots.intrinsics.object_proto;
    let target_ptr = match alloc_object_with_proto(rt.vm_mut(), op, 2) {
        Ok(p) => p,
        Err(_) => {
            if rt.try_reclaim_before_oom() {
                let op2 = rt.vm_ref().roots.intrinsics.object_proto;
                match alloc_object_with_proto(rt.vm_mut(), op2, 2) {
                    Ok(p) => p,
                    Err(_) => {
                        rt.release_handle_immediate(handler_h);
                        rt.host_obj_free.borrow_mut().push(slot_id as u32);
                        return unsafe {
                            set_native_error(err, "Out of memory allocating HostObject target")
                        };
                    }
                }
            } else {
                rt.release_handle_immediate(handler_h);
                rt.host_obj_free.borrow_mut().push(slot_id as u32);
                return unsafe {
                    set_native_error(err, "Out of memory allocating HostObject target")
                };
            }
        }
    };
    let target_h = rt.pin_value(Value::from_object(target_ptr));
    if put_own_prop_unchecked(
        rt.vm_mut(),
        rt.read_handle(target_h).unwrap().as_ptr().unwrap(),
        ho_atom,
        Value::from_f64(slot_id as f64),
    )
    .is_err()
    {
        rt.release_handle_immediate(target_h);
        rt.release_handle_immediate(handler_h);
        rt.host_obj_free.borrow_mut().push(slot_id as u32);
        return unsafe { set_native_error(err, "Out of memory tagging HostObject target") };
    }
    let target_val = rt.read_handle(target_h).unwrap_or(Value::UNDEFINED);
    let handler_live = rt.read_handle(handler_h).unwrap_or(Value::UNDEFINED);
    let proxy_res = alloc_proxy(rt.vm_mut(), target_val, handler_live);
    rt.release_handle_immediate(target_h);
    rt.release_handle_immediate(handler_h);
    match proxy_res {
        Ok(proxy_ptr) => {
            mark_proxy_host(rt.vm_mut(), proxy_ptr);
            let proxy_val = Value::from_object(proxy_ptr);
            let proxy_h = rt.pin_value(proxy_val);
            let live_proxy = rt.read_handle(proxy_h).unwrap();
            let Ok(weak_val) = rt.vm_mut().alloc_weak_ref(live_proxy) else {
                rt.release_handle_immediate(proxy_h);
                rt.host_obj_free.borrow_mut().push(slot_id as u32);
                return unsafe { set_native_error(err, "Out of memory tracking HostObject") };
            };
            let weak_root = rt.pin_root_sync(weak_val);
            unsafe {
                (&mut *rt.host_obj_slots.get())[slot_id] = Some(HostObjectSlot {
                    get_fn: get_fn.unwrap(),
                    set_fn: set_fn.unwrap(),
                    keys_fn: keys_fn.unwrap(),
                    guard: CppOwnerGuard::new(user_data, destroy_fn),
                    weak: weak_root,
                    external_bytes: 0,
                });
            }
            rt.on_weak_resource_added();
            unsafe { *out = proxy_h };
            IBEX_JSI_OK
        }
        Err(js_err) => {
            rt.host_obj_free.borrow_mut().push(slot_id as u32);
            unsafe { set_js_error(rt, err, js_err) }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_host(
    rt: *const IbexJsiRuntime,
    obj: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(obj) else {
        return false;
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_object()) else {
        return false;
    };
    let Some(slot_id) = read_host_obj_slot_id(rt.vm_ref(), ptr) else {
        return false;
    };
    unsafe { &*rt.host_obj_slots.get() }
        .get(slot_id)
        .and_then(|s| s.as_ref())
        .is_some()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_host_data(
    rt: *const IbexJsiRuntime,
    obj: IbexJsiHandle,
) -> *mut c_void {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(obj) else {
        return ptr::null_mut();
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_object()) else {
        return ptr::null_mut();
    };
    let Some(slot_id) = read_host_obj_slot_id(rt.vm_ref(), ptr) else {
        return ptr::null_mut();
    };
    unsafe { &*rt.host_obj_slots.get() }
        .get(slot_id)
        .and_then(|s| s.as_ref())
        .map_or(ptr::null_mut(), |ho| ho.guard.ptr)
}
