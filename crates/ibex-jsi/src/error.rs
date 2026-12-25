use crate::handles::{IbexJsiHandle, IbexJsiRuntime};
use ibex_value::Value;
use ibex_vm::{Vm, VmError};
use std::ffi::c_char;
use std::ptr;

pub const IBEX_JSI_UNDEFINED: u32 = 0;
pub const IBEX_JSI_NULL: u32 = 1;
pub const IBEX_JSI_BOOL: u32 = 2;
pub const IBEX_JSI_NUMBER: u32 = 3;
pub const IBEX_JSI_SYMBOL: u32 = 4;
pub const IBEX_JSI_BIGINT: u32 = 5;
pub const IBEX_JSI_STRING: u32 = 6;
pub const IBEX_JSI_OBJECT: u32 = 7;
pub const IBEX_JSI_GLOBAL: u32 = 8;
pub const IBEX_JSI_RAW_VALUE: u32 = 9;
pub const IBEX_JSI_BORROWED_FLAG: u32 = 0x100;

pub const IBEX_JSI_OK: u32 = 0;
pub const IBEX_JSI_ERR_JS: u32 = 1;
pub const IBEX_JSI_ERR_NATIVE: u32 = 2;

#[repr(C)]
#[derive(Copy, Clone)]
pub union IbexJsiValueData {
    pub boolean: bool,
    pub number: f64,
    pub handle: IbexJsiHandle,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IbexJsiValue {
    pub kind: u32,
    pub _pad: u32,
    pub data: IbexJsiValueData,
}

impl IbexJsiValue {
    pub const UNDEFINED: Self = Self {
        kind: IBEX_JSI_UNDEFINED,
        _pad: 0,
        data: IbexJsiValueData { handle: 0 },
    };

    pub const NULL: Self = Self {
        kind: IBEX_JSI_NULL,
        _pad: 0,
        data: IbexJsiValueData { handle: 0 },
    };

    pub fn from_bool(b: bool) -> Self {
        Self {
            kind: IBEX_JSI_BOOL,
            _pad: 0,
            data: IbexJsiValueData { boolean: b },
        }
    }

    pub fn from_number(n: f64) -> Self {
        Self {
            kind: IBEX_JSI_NUMBER,
            _pad: 0,
            data: IbexJsiValueData { number: n },
        }
    }

    pub fn from_handle(kind: u32, handle: IbexJsiHandle) -> Self {
        Self {
            kind,
            _pad: 0,
            data: IbexJsiValueData { handle },
        }
    }
}

#[repr(C)]
pub struct IbexJsiError {
    pub status: u32,
    pub _pad: u32,
    pub js_error: IbexJsiValue,
    pub message: *mut c_char,
    pub message_len: usize,
}

impl IbexJsiError {
    pub const EMPTY: Self = Self {
        status: IBEX_JSI_OK,
        _pad: 0,
        js_error: IbexJsiValue::UNDEFINED,
        message: ptr::null_mut(),
        message_len: 0,
    };
}

#[repr(C)]
pub struct IbexJsiBytes {
    pub data: *mut u8,
    pub len: usize,
}

impl IbexJsiBytes {
    pub const EMPTY: Self = Self {
        data: ptr::null_mut(),
        len: 0,
    };

    pub fn from_vec(v: Vec<u8>) -> Self {
        let len = v.len();
        let boxed = v.into_boxed_slice();
        let data = Box::into_raw(boxed) as *mut u8;
        Self { data, len }
    }
}

#[repr(C)]
pub struct IbexJsiUtf16 {
    pub data: *mut u16,
    pub len: usize,
}

impl IbexJsiUtf16 {
    pub const EMPTY: Self = Self {
        data: ptr::null_mut(),
        len: 0,
    };

    pub fn from_vec(v: Vec<u16>) -> Self {
        let len = v.len();
        let boxed = v.into_boxed_slice();
        let data = Box::into_raw(boxed) as *mut u16;
        Self { data, len }
    }
}

pub fn alloc_c_message(msg: &str) -> (*mut c_char, usize) {
    let mut bytes = Vec::with_capacity(msg.len() + 1);
    bytes.extend_from_slice(msg.as_bytes());
    bytes.push(0);
    let len = msg.len();
    let ptr = Box::into_raw(bytes.into_boxed_slice()) as *mut c_char;
    (ptr, len)
}

pub unsafe fn free_c_message(ptr: *mut c_char, len: usize) {
    if !ptr.is_null() {
        let slice = ptr::slice_from_raw_parts_mut(ptr.cast::<u8>(), len + 1);
        drop(unsafe { Box::from_raw(slice) });
    }
}

pub fn clear_vm_exception(vm: &mut Vm) {
    if vm.state.status == ibex_vm::abi::DISPATCH_THROW {
        vm.state.status = ibex_vm::abi::DISPATCH_OK;
    }
    vm.state.exception = Value::UNDEFINED;
    vm.roots.pending_exception = Value::UNDEFINED;
    vm.clear_diagnostics();
}

pub unsafe fn set_native_error(err: *mut IbexJsiError, msg: &str) -> u32 {
    if !err.is_null() {
        unsafe { ibex_jsi_error_free(err) };
        let (ptr, len) = alloc_c_message(msg);
        unsafe {
            (*err).status = IBEX_JSI_ERR_NATIVE;
            (*err).js_error = IbexJsiValue::UNDEFINED;
            (*err).message = ptr;
            (*err).message_len = len;
        }
    }
    IBEX_JSI_ERR_NATIVE
}

pub unsafe fn set_js_error(rt: &IbexJsiRuntime, err: *mut IbexJsiError, val: Value) -> u32 {
    let c_val = rt.box_value(val);
    let vm = rt.vm_mut();
    clear_vm_exception(vm);
    if !err.is_null() {
        unsafe { ibex_jsi_error_free(err) };
        unsafe {
            (*err).status = IBEX_JSI_ERR_JS;
            (*err).js_error = c_val;
            (*err).message = ptr::null_mut();
            (*err).message_len = 0;
        }
    }
    IBEX_JSI_ERR_JS
}

pub unsafe fn set_vm_error(rt: &IbexJsiRuntime, err: *mut IbexJsiError, vm_err: VmError) -> u32 {
    match vm_err {
        VmError::Thrown(msg) => {
            let exc = {
                let vm = rt.vm_mut();
                let exc = vm.roots.pending_exception;
                let has_exc = !exc.is_undefined()
                    || vm.state.status == ibex_vm::abi::DISPATCH_THROW
                    || !vm.state.exception.is_undefined();
                let thrown = if !exc.is_undefined() {
                    exc
                } else if !vm.state.exception.is_undefined() {
                    vm.state.exception
                } else if has_exc {
                    Value::UNDEFINED
                } else {
                    vm.make_error_with_proto(vm.roots.intrinsics.error_proto, "Error", &msg)
                };
                clear_vm_exception(vm);
                thrown
            };
            unsafe { set_js_error(rt, err, exc) }
        }
        other => {
            let vm = rt.vm_mut();
            clear_vm_exception(vm);
            unsafe { set_native_error(err, &other.to_string()) }
        }
    }
}

/// Convert a C++ callback error (from HostFunction or HostObject trap) back into a VM `Err(Value)`.
pub fn take_callback_error(rt: &IbexJsiRuntime, err: &mut IbexJsiError, context: &str) -> Value {
    match err.status {
        IBEX_JSI_ERR_JS => {
            let val = rt.unbox_value(err.js_error);
            if err.js_error.kind >= IBEX_JSI_SYMBOL {
                let handle = unsafe { err.js_error.data.handle };
                if handle != 0 {
                    rt.release_handle_immediate(handle);
                }
            }
            err.js_error = IbexJsiValue::UNDEFINED;
            err.status = IBEX_JSI_OK;
            val
        }
        IBEX_JSI_ERR_NATIVE => {
            let msg = if !err.message.is_null() {
                let bytes = unsafe {
                    std::slice::from_raw_parts(err.message.cast::<u8>(), err.message_len)
                };
                String::from_utf8_lossy(bytes).into_owned()
            } else {
                format!("Exception in {context}")
            };
            unsafe { free_c_message(err.message, err.message_len) };
            err.message = ptr::null_mut();
            err.message_len = 0;
            err.status = IBEX_JSI_OK;
            let vm = rt.vm_mut();
            vm.make_error_with_proto(vm.roots.intrinsics.error_proto, "Error", &msg)
        }
        _ => {
            let vm = rt.vm_mut();
            vm.make_error_with_proto(
                vm.roots.intrinsics.error_proto,
                "Error",
                &format!("Exception in {context}"),
            )
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_error_set_native(
    err: *mut IbexJsiError,
    msg: *const c_char,
    len: usize,
) {
    if err.is_null() {
        return;
    }
    let text = if msg.is_null() || len == 0 {
        ""
    } else {
        let slice = unsafe { std::slice::from_raw_parts(msg.cast::<u8>(), len) };
        std::str::from_utf8(slice).unwrap_or("Native error")
    };
    let owned;
    let text_ref = if !msg.is_null() && len > 0 {
        let slice = unsafe { std::slice::from_raw_parts(msg.cast::<u8>(), len) };
        owned = String::from_utf8_lossy(slice);
        owned.as_ref()
    } else {
        text
    };
    unsafe { set_native_error(err, text_ref) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_error_set_js(err: *mut IbexJsiError, js_err: IbexJsiValue) {
    if err.is_null() {
        return;
    }
    unsafe { ibex_jsi_error_free(err) };
    unsafe {
        (*err).status = IBEX_JSI_ERR_JS;
        (*err).js_error = js_err;
        (*err).message = ptr::null_mut();
        (*err).message_len = 0;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_error_free(err: *mut IbexJsiError) {
    if err.is_null() || unsafe { (*err).status == IBEX_JSI_OK } {
        return;
    }
    unsafe {
        free_c_message((*err).message, (*err).message_len);
        (*err).message = ptr::null_mut();
        (*err).message_len = 0;
        (*err).status = IBEX_JSI_OK;
        (*err).js_error = IbexJsiValue::UNDEFINED;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bytes_free(bytes: IbexJsiBytes) {
    if !bytes.data.is_null() {
        let slice = ptr::slice_from_raw_parts_mut(bytes.data, bytes.len);
        drop(unsafe { Box::from_raw(slice) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_utf16_free(buf: IbexJsiUtf16) {
    if !buf.data.is_null() {
        let slice = ptr::slice_from_raw_parts_mut(buf.data, buf.len);
        drop(unsafe { Box::from_raw(slice) });
    }
}
