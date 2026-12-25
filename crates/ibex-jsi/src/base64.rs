//! WHATWG `atob` / `btoa` globals registered on `IbexJsiRuntime`.

use ibex_value::Value;
use ibex_vm::Vm;

fn value_to_utf16_units(vm: &mut Vm, val: Value) -> Result<Vec<u16>, Value> {
    if val.is_string()
        && let Some(p) = val.as_ptr()
    {
        return Ok(unsafe { ibex_vm::string::heap_string_to_utf16_units(&vm.heap, p) });
    }
    let s = ibex_vm::coerce::to_string_val(vm, val)?;
    Ok(s.encode_utf16().collect())
}

fn base64_encode(bytes: &[u8]) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize]);
        out.push(TABLE[((n >> 12) & 63) as usize]);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize]
        } else {
            b'='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize]
        } else {
            b'='
        });
    }
    out
}

fn base64_decode_whatwg(units: &[u16]) -> Result<Vec<u8>, ()> {
    let mut clean: Vec<u8> = Vec::with_capacity(units.len());
    for &u in units {
        match u {
            0x09 | 0x0A | 0x0C | 0x0D | 0x20 => continue,
            0x00..=0x7F => clean.push(u as u8),
            _ => return Err(()),
        }
    }
    if clean.len().is_multiple_of(4) {
        if clean.ends_with(b"==") {
            clean.truncate(clean.len() - 2);
        } else if clean.ends_with(b"=") {
            clean.truncate(clean.len() - 1);
        }
    }
    if clean.len() % 4 == 1 {
        return Err(());
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in clean {
        let v: u32 = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(()),
        };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn base64_global_dispatch(
    vm: &mut Vm,
    _this: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    match op_id {
        0 => {
            if args.is_empty() {
                return Err(vm.make_type_error("atob requires 1 argument"));
            }
            let units = value_to_utf16_units(vm, args[0])?;
            let bytes = base64_decode_whatwg(&units).map_err(|()| {
                vm.make_error_with_proto(
                    vm.roots.intrinsics.error_proto,
                    "InvalidCharacterError",
                    "The string to be decoded is not correctly encoded.",
                )
            })?;
            let sp = vm
                .alloc_ascii(&bytes)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        1 => {
            if args.is_empty() {
                return Err(vm.make_type_error("btoa requires 1 argument"));
            }
            let units = value_to_utf16_units(vm, args[0])?;
            let mut bytes = Vec::with_capacity(units.len());
            for u in units {
                if u > 0xFF {
                    return Err(vm.make_error_with_proto(
                        vm.roots.intrinsics.error_proto,
                        "InvalidCharacterError",
                        "The string to be encoded contains characters outside of the Latin1 range.",
                    ));
                }
                bytes.push(u as u8);
            }
            let encoded = base64_encode(&bytes);
            let sp = vm
                .alloc_ascii(&encoded)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

pub(crate) fn install_base64_globals(vm: &mut Vm) -> Result<(), ()> {
    let mod_id = ibex_vm::host::register_external_native(vm, base64_global_dispatch);
    for (name, op_id) in [("atob", 0u16), ("btoa", 1u16)] {
        let mut scope = vm.root_scope();
        let fn_ptr = ibex_vm::host::alloc_external_native_fn(scope.vm(), name, mod_id, op_id)
            .map_err(|_| ())?;
        let h_fn = scope.root(Value::from_object(fn_ptr));
        let atom = scope.vm().roots.atoms.intern(name);
        let global = scope.vm_ref().roots.intrinsics.global_obj;
        let fv = scope.get(h_fn);
        ibex_vm::object::put_own_prop_unchecked(scope.vm(), global, atom, fv).map_err(|_| ())?;
    }
    Ok(())
}
