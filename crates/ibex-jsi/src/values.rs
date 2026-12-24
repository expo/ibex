use crate::error::{
    IBEX_JSI_OK, IbexJsiBytes, IbexJsiError, IbexJsiUtf16, IbexJsiValue, set_js_error,
    set_native_error,
};
use crate::handles::{IbexJsiHandle, IbexJsiRuntime};
use ibex_heap::{BigIntCell, CellHeader, CellKind};
use ibex_value::Value;
use ibex_vm::bigint::{BigIntVal, alloc_bigint, bigint_to_string, read_bigint};
use ibex_vm::json::json_parse;
use ibex_vm::object::js_strict_eq;
use ibex_vm::string::{
    heap_string_to_rust, heap_string_to_utf16_units, is_all_ascii, string_parts,
};
use ibex_vm::{Vm, string_es2024};
use std::ffi::{c_char, c_void};

#[inline]
fn alloc_inline_bigint(vm: &mut Vm, i: i64) -> Result<Value, ()> {
    let ptr = vm
        .alloc_gc(core::mem::size_of::<BigIntCell>())
        .map_err(|_| ())?;
    unsafe {
        let cell = vm.heap.ptr_to_raw(ptr) as *mut BigIntCell;
        (*cell).header = CellHeader::new(CellKind::BigInt, 0, 0, 0);
        (*cell).inline_i64 = i;
        (*cell).ept_handle = 0;
        (*cell).ept_pad = 0;
    }
    Ok(Value::from_bigint(ptr))
}

pub(crate) fn atom_to_js_value(vm: &mut Vm, atom: u32) -> Result<Value, String> {
    if let Some(sid) = vm.roots.atoms.symbol_for_atom(atom) {
        return Ok(Value::from_symbol(sid));
    }
    if let Some(units) = vm.roots.atoms.get_utf16(atom) {
        let owned = units.to_vec();
        return string_es2024::alloc_utf16_units(vm, &owned)
            .map(Value::from_string)
            .map_err(|_| "Out of memory allocating UTF-16 string from atom".into());
    }
    let s = vm.roots.atoms.get_str(atom).to_owned();
    alloc_js_str_utf8(vm, s.as_bytes())
}

pub(crate) fn atom_to_utf8_string(vm: &Vm, atom: u32) -> String {
    if let Some(sid) = vm.roots.atoms.symbol_for_atom(atom) {
        return vm.symbols.description(sid).unwrap_or("").to_string();
    }
    vm.roots.atoms.get_str(atom).to_owned()
}

pub type IbexJsiStringDataCb =
    unsafe extern "C" fn(ctx: *mut c_void, ascii: bool, data: *const c_void, num: usize);

/// Single-pass validating UTF-8 -> LE UTF-16 encoder with 4x2-byte SWAR acceleration.
/// Returns `Some(utf16_unit_count)` if `bytes` is valid UTF-8, or `None` on invalid UTF-8.
///
/// # Safety
/// `dst` must be writable for at least `bytes.len()` `u16` units (`2 * bytes.len()` bytes).
#[inline]
unsafe fn try_encode_utf8_to_utf16_le(bytes: &[u8], dst: *mut u16) -> Option<usize> {
    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut i = 0usize;
    let mut n = 0usize;
    unsafe {
        while i < len {
            // Fast 4x2-byte SWAR run (8 UTF-8 bytes -> 4 LE UTF-16 units) for 2-byte scripts.
            while i + 8 <= len {
                let w = u64::from_le_bytes(*(ptr.add(i) as *const [u8; 8]));
                if (w & 0xC0E0_C0E0_C0E0_C0E0u64) != 0x80C0_80C0_80C0_80C0u64 {
                    break;
                }
                let lo = w & 0x001F_001F_001F_001Fu64;
                if (lo.wrapping_sub(0x0002_0002_0002_0002u64) & 0x0080_0080_0080_0080u64) != 0 {
                    break;
                }
                let out = (lo << 6) | ((w >> 8) & 0x003F_003F_003F_003Fu64);
                dst.add(n).cast::<[u8; 8]>().write_unaligned(out.to_le_bytes());
                i += 8;
                n += 4;
            }
            if i >= len {
                break;
            }
            let b0 = *ptr.add(i);
            if b0 < 0x80 {
                dst.add(n).write_unaligned((b0 as u16).to_le());
                i += 1;
                n += 1;
            } else if (0xC2..=0xDF).contains(&b0) {
                if i + 1 >= len {
                    return None;
                }
                let b1 = *ptr.add(i + 1);
                if (b1 & 0xC0) != 0x80 {
                    return None;
                }
                let unit = (((b0 & 0x1F) as u16) << 6) | ((b1 & 0x3F) as u16);
                dst.add(n).write_unaligned(unit.to_le());
                i += 2;
                n += 1;
            } else if (0xE0..=0xEF).contains(&b0) {
                if i + 2 >= len {
                    return None;
                }
                let b1 = *ptr.add(i + 1);
                let b2 = *ptr.add(i + 2);
                if ((b1 & 0xC0) != 0x80)
                    || ((b2 & 0xC0) != 0x80)
                    || (b0 == 0xE0 && b1 < 0xA0)
                    || (b0 == 0xED && b1 >= 0xA0)
                {
                    return None;
                }
                let unit = (((b0 & 0x0F) as u16) << 12)
                    | (((b1 & 0x3F) as u16) << 6)
                    | ((b2 & 0x3F) as u16);
                dst.add(n).write_unaligned(unit.to_le());
                i += 3;
                n += 1;
            } else if (0xF0..=0xF4).contains(&b0) {
                if i + 3 >= len {
                    return None;
                }
                let b1 = *ptr.add(i + 1);
                let b2 = *ptr.add(i + 2);
                let b3 = *ptr.add(i + 3);
                if ((b1 & 0xC0) != 0x80)
                    || ((b2 & 0xC0) != 0x80)
                    || ((b3 & 0xC0) != 0x80)
                    || (b0 == 0xF0 && b1 < 0x90)
                    || (b0 == 0xF4 && b1 >= 0x90)
                {
                    return None;
                }
                let cp = ((((b0 & 0x07) as u32) << 18)
                    | (((b1 & 0x3F) as u32) << 12)
                    | (((b2 & 0x3F) as u32) << 6)
                    | ((b3 & 0x3F) as u32))
                    - 0x10000;
                dst.add(n)
                    .write_unaligned(((0xD800 + (cp >> 10)) as u16).to_le());
                dst.add(n + 1)
                    .write_unaligned(((0xDC00 + (cp & 0x3FF)) as u16).to_le());
                i += 4;
                n += 2;
            } else {
                return None;
            }
        }
    }
    Some(n)
}

pub fn alloc_js_str_utf8(vm: &mut Vm, bytes: &[u8]) -> Result<Value, String> {
    if is_all_ascii(bytes) {
        // SAFETY: `is_all_ascii(bytes)` verified every byte is `< 0x80`.
        return unsafe { vm.alloc_pure_ascii_fast(bytes) }
            .map(Value::from_string)
            .map_err(|_| "Out of memory allocating ASCII string".into());
    }
    // Single-pass UTF-8 validate + LE UTF-16 encode directly into nursery StringInlineCell.
    let max_inline_bytes = ibex_heap::LARGE_PAYLOAD_THRESHOLD.saturating_sub(32);
    let max_utf16_bytes = bytes.len().saturating_mul(2);
    if bytes.len() <= max_inline_bytes
        && !vm.heap.gc_stress
        && !vm.heap.is_poisoned()
        && !vm.heap.remembered_overflow
        && vm.state.nursery_ptr == vm.heap.nursery_ptr
    {
        let max_sz = ibex_heap::string_inline_size(max_utf16_bytes) as u32;
        let off = vm.state.nursery_ptr;
        let avail = vm.state.nursery_end.saturating_sub(off);
        let max_room = vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes());
        if avail >= max_sz && (avail as usize) <= max_room {
            let raw = unsafe { vm.state.cage_base.add(off as usize) };
            let dst = unsafe {
                raw.add(std::mem::size_of::<ibex_heap::StringInlineCell>())
                    .cast::<u16>()
            };
            match unsafe { try_encode_utf8_to_utf16_le(bytes, dst) } {
                Some(n) => {
                    let byte_len = n * 2;
                    if byte_len <= max_inline_bytes {
                        let ptr = ibex_value::HeapPtr32::new(off);
                        let exact_sz = ibex_heap::string_inline_size(byte_len) as u32;
                        unsafe {
                            let cell = raw as *mut ibex_heap::StringInlineCell;
                            (*cell).header = CellHeader::new(
                                CellKind::StringInline,
                                ibex_heap::FLAG_TWO_BYTE,
                                0,
                                n as u32,
                            );
                            (*cell).hash = 0;
                            (*cell).byte_len = byte_len as u32;
                        }
                        let next = off + exact_sz;
                        vm.state.nursery_ptr = next;
                        vm.heap.nursery_ptr = next;
                        return Ok(Value::from_string(ptr));
                    }
                    // Rare: actual UTF-16 exceeded inline threshold; fall back without bumping nursery.
                    let mut owned = Vec::<u8>::with_capacity(byte_len);
                    unsafe {
                        std::ptr::copy_nonoverlapping(dst.cast::<u8>(), owned.as_mut_ptr(), byte_len);
                        owned.set_len(byte_len);
                    }
                    return vm
                        .alloc_utf16_raw(owned)
                        .map(Value::from_string)
                        .map_err(|_| "Out of memory allocating UTF-8 string".into());
                }
                None => {
                    let s = String::from_utf8_lossy(bytes);
                    return vm
                        .alloc_str(&s)
                        .map(Value::from_string)
                        .map_err(|_| "Out of memory allocating UTF-8 string".into());
                }
            }
        }
    }
    // Fallback / large UTF-8: single-pass validate + encode into owned LE UTF-16 Vec<u8>.
    let mut raw = Vec::<u8>::with_capacity(max_utf16_bytes);
    if let Some(n) = unsafe { try_encode_utf8_to_utf16_le(bytes, raw.as_mut_ptr().cast::<u16>()) } {
        unsafe { raw.set_len(n * 2) };
        return vm
            .alloc_utf16_raw(raw)
            .map(Value::from_string)
            .map_err(|_| "Out of memory allocating UTF-8 string".into());
    }
    let s = String::from_utf8_lossy(bytes);
    vm.alloc_str(&s)
        .map(Value::from_string)
        .map_err(|_| "Out of memory allocating UTF-8 string".into())
}

pub fn format_symbol_descriptive(vm: &Vm, val: Value) -> String {
    if let Some(sid) = val.as_symbol() {
        match vm.symbols.description(sid) {
            Some(desc) => format!("Symbol({desc})"),
            None => "Symbol()".to_string(),
        }
    } else {
        String::new()
    }
}

pub fn propname_to_utf8(vm: &Vm, val: Value) -> String {
    if val.is_string() {
        if let Some(p) = val.as_ptr() {
            return unsafe { heap_string_to_rust(&vm.heap, p) };
        }
    } else if let Some(sid) = val.as_symbol() {
        return vm.symbols.description(sid).unwrap_or("").to_string();
    }
    String::new()
}

pub fn propname_to_utf16(vm: &Vm, val: Value) -> Vec<u16> {
    if val.is_string() {
        if let Some(p) = val.as_ptr() {
            return unsafe { heap_string_to_utf16_units(&vm.heap, p) };
        }
    } else if val.is_symbol() {
        return propname_to_utf8(vm, val).encode_utf16().collect();
    }
    Vec::new()
}

fn emit_string_data(vm: &Vm, val: Value, ctx: *mut c_void, cb: IbexJsiStringDataCb) {
    if val.is_string() {
        if let Some(ptr) = val.as_ptr() {
            let (raw, is_two_byte, len, _) = unsafe { string_parts(&vm.heap, ptr) };
            let len = len as usize;
            if !is_two_byte {
                if is_all_ascii(raw) {
                    unsafe { cb(ctx, true, raw.as_ptr().cast(), len) };
                } else if len <= 256 {
                    let mut buf = [0u16; 256];
                    for (dst, &b) in buf[..len].iter_mut().zip(raw.iter()) {
                        *dst = b as u16;
                    }
                    unsafe { cb(ctx, false, buf.as_ptr().cast(), len) };
                } else {
                    let units: Vec<u16> = raw.iter().map(|&b| b as u16).collect();
                    unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
                }
            } else if (raw.as_ptr() as usize).is_multiple_of(2) && raw.len() >= len * 2 {
                // Two-byte heap strings store native little-endian u16 units contiguously.
                unsafe { cb(ctx, false, raw.as_ptr().cast(), len) };
            } else {
                let units = unsafe { heap_string_to_utf16_units(&vm.heap, ptr) };
                unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
            }
            return;
        }
    } else if val.is_symbol() {
        let units = propname_to_utf16(vm, val);
        unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
        return;
    }
    unsafe { cb(ctx, true, std::ptr::null(), 0) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_from_ascii(
    rt: *mut IbexJsiRuntime,
    data: *const c_char,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to string_from_ascii") };
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }
    };
    let vm = rt.vm_mut();
    let res = if is_all_ascii(bytes) {
        // SAFETY: `is_all_ascii(bytes)` verified every byte is `< 0x80`.
        unsafe { vm.alloc_pure_ascii_fast(bytes) }
    } else {
        vm.alloc_ascii_fast(bytes)
    }
    .map(Value::from_string)
    .map_err(|_| "Out of memory allocating ASCII string".to_string());
    match res {
        Ok(val) => {
            unsafe { *out = rt.pin_value(val) };
            IBEX_JSI_OK
        }
        Err(msg) => unsafe { set_native_error(err, &msg) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_from_utf8(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to string_from_utf8") };
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    match alloc_js_str_utf8(rt.vm_mut(), bytes) {
        Ok(val) => {
            unsafe { *out = rt.pin_value(val) };
            IBEX_JSI_OK
        }
        Err(msg) => unsafe { set_native_error(err, &msg) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_from_utf16(
    rt: *mut IbexJsiRuntime,
    data: *const u16,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to string_from_utf16") };
    }
    let rt = unsafe { &*rt };
    let units = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    match string_es2024::alloc_utf16_units(rt.vm_mut(), units) {
        Ok(ptr) => {
            unsafe { *out = rt.pin_value(Value::from_string(ptr)) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_utf8_view(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    if rt.is_null() || out_ptr.is_null() || out_len.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return false;
    };
    let Some(p) = val.as_ptr().filter(|_| val.is_string()) else {
        return false;
    };
    let (raw, is_two_byte, _, _) = unsafe { string_parts(&rt.vm_ref().heap, p) };
    if !is_two_byte && raw.is_ascii() {
        unsafe {
            *out_ptr = raw.as_ptr();
            *out_len = raw.len();
        }
        return true;
    }
    false
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_utf8(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
) -> IbexJsiBytes {
    if rt.is_null() {
        return IbexJsiBytes::EMPTY;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return IbexJsiBytes::EMPTY;
    };
    if let Some(p) = val.as_ptr().filter(|_| val.is_string()) {
        let mut out = Vec::new();
        // SAFETY: `val.is_string()` guarantees `p` is a live string cell in `vm.heap`.
        unsafe { rt.vm_ref().write_heap_string_utf8_bytes(p, &mut out) };
        IbexJsiBytes::from_vec(out)
    } else {
        IbexJsiBytes::EMPTY
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_utf16(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
) -> IbexJsiUtf16 {
    if rt.is_null() {
        return IbexJsiUtf16::EMPTY;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return IbexJsiUtf16::EMPTY;
    };
    if let Some(p) = val.as_ptr().filter(|_| val.is_string()) {
        let units = unsafe { heap_string_to_utf16_units(&rt.vm_ref().heap, p) };
        IbexJsiUtf16::from_vec(units)
    } else {
        IbexJsiUtf16::EMPTY
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_length(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
) -> usize {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return 0;
    };
    if let Some(p) = val.as_ptr().filter(|_| val.is_string()) {
        let (_, _, len, _) = unsafe { string_parts(&rt.vm_ref().heap, p) };
        len as usize
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_string_get_data(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
    ctx: *mut c_void,
    cb: IbexJsiStringDataCb,
) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return;
    };
    emit_string_data(rt.vm_ref(), val, ctx, cb);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_from_ascii(
    rt: *mut IbexJsiRuntime,
    data: *const c_char,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    unsafe { ibex_jsi_string_from_ascii(rt, data, len, out, err) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_from_utf8(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    unsafe { ibex_jsi_string_from_utf8(rt, data, len, out, err) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_from_utf16(
    rt: *mut IbexJsiRuntime,
    data: *const u16,
    len: usize,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    unsafe { ibex_jsi_string_from_utf16(rt, data, len, out, err) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_from_string(
    rt: *mut IbexJsiRuntime,
    str_handle: IbexJsiHandle,
) -> IbexJsiHandle {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(str_handle) else {
        return 0;
    };
    rt.pin_value(val)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_from_symbol(
    rt: *mut IbexJsiRuntime,
    sym_handle: IbexJsiHandle,
) -> IbexJsiHandle {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(sym_handle) else {
        return 0;
    };
    rt.pin_value(val)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_utf8(
    rt: *mut IbexJsiRuntime,
    prop_handle: IbexJsiHandle,
) -> IbexJsiBytes {
    if rt.is_null() {
        return IbexJsiBytes::EMPTY;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(prop_handle) else {
        return IbexJsiBytes::EMPTY;
    };
    IbexJsiBytes::from_vec(propname_to_utf8(rt.vm_ref(), val).into_bytes())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_utf16(
    rt: *mut IbexJsiRuntime,
    prop_handle: IbexJsiHandle,
) -> IbexJsiUtf16 {
    if rt.is_null() {
        return IbexJsiUtf16::EMPTY;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(prop_handle) else {
        return IbexJsiUtf16::EMPTY;
    };
    IbexJsiUtf16::from_vec(propname_to_utf16(rt.vm_ref(), val))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_get_data(
    rt: *mut IbexJsiRuntime,
    prop_handle: IbexJsiHandle,
    ctx: *mut c_void,
    cb: IbexJsiStringDataCb,
) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(prop_handle) else {
        return;
    };
    emit_string_data(rt.vm_ref(), val, ctx, cb);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_propname_compare(
    rt: *mut IbexJsiRuntime,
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
pub unsafe extern "C" fn ibex_jsi_atom_from_ascii(
    rt: *mut IbexJsiRuntime,
    data: *const c_char,
    len: usize,
    out_atom: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_atom.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to atom_from_ascii") };
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }
    };
    if bytes.first() == Some(&0) || !is_all_ascii(bytes) {
        unsafe { *out_atom = 0 };
        return IBEX_JSI_OK;
    }
    let s = unsafe { std::str::from_utf8_unchecked(bytes) };
    let vm = rt.vm_mut();
    match vm.roots.atoms.try_intern(&mut vm.heap, s) {
        Ok(atom) => {
            unsafe { *out_atom = atom.wrapping_add(1) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory interning PropNameID atom") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_from_utf8(
    rt: *mut IbexJsiRuntime,
    data: *const u8,
    len: usize,
    out_atom: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_atom.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to atom_from_utf8") };
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    if bytes.first() == Some(&0) {
        unsafe { *out_atom = 0 };
        return IBEX_JSI_OK;
    }
    let Ok(s) = std::str::from_utf8(bytes) else {
        unsafe { *out_atom = 0 };
        return IBEX_JSI_OK;
    };
    let vm = rt.vm_mut();
    match vm.roots.atoms.try_intern(&mut vm.heap, s) {
        Ok(atom) => {
            unsafe { *out_atom = atom.wrapping_add(1) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory interning PropNameID atom") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_from_utf16(
    rt: *mut IbexJsiRuntime,
    data: *const u16,
    len: usize,
    out_atom: *mut u32,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_atom.is_null() || (data.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to atom_from_utf16") };
    }
    let rt = unsafe { &*rt };
    let units = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    if units.first() == Some(&0) {
        unsafe { *out_atom = 0 };
        return IBEX_JSI_OK;
    }
    let vm = rt.vm_mut();
    match vm.roots.atoms.try_intern_utf16(&mut vm.heap, units) {
        Ok(atom) => {
            unsafe { *out_atom = atom.wrapping_add(1) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory interning UTF-16 PropNameID") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_handle_to_atom(
    rt: *mut IbexJsiRuntime,
    handle: IbexJsiHandle,
) -> u32 {
    if rt.is_null() || handle == 0 {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(handle) else {
        return 0;
    };
    if let Some(sid) = val.as_symbol() {
        return rt.vm_mut().roots.atoms.intern_symbol(sid).wrapping_add(1);
    }
    if val.is_string()
        && let Some(p) = val.as_ptr()
    {
        let vm = rt.vm_mut();
        let atom = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, p) };
        if vm.roots.atoms.sync_to_heap(&mut vm.heap).is_ok() {
            return atom.wrapping_add(1);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_to_handle(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
) -> IbexJsiHandle {
    if rt.is_null() || encoded_atom == 0 {
        return 0;
    }
    let rt = unsafe { &*rt };
    match atom_to_js_value(rt.vm_mut(), encoded_atom - 1) {
        Ok(v) => rt.pin_value(v),
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_utf8_view(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    if rt.is_null() || encoded_atom == 0 || out_ptr.is_null() || out_len.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let vm = rt.vm_ref();
    let atom = encoded_atom - 1;
    let s: &str = if let Some(sid) = vm.roots.atoms.symbol_for_atom(atom) {
        vm.symbols.description(sid).unwrap_or("")
    } else {
        vm.roots.atoms.get_str(atom)
    };
    unsafe {
        *out_ptr = s.as_ptr();
        *out_len = s.len();
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_utf8(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
) -> IbexJsiBytes {
    if rt.is_null() || encoded_atom == 0 {
        return IbexJsiBytes::EMPTY;
    }
    let rt = unsafe { &*rt };
    let atom = encoded_atom - 1;
    IbexJsiBytes::from_vec(atom_to_utf8_string(rt.vm_ref(), atom).into_bytes())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_utf16(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
) -> IbexJsiUtf16 {
    if rt.is_null() || encoded_atom == 0 {
        return IbexJsiUtf16::EMPTY;
    }
    let rt = unsafe { &*rt };
    let vm = rt.vm_ref();
    let atom = encoded_atom - 1;
    if let Some(units) = vm.roots.atoms.get_utf16(atom) {
        return IbexJsiUtf16::from_vec(units.to_vec());
    }
    let units: Vec<u16> = atom_to_utf8_string(vm, atom).encode_utf16().collect();
    IbexJsiUtf16::from_vec(units)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_atom_get_data(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
    ctx: *mut c_void,
    cb: IbexJsiStringDataCb,
) {
    if rt.is_null() || encoded_atom == 0 {
        unsafe { cb(ctx, true, std::ptr::null(), 0) };
        return;
    }
    let rt = unsafe { &*rt };
    let vm = rt.vm_ref();
    let atom = encoded_atom - 1;
    if let Some(sid) = vm.roots.atoms.symbol_for_atom(atom) {
        let desc = vm.symbols.description(sid).unwrap_or("");
        let units: Vec<u16> = desc.encode_utf16().collect();
        unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
        return;
    }
    if let Some(units) = vm.roots.atoms.get_utf16(atom) {
        unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
        return;
    }
    let s = vm.roots.atoms.get_str(atom);
    if is_all_ascii(s.as_bytes()) {
        unsafe { cb(ctx, true, s.as_ptr().cast(), s.len()) };
    } else {
        let units: Vec<u16> = s.encode_utf16().collect();
        unsafe { cb(ctx, false, units.as_ptr().cast(), units.len()) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_symbol_to_string(
    rt: *mut IbexJsiRuntime,
    sym_handle: IbexJsiHandle,
) -> IbexJsiBytes {
    if rt.is_null() {
        return IbexJsiBytes::EMPTY;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(sym_handle) else {
        return IbexJsiBytes::EMPTY;
    };
    IbexJsiBytes::from_vec(format_symbol_descriptive(rt.vm_ref(), val).into_bytes())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_from_i64(
    rt: *mut IbexJsiRuntime,
    val: i64,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to bigint_from_i64") };
    }
    let rt = unsafe { &*rt };
    match alloc_inline_bigint(rt.vm_mut(), val) {
        Ok(v) => {
            unsafe { *out = rt.pin_value(v) };
            IBEX_JSI_OK
        }
        Err(()) => unsafe { set_native_error(err, "Out of memory allocating BigInt") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_from_u64(
    rt: *mut IbexJsiRuntime,
    val: u64,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to bigint_from_u64") };
    }
    let rt = unsafe { &*rt };
    let res = if val <= i64::MAX as u64 {
        alloc_inline_bigint(rt.vm_mut(), val as i64)
    } else {
        alloc_bigint(rt.vm_mut(), &BigIntVal::from_u64(val)).map_err(|_| ())
    };
    match res {
        Ok(v) => {
            unsafe { *out = rt.pin_value(v) };
            IBEX_JSI_OK
        }
        Err(()) => unsafe { set_native_error(err, "Out of memory allocating BigInt") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_is_i64(
    rt: *mut IbexJsiRuntime,
    bi: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(bi) else {
        return false;
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_bigint()) else {
        return false;
    };
    let vm = rt.vm_ref();
    let cell = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const BigIntCell) };
    if cell.header.aux() == 0 {
        return true;
    }
    read_bigint(vm, ptr).to_i64_exact().is_some()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_is_u64(
    rt: *mut IbexJsiRuntime,
    bi: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(bi) else {
        return false;
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_bigint()) else {
        return false;
    };
    let vm = rt.vm_ref();
    let cell = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const BigIntCell) };
    if cell.header.aux() == 0 {
        return cell.inline_i64 >= 0;
    }
    let n = read_bigint(vm, ptr);
    !n.neg && n.limbs.len() <= 2
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_truncate(
    rt: *mut IbexJsiRuntime,
    bi: IbexJsiHandle,
) -> u64 {
    if rt.is_null() {
        return 0;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(bi) else {
        return 0;
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_bigint()) else {
        return 0;
    };
    let vm = rt.vm_ref();
    let cell = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const BigIntCell) };
    if cell.header.aux() == 0 {
        return cell.inline_i64 as u64;
    }
    let n = read_bigint(vm, ptr);
    let lo = n.limbs.first().copied().unwrap_or(0);
    let hi = n.limbs.get(1).copied().unwrap_or(0);
    let bits = u64::from(lo) | (u64::from(hi) << 32);
    if n.neg { bits.wrapping_neg() } else { bits }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_bigint_to_string(
    rt: *mut IbexJsiRuntime,
    bi: IbexJsiHandle,
    radix: i32,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to bigint_to_string") };
    }
    let rt = unsafe { &*rt };
    if !(2..=36).contains(&radix) {
        let js_err = rt
            .vm_mut()
            .make_range_error("toString() radix argument must be between 2 and 36");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    let Some(val) = rt.read_handle(bi) else {
        return unsafe { set_native_error(err, "Invalid BigInt handle") };
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_bigint()) else {
        return unsafe { set_native_error(err, "Handle is not a BigInt") };
    };
    let s = bigint_to_string(rt.vm_ref(), ptr, radix as u32);
    match rt.vm_mut().alloc_ascii(s.as_bytes()) {
        Ok(sp) => {
            unsafe { *out = rt.pin_value(Value::from_string(sp)) };
            IBEX_JSI_OK
        }
        Err(_) => unsafe { set_native_error(err, "Out of memory allocating BigInt string") },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_value_from_json_utf8(
    rt: *mut IbexJsiRuntime,
    json: *const u8,
    len: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (json.is_null() && len != 0) {
        return unsafe { set_native_error(err, "Invalid argument to value_from_json_utf8") };
    }
    let rt = unsafe { &*rt };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(json, len) }
    };
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            let js_err = rt.vm_mut().make_syntax_error("Invalid UTF-8 in JSON");
            return unsafe { set_js_error(rt, err, js_err) };
        }
    };
    match json_parse(rt.vm_mut(), text) {
        Ok(v) => {
            unsafe { *out = rt.box_value(v) };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}
