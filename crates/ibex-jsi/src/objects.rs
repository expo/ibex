use crate::error::{IBEX_JSI_OK, IbexJsiError, IbexJsiValue, set_js_error, set_native_error};
use crate::handles::{
    CppOwnerGuard, FallbackNativeState, IbexJsiHandle, IbexJsiRuntime, NativeBufferRecord,
};
use crate::host_bridge::IbexJsiDestroyFn;
use crate::values::atom_to_js_value;
use ibex_heap::{
    ArrayBufferCell, ArrayCell, CellHeader, CellKind, FLAG_AB_RESIZABLE, FLAG_AB_SHARED,
    FLAG_HOST_ARENA, ObjectCell, TypedArrayCell, TypedArrayKind,
};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::array::{
    alloc_array_filled_undefined, array_get, array_has, array_len, array_push_slice, array_set,
};
use ibex_vm::builtins::{BuiltinId, call_builtin};
use ibex_vm::object::{alloc_object_with_proto, get_prop_result, js_strict_eq, put_prop_with_ic};
use ibex_vm::object_es2024::{es2024_instanceof, has_prop_result};
use ibex_vm::proxy::{is_callable, is_proxy};
use ibex_vm::{Vm, typed_array as ta};
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;

/// Wrapped inside `Vm::attach_host_data` for plain `CellKind::Object` native states.
pub struct NativeStateBox {
    pub guard: RefCell<CppOwnerGuard>,
}

fn cell_kind(vm: &Vm, val: Value) -> Option<CellKind> {
    let p = val.as_ptr().filter(|_| val.is_object())?;
    unsafe { (*vm.heap.ptr_to_raw(p).cast::<CellHeader>()).kind() }
}

fn array_buffer_cell(vm: &Vm, val: Value) -> Option<&ArrayBufferCell> {
    let p = val.as_ptr().filter(|_| val.is_object())?;
    let raw = vm.heap.ptr_to_raw(p);
    if unsafe { (*raw.cast::<CellHeader>()).kind() } != Some(CellKind::ArrayBuffer) {
        return None;
    }
    Some(unsafe { &*raw.cast::<ArrayBufferCell>() })
}

fn typed_array_cell(vm: &Vm, val: Value) -> Option<&TypedArrayCell> {
    let p = val.as_ptr().filter(|_| val.is_object())?;
    let raw = vm.heap.ptr_to_raw(p);
    if unsafe { (*raw.cast::<CellHeader>()).kind() } != Some(CellKind::TypedArray) {
        return None;
    }
    Some(unsafe { &*raw.cast::<TypedArrayCell>() })
}

#[inline]
fn reflect_get(vm: &mut Vm, obj: Value, key: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let atom = ibex_vm::to_property_key_atom(scope.vm(), key)?;
    let o_live = scope.get(h_obj);
    get_prop_result(scope.vm(), o_live, atom, None)
}

#[inline]
fn reflect_has(vm: &mut Vm, obj: Value, key: Value) -> Result<bool, Value> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let atom = ibex_vm::to_property_key_atom(scope.vm(), key)?;
    let o_live = scope.get(h_obj);
    has_prop_result(scope.vm(), o_live, atom)
}

#[inline]
fn reflect_set(vm: &mut Vm, obj: Value, key: Value, val: Value) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let h_val = scope.root(val);
    let atom = ibex_vm::to_property_key_atom(scope.vm(), key)?;
    let o_live = scope.get(h_obj);
    let v_live = scope.get(h_val);
    put_prop_with_ic(scope.vm(), o_live, atom, v_live, None)
}

fn reflect_delete(vm: &mut Vm, obj: Value, key: Value) -> Result<(), Value> {
    let ok = call_builtin(
        vm,
        BuiltinId::ReflectDelete,
        Value::UNDEFINED,
        &[obj, key],
        0,
    )?;
    if ok == Value::TRUE {
        Ok(())
    } else {
        Err(vm.make_type_error("Failed to delete property"))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_create(
    rt: *mut IbexJsiRuntime,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_create") };
    }
    let rt = unsafe { &*rt };
    if rt.sink.has_pending() {
        rt.drain_released_handles();
    }
    let vm = rt.vm_mut();
    let proto = vm.roots.intrinsics.object_proto;
    match alloc_object_with_proto(vm, proto, 4) {
        Ok(ptr) => {
            unsafe { *out = rt.pin_value(Value::from_object(ptr)) };
            IBEX_JSI_OK
        }
        Err(_) => {
            if rt.try_reclaim_before_oom() {
                let vm = rt.vm_mut();
                let proto = vm.roots.intrinsics.object_proto;
                if let Ok(ptr) = alloc_object_with_proto(vm, proto, 4) {
                    unsafe { *out = rt.pin_value(Value::from_object(ptr)) };
                    return IBEX_JSI_OK;
                }
            }
            unsafe { set_native_error(err, "Out of memory allocating object") }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_create_with_proto(
    rt: *mut IbexJsiRuntime,
    proto: IbexJsiValue,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_create_with_proto") };
    }
    let rt = unsafe { &*rt };
    if rt.sink.has_pending() {
        rt.drain_released_handles();
    }
    let proto_val = rt.unbox_value(proto);
    let proto_ptr = if proto_val.is_null() {
        HeapPtr32::NULL
    } else if proto_val.is_object() {
        proto_val.as_ptr().unwrap()
    } else {
        let js_err = rt
            .vm_mut()
            .make_type_error("Object prototype may only be an Object or null");
        return unsafe { set_js_error(rt, err, js_err) };
    };
    match alloc_object_with_proto(rt.vm_mut(), proto_ptr, 4) {
        Ok(ptr) => {
            unsafe { *out = rt.pin_value(Value::from_object(ptr)) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating object") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_set_proto(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    proto: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let proto_val = rt.unbox_value(proto);
    match call_builtin(
        rt.vm_mut(),
        BuiltinId::ObjectSetProto,
        Value::UNDEFINED,
        &[obj_val, proto_val],
        0,
    ) {
        Ok(_) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_proto(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_get_proto") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    match call_builtin(
        rt.vm_mut(),
        BuiltinId::ObjectGetProto,
        Value::UNDEFINED,
        &[obj_val],
        0,
    ) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_prop(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiHandle,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_get_prop") };
    }
    let rt = unsafe { &*rt };
    let (Some(obj_val), Some(key_val)) = (rt.read_handle(obj), rt.read_handle(key)) else {
        return unsafe { set_native_error(err, "Invalid handle in object_get_prop") };
    };
    match reflect_get(rt.vm_mut(), obj_val, key_val) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_prop_val(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiValue,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_get_prop_val") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let key_val = rt.unbox_value(key);
    match reflect_get(rt.vm_mut(), obj_val, key_val) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_has_prop(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiHandle,
    out: *mut bool,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_has_prop") };
    }
    let rt = unsafe { &*rt };
    let (Some(obj_val), Some(key_val)) = (rt.read_handle(obj), rt.read_handle(key)) else {
        return unsafe { set_native_error(err, "Invalid handle in object_has_prop") };
    };
    match reflect_has(rt.vm_mut(), obj_val, key_val) {
        Ok(has) => {
            unsafe { *out = has };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_has_prop_val(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiValue,
    out: *mut bool,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to object_has_prop_val") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let key_val = rt.unbox_value(key);
    match reflect_has(rt.vm_mut(), obj_val, key_val) {
        Ok(has) => {
            unsafe { *out = has };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_set_prop(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiHandle,
    val: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let (Some(obj_val), Some(key_val)) = (rt.read_handle(obj), rt.read_handle(key)) else {
        return unsafe { set_native_error(err, "Invalid handle in object_set_prop") };
    };
    let value = rt.unbox_value(val);
    match reflect_set(rt.vm_mut(), obj_val, key_val, value) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_set_prop_val(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiValue,
    val: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let key_val = rt.unbox_value(key);
    let value = rt.unbox_value(val);
    match reflect_set(rt.vm_mut(), obj_val, key_val, value) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_delete_prop(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let (Some(obj_val), Some(key_val)) = (rt.read_handle(obj), rt.read_handle(key)) else {
        return unsafe { set_native_error(err, "Invalid handle in object_delete_prop") };
    };
    match reflect_delete(rt.vm_mut(), obj_val, key_val) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_delete_prop_val(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    key: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let key_val = rt.unbox_value(key);
    match reflect_delete(rt.vm_mut(), obj_val, key_val) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_prop_atom(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    encoded_atom: u32,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || encoded_atom == 0 {
        return unsafe { set_native_error(err, "Invalid argument to object_get_prop_atom") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid handle in object_get_prop_atom") };
    };
    match get_prop_result(rt.vm_mut(), obj_val, encoded_atom - 1, None) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_has_prop_atom(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    encoded_atom: u32,
    out: *mut bool,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || encoded_atom == 0 {
        return unsafe { set_native_error(err, "Invalid argument to object_has_prop_atom") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid handle in object_has_prop_atom") };
    };
    match has_prop_result(rt.vm_mut(), obj_val, encoded_atom - 1) {
        Ok(has) => {
            unsafe { *out = has };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_set_prop_atom(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    encoded_atom: u32,
    val: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || encoded_atom == 0 {
        return unsafe { set_native_error(err, "Invalid argument to object_set_prop_atom") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid handle in object_set_prop_atom") };
    };
    let value = rt.unbox_value(val);
    match put_prop_with_ic(rt.vm_mut(), obj_val, encoded_atom - 1, value, None) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_delete_prop_atom(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    encoded_atom: u32,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || encoded_atom == 0 {
        return unsafe { set_native_error(err, "Invalid argument to object_delete_prop_atom") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid handle in object_delete_prop_atom") };
    };
    let key_val = match atom_to_js_value(rt.vm_mut(), encoded_atom - 1) {
        Ok(v) => v,
        Err(msg) => return unsafe { set_native_error(err, &msg) },
    };
    let Some(obj_live) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid handle in object_delete_prop_atom") };
    };
    let _ = obj_val;
    match reflect_delete(rt.vm_mut(), obj_live, key_val) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_get_property_names(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to get_property_names") };
    }
    let rt = unsafe { &*rt };
    let Some(obj_val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    match call_builtin(
        rt.vm_mut(),
        BuiltinId::ForInKeys,
        Value::UNDEFINED,
        &[obj_val],
        0,
    ) {
        Ok(arr) => {
            unsafe { *out = rt.pin_value(arr) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_array(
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
    call_builtin(
        rt.vm_mut(),
        BuiltinId::ArrayIsArray,
        Value::UNDEFINED,
        &[val],
        0,
    )
    .is_ok_and(|v| v == Value::TRUE)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_array_buffer(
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
    array_buffer_cell(rt.vm_ref(), val).is_some_and(|ab| (ab.header.flags() & FLAG_AB_SHARED) == 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_typed_array(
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
    typed_array_cell(rt.vm_ref(), val).is_some()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_uint8_array(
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
    typed_array_cell(rt.vm_ref(), val)
        .is_some_and(|ta| ta.header.aux() == TypedArrayKind::Uint8 as u16)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_object_is_function(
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
    is_callable(rt.vm_ref(), val)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_strict_equals(
    rt: *const IbexJsiRuntime,
    a: IbexJsiHandle,
    b: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let (Some(va), Some(vb)) = (rt.read_handle(a), rt.read_handle(b)) else {
        return false;
    };
    js_strict_eq(rt.vm_ref(), va, vb)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_instance_of(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    ctor: IbexJsiHandle,
    out: *mut bool,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to instance_of") };
    }
    let rt = unsafe { &*rt };
    let (Some(lhs), Some(rhs)) = (rt.read_handle(obj), rt.read_handle(ctor)) else {
        return unsafe { set_native_error(err, "Invalid handle in instance_of") };
    };
    match es2024_instanceof(rt.vm_mut(), lhs, rhs) {
        Ok(res) => {
            unsafe { *out = res };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_set_external_memory_pressure(
    _rt: *mut IbexJsiRuntime,
    _obj: IbexJsiHandle,
    _amount: usize,
) {
    // Advisory hint; Ibex tracks external backing buffers via Heap::charge_aux.
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_weak_create(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to weak_create") };
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    match rt.vm_mut().alloc_weak_ref(val) {
        Ok(weak) => {
            unsafe { *out = rt.pin_value(weak) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating WeakRef") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_weak_lock(
    rt: *mut IbexJsiRuntime,
    weak: IbexJsiHandle,
) -> IbexJsiValue {
    if rt.is_null() {
        return IbexJsiValue::UNDEFINED;
    }
    let rt = unsafe { &*rt };
    let Some(w_val) = rt.read_handle(weak) else {
        return IbexJsiValue::UNDEFINED;
    };
    match rt.vm_ref().deref_weak_ref(w_val) {
        Some(target) => rt.box_value(target),
        None => IbexJsiValue::UNDEFINED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_has(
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
    let vm = rt.vm_ref();
    if is_proxy(vm, val) {
        return false;
    }
    if vm.host_data::<NativeStateBox>(val).is_some() {
        return true;
    }
    let list = rt.fallback_native_states.borrow();
    list.iter().any(|entry| {
        vm.read_host_root(&entry.weak)
            .and_then(|w| vm.deref_weak_ref(w))
            .is_some_and(|t| t == val)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_get(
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
    let vm = rt.vm_ref();
    if is_proxy(vm, val) {
        return ptr::null_mut();
    }
    if let Some((slot, _)) = vm.host_data::<NativeStateBox>(val) {
        return slot.guard.borrow().ptr;
    }
    let list = rt.fallback_native_states.borrow();
    for entry in list.iter() {
        if vm
            .read_host_root(&entry.weak)
            .and_then(|w| vm.deref_weak_ref(w))
            .is_some_and(|t| t == val)
        {
            return entry.guard.ptr;
        }
    }
    ptr::null_mut()
}

/// @ref LLP 0038#2-c-abi-ownership-rules -- caller retains `state_ptr` ownership on any error
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_set(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    state_ptr: *mut c_void,
    destroy_fn: Option<IbexJsiDestroyFn>,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let Some(val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let vm = rt.vm_ref();
    if is_proxy(vm, val) {
        let js_err = rt
            .vm_mut()
            .make_type_error("Cannot set native state on a Proxy or HostObject");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    if let Some(ptr) = val.as_ptr().filter(|_| val.is_object()) {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if hdr.is_frozen_cell() {
            let js_err = rt
                .vm_mut()
                .make_type_error("Cannot set native state on a frozen object");
            return unsafe { set_js_error(rt, err, js_err) };
        }
    }
    if cell_kind(vm, val) == Some(CellKind::Object) {
        if let Some((slot, _)) = vm.host_data::<NativeStateBox>(val) {
            slot.guard.borrow_mut().replace(state_ptr, destroy_fn);
            return IBEX_JSI_OK;
        }
        // Pass a disarmed guard into `attach_host_data` and arm it only after attachment
        // succeeds, so any error path leaves `state_ptr` owned by the caller (no double-free).
        let empty = NativeStateBox {
            guard: RefCell::new(CppOwnerGuard::new(ptr::null_mut(), None)),
        };
        let relocated = match rt.vm_mut().attach_host_data(val, empty, Value::UNDEFINED) {
            Ok(v) => v,
            Err(e) => return unsafe { set_native_error(err, &e.to_string()) },
        };
        if let Some((slot, _)) = rt.vm_ref().host_data::<NativeStateBox>(relocated) {
            slot.guard.borrow_mut().replace(state_ptr, destroy_fn);
            return IBEX_JSI_OK;
        }
        return unsafe { set_native_error(err, "Failed to install NativeState") };
    }
    // Non-plain objects (Function, Array, TypedArray, ArrayBuffer, etc.): track via WeakRef.
    {
        let mut list = rt.fallback_native_states.borrow_mut();
        for entry in list.iter_mut() {
            if vm
                .read_host_root(&entry.weak)
                .and_then(|w| vm.deref_weak_ref(w))
                .is_some_and(|t| t == val)
            {
                entry.guard.replace(state_ptr, destroy_fn);
                return IBEX_JSI_OK;
            }
        }
    }
    let Ok(weak_val) = rt.vm_mut().alloc_weak_ref(val) else {
        return unsafe {
            set_native_error(err, "Out of memory allocating WeakRef for NativeState")
        };
    };
    let weak_root = rt.pin_root_sync(weak_val);
    rt.fallback_native_states
        .borrow_mut()
        .push(FallbackNativeState {
            weak: weak_root,
            guard: CppOwnerGuard::new(state_ptr, destroy_fn),
        });
    rt.on_weak_resource_added();
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_create(
    rt: *mut IbexJsiRuntime,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to array_create") };
    }
    let rt = unsafe { &*rt };
    let Ok(arr) = alloc_array_filled_undefined(rt.vm_mut(), len) else {
        return unsafe { set_native_error(err, "Out of memory allocating Array") };
    };
    unsafe { *out = rt.pin_value(Value::from_object(arr)) };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_size(
    rt: *mut IbexJsiRuntime,
    arr: IbexJsiHandle,
    out: *mut usize,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to array_size") };
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(arr) else {
        return unsafe { set_native_error(err, "Invalid array handle") };
    };
    if cell_kind(rt.vm_ref(), val) == Some(CellKind::Array) {
        unsafe { *out = array_len(rt.vm_ref(), val.as_ptr().unwrap()) };
        return IBEX_JSI_OK;
    }
    let len_str = match rt.vm_mut().alloc_ascii(b"length") {
        Ok(p) => Value::from_string(p),
        Err(_) => return unsafe { set_native_error(err, "Out of memory") },
    };
    // Reload `arr` after `alloc_ascii`, which may trigger a minor GC under stress.
    let Some(val) = rt.read_handle(arr) else {
        return unsafe { set_native_error(err, "Invalid array handle") };
    };
    match reflect_get(rt.vm_mut(), val, len_str) {
        Ok(v) => {
            let n = v.as_f64().unwrap_or(0.0);
            unsafe { *out = if n > 0.0 { n as usize } else { 0 } };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_get(
    rt: *mut IbexJsiRuntime,
    arr: IbexJsiHandle,
    idx: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to array_get") };
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(arr) else {
        return unsafe { set_native_error(err, "Invalid array handle") };
    };
    {
        let vm = rt.vm_ref();
        if let Some(ptr) = val.as_ptr().filter(|_| val.is_object()) {
            let raw = vm.heap.ptr_to_raw(ptr);
            let hdr = unsafe { *raw.cast::<CellHeader>() };
            if hdr.kind() == Some(CellKind::Array) {
                let cell = unsafe { &*raw.cast::<ArrayCell>() };
                if cell.props.is_null() && array_has(vm, ptr, idx) {
                    let elem = array_get(vm, ptr, idx);
                    unsafe { *out = rt.box_value(elem) };
                    return IBEX_JSI_OK;
                }
            }
        }
    }
    match reflect_get(rt.vm_mut(), val, Value::from_f64(idx as f64)) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

/// Returns `true` iff `ptr` is a plain mutable `ArrayCell` that can bypass full ES property
/// lookup: not frozen, no auxiliary `props` object (so extensible, writable `length`, and no
/// per-index non-writable/accessor descriptors), and optionally an unmodified standard prototype
/// chain (needed when adding new indices).
#[inline]
fn is_fast_mutable_array(vm: &Vm, ptr: HeapPtr32, check_proto_chain: bool) -> bool {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *raw.cast::<CellHeader>() };
    if hdr.kind() != Some(CellKind::Array) || hdr.is_frozen_cell() {
        return false;
    }
    let cell = unsafe { &*raw.cast::<ArrayCell>() };
    if !cell.props.is_null() {
        return false;
    }
    if check_proto_chain {
        let ap = vm.roots.intrinsics.array_proto;
        let op = vm.roots.intrinsics.object_proto;
        if cell.proto != ap {
            return false;
        }
        let ap_obj = unsafe { &*(vm.heap.ptr_to_raw(ap) as *const ObjectCell) };
        if ap_obj.proto != op || vm.shapes.has_accessor(ap_obj.header.extra) {
            return false;
        }
        let op_obj = unsafe { &*(vm.heap.ptr_to_raw(op) as *const ObjectCell) };
        if !op_obj.proto.is_null() || vm.shapes.has_accessor(op_obj.header.extra) {
            return false;
        }
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_set(
    rt: *mut IbexJsiRuntime,
    arr: IbexJsiHandle,
    idx: usize,
    val: IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    let Some(arr_val) = rt.read_handle(arr) else {
        return unsafe { set_native_error(err, "Invalid array handle") };
    };
    let elem = rt.unbox_value(val);
    if let Some(ptr) = arr_val.as_ptr().filter(|_| arr_val.is_object()) {
        let vm = rt.vm_ref();
        if idx < u32::MAX as usize && is_fast_mutable_array(vm, ptr, false) {
            let cur_len = array_len(vm, ptr);
            let adding = idx >= cur_len || !array_has(vm, ptr, idx);
            if idx <= cur_len && (!adding || is_fast_mutable_array(vm, ptr, true)) {
                return match array_set(rt.vm_mut(), ptr, idx, elem) {
                    Ok(()) => IBEX_JSI_OK,
                    Err(_) => unsafe { set_native_error(err, "Out of memory in array_set") },
                };
            }
        }
    }
    match reflect_set(rt.vm_mut(), arr_val, Value::from_f64(idx as f64), elem) {
        Ok(()) => IBEX_JSI_OK,
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_push(
    rt: *mut IbexJsiRuntime,
    arr: IbexJsiHandle,
    elems: *const IbexJsiValue,
    count: usize,
    out_len: *mut usize,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_len.is_null() || (elems.is_null() && count != 0) {
        return unsafe { set_native_error(err, "Invalid argument to array_push") };
    }
    let rt = unsafe { &*rt };
    let Some(arr_val) = rt.read_handle(arr) else {
        return unsafe { set_native_error(err, "Invalid array handle") };
    };
    let slice = if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(elems, count) }
    };
    if let Some(ptr) = arr_val.as_ptr().filter(|_| arr_val.is_object()) {
        let vm = rt.vm_ref();
        if is_fast_mutable_array(vm, ptr, true)
            && (array_len(vm, ptr) as u64).saturating_add(count as u64) <= u32::MAX as u64
        {
            let new_len = if count <= 64 {
                let mut stack_vals = [Value::UNDEFINED; 64];
                for (dst, &c_val) in stack_vals.iter_mut().zip(slice.iter()) {
                    *dst = rt.unbox_value(c_val);
                }
                array_push_slice(rt.vm_mut(), ptr, &stack_vals[..count])
            } else {
                let mut heap_vals = Vec::with_capacity(count);
                for &c_val in slice {
                    heap_vals.push(rt.unbox_value(c_val));
                }
                array_push_slice(rt.vm_mut(), ptr, &heap_vals)
            };
            return match new_len {
                Ok(len) => {
                    unsafe { *out_len = len };
                    IBEX_JSI_OK
                }
                Err(_) => unsafe { set_native_error(err, "Out of memory pushing to Array") },
            };
        }
    }
    // Frozen, sealed, non-extensible, non-writable length, custom prototype, or Proxy Array:
    // delegate to ES `Array.prototype.push` so every integrity invariant throws `TypeError`.
    let res = if count <= 64 {
        let mut stack_vals = [Value::UNDEFINED; 64];
        for (dst, &c_val) in stack_vals.iter_mut().zip(slice.iter()) {
            *dst = rt.unbox_value(c_val);
        }
        call_builtin(
            rt.vm_mut(),
            BuiltinId::ArrayPush,
            arr_val,
            &stack_vals[..count],
            0,
        )
    } else {
        let mut heap_vals = Vec::with_capacity(count);
        for &c_val in slice {
            heap_vals.push(rt.unbox_value(c_val));
        }
        call_builtin(rt.vm_mut(), BuiltinId::ArrayPush, arr_val, &heap_vals, 0)
    };
    match res {
        Ok(v) => {
            let n = v.as_f64().unwrap_or(0.0);
            unsafe { *out_len = if n > 0.0 { n as usize } else { 0 } };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

fn create_mutable_array_buffer_raw(
    rt: &IbexJsiRuntime,
    data: *mut u8,
    size: usize,
    owner_ptr: *mut c_void,
    destroy_fn: Option<IbexJsiDestroyFn>,
    err: *mut IbexJsiError,
) -> Result<Value, u32> {
    if size > u32::MAX as usize || (data.is_null() && size != 0) {
        return Err(unsafe { set_native_error(err, "Invalid argument to create_mutable ArrayBuffer") });
    }
    rt.drain_released_handles();
    if data.is_null() {
        let Ok(ab_ptr) = ta::alloc_array_buffer(rt.vm_mut(), 0) else {
            return Err(unsafe { set_native_error(err, "Out of memory allocating ArrayBuffer") });
        };
        let vm = rt.vm_mut();
        let saved = vm.push_root(Value::from_object(ab_ptr));
        let ab_live = vm.root_at(saved);
        let Ok(weak_val) = vm.alloc_weak_ref(ab_live) else {
            vm.pop_roots(saved);
            return Err(unsafe { set_native_error(err, "Out of memory tracking ArrayBuffer") });
        };
        let weak_root = rt.pin_root_sync(weak_val);
        rt.native_buffers.borrow_mut().push(NativeBufferRecord {
            ext_id: u32::MAX,
            weak_ab: Some(weak_root),
            token: std::sync::Weak::new(),
            guard: CppOwnerGuard::new(owner_ptr, destroy_fn),
        });
        rt.on_weak_resource_added();
        let live_val = rt.vm_ref().root_at(saved);
        rt.vm_mut().pop_roots(saved);
        return Ok(live_val);
    }
    let Ok((ab_ptr, token)) = (unsafe { ta::alloc_native_array_buffer(rt.vm_mut(), data, size) })
    else {
        return Err(unsafe {
            set_native_error(err, "Out of memory allocating external ArrayBuffer")
        });
    };
    let ext_id = unsafe {
        (*(rt.vm_ref().heap.ptr_to_raw(ab_ptr) as *const ArrayBufferCell)).ext_id
    };
    rt.sweep_dead_native_buffers_if_gc();
    rt.native_buffers.borrow_mut().push(NativeBufferRecord {
        ext_id,
        weak_ab: None,
        token,
        guard: CppOwnerGuard::new(owner_ptr, destroy_fn),
    });
    Ok(Value::from_object(ab_ptr))
}

/// @ref LLP 0038#2-c-abi-ownership-rules -- caller retains `owner_ptr` ownership on any error
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_buffer_create_mutable(
    rt: *mut IbexJsiRuntime,
    data: *mut u8,
    size: usize,
    owner_ptr: *mut c_void,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to create_mutable ArrayBuffer") };
    }
    let rt = unsafe { &*rt };
    match create_mutable_array_buffer_raw(rt, data, size, owner_ptr, destroy_fn, err) {
        Ok(ab_val) => {
            unsafe { *out = rt.pin_value(ab_val) };
            IBEX_JSI_OK
        }
        Err(st) => st,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_array_buffer_create_mutable_raw(
    rt: *mut IbexJsiRuntime,
    data: *mut u8,
    size: usize,
    owner_ptr: *mut c_void,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_raw.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to create_mutable ArrayBuffer") };
    }
    let rt = unsafe { &*rt };
    match create_mutable_array_buffer_raw(rt, data, size, owner_ptr, destroy_fn, err) {
        Ok(ab_val) => {
            unsafe { *out_raw = ab_val.raw() };
            IBEX_JSI_OK
        }
        Err(st) => st,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_buffer_size(
    rt: *const IbexJsiRuntime,
    ab: IbexJsiHandle,
) -> usize {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ab) else {
        return 0;
    };
    let vm = rt.vm_ref();
    let Some(cell) = array_buffer_cell(vm, val) else {
        return 0;
    };
    if cell.ept_handle != 0 && !vm.heap.ept.is_buffer_attached(cell.ept_handle) {
        return 0;
    }
    cell.header.extra as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_buffer_data(
    rt: *const IbexJsiRuntime,
    ab: IbexJsiHandle,
) -> *mut u8 {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ab) else {
        return ptr::null_mut();
    };
    let vm = rt.vm_ref();
    let Some(cell) = array_buffer_cell(vm, val) else {
        return ptr::null_mut();
    };
    if cell.header.flags() & (FLAG_AB_RESIZABLE | FLAG_AB_SHARED | FLAG_HOST_ARENA) != 0 {
        return ptr::null_mut();
    }
    if cell.ept_handle == 0 {
        return ptr::null_mut();
    }
    match vm.heap.ept.resolve_buffer_rw(cell.ept_handle) {
        Some((base, _)) => base,
        None => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_buffer_detached(
    rt: *const IbexJsiRuntime,
    ab: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return true;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ab) else {
        return true;
    };
    let vm = rt.vm_ref();
    let Some(cell) = array_buffer_cell(vm, val) else {
        return true;
    };
    if cell.ept_handle == 0 && cell.header.extra == 0 {
        return false;
    }
    !vm.heap.ept.is_buffer_attached(cell.ept_handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_array_buffer_get_mutable_owner(
    rt: *const IbexJsiRuntime,
    ab: IbexJsiHandle,
) -> *mut c_void {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ab) else {
        return ptr::null_mut();
    };
    let vm = rt.vm_ref();
    if unsafe { ibex_jsi_array_buffer_detached(rt, ab) } {
        return ptr::null_mut();
    }
    let Some(ab_cell) = array_buffer_cell(vm, val) else {
        return ptr::null_mut();
    };
    let ab_ext_id = ab_cell.ext_id;
    let ab_has_ext = ab_cell.ept_handle != 0;
    let list = rt.native_buffers.borrow();
    for rec in list.iter() {
        let matched = match &rec.weak_ab {
            None => ab_has_ext && rec.ext_id == ab_ext_id && rec.token.strong_count() > 0,
            Some(weak_root) => vm
                .read_host_root(weak_root)
                .and_then(|w| vm.deref_weak_ref(w))
                .is_some_and(|t| t == val),
        };
        if matched {
            return rec.guard.ptr;
        }
    }
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_typed_array_buffer(
    rt: *mut IbexJsiRuntime,
    ta_handle: IbexJsiHandle,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to typed_array_buffer") };
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ta_handle) else {
        return unsafe { set_native_error(err, "Invalid TypedArray handle") };
    };
    let Some(cell) = typed_array_cell(rt.vm_ref(), val) else {
        return unsafe { set_native_error(err, "Object is not a TypedArray") };
    };
    if cell.buffer.is_null() {
        return unsafe { set_native_error(err, "TypedArray has no backing ArrayBuffer") };
    }
    let buf_val = Value::from_object(cell.buffer);
    unsafe { *out = rt.pin_value(buf_val) };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_typed_array_byte_offset(
    rt: *const IbexJsiRuntime,
    ta_handle: IbexJsiHandle,
) -> usize {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ta_handle) else {
        return 0;
    };
    let vm = rt.vm_ref();
    let Some(cell) = typed_array_cell(vm, val) else {
        return 0;
    };
    if ta::is_typed_array_detached(vm, cell) {
        0
    } else {
        cell.byte_offset as usize
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_typed_array_byte_length(
    rt: *const IbexJsiRuntime,
    ta_handle: IbexJsiHandle,
) -> usize {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ta_handle) else {
        return 0;
    };
    let vm = rt.vm_ref();
    let Some(cell) = typed_array_cell(vm, val) else {
        return 0;
    };
    ta::typed_array_effective_byte_len(vm, cell)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_typed_array_length(
    rt: *const IbexJsiRuntime,
    ta_handle: IbexJsiHandle,
) -> usize {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(ta_handle) else {
        return 0;
    };
    let vm = rt.vm_ref();
    let Some(cell) = typed_array_cell(vm, val) else {
        return 0;
    };
    ta::typed_array_effective_len(vm, cell)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_uint8_array_create(
    rt: *mut IbexJsiRuntime,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to uint8_array_create") };
    }
    let rt = unsafe { &*rt };
    match ta::alloc_typed_array(rt.vm_mut(), TypedArrayKind::Uint8, len) {
        Ok(ptr) => {
            unsafe { *out = rt.pin_value(Value::from_object(ptr)) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating Uint8Array") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_uint8_array_create_from_buffer(
    rt: *mut IbexJsiRuntime,
    ab: IbexJsiHandle,
    offset: usize,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe {
            set_native_error(err, "Invalid argument to uint8_array_create_from_buffer")
        };
    }
    let rt = unsafe { &*rt };
    let Some(ab_val) = rt.read_handle(ab) else {
        return unsafe { set_native_error(err, "Invalid ArrayBuffer handle") };
    };
    let vm = rt.vm_ref();
    let Some(ab_cell) = array_buffer_cell(vm, ab_val) else {
        return unsafe { set_native_error(err, "Handle is not an ArrayBuffer") };
    };
    let total = ab_cell.header.extra as usize;
    if offset.checked_add(len).is_none_or(|end| end > total) {
        let js_err = rt
            .vm_mut()
            .make_range_error("Invalid Uint8Array offset/length for ArrayBuffer");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    let ab_ptr = ab_val.as_ptr().unwrap();
    match ta::alloc_typed_array_view(rt.vm_mut(), TypedArrayKind::Uint8, ab_ptr, offset, len) {
        Ok(ptr) => {
            unsafe { *out = rt.pin_value(Value::from_object(ptr)) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating Uint8Array view") },
    }
}
