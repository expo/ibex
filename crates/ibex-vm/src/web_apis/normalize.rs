//! `String.prototype.normalize`, which a host installs for programs that can call it.
//! @ref LLP 0005.003#classic-scripts — nothing else in the VM may name this module, or
//! every host links the Unicode tables.
use crate::coerce::to_string_val;
use crate::intrinsics::def_non_enum_val;
use crate::string_es2024::{alloc_utf16_units, require_coercible_str, value_to_utf16_units};
use crate::vm::Vm;
use crate::{alloc_external_native_method, register_named_external_native};
use ibex_heap::OutOfMemory;
use ibex_value::Value;
use unicode_normalization::UnicodeNormalization;

/// Add `normalize` to `String.prototype`. Call it before lockdown and before capturing a
/// `RealmTemplate`. A restored `IBS0` snapshot needs it registered under the same name.
pub fn install(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let module = register_named_external_native(vm, "ibex:string-normalize", call);
    let method = alloc_external_native_method(vm, "normalize", module, 0)?;
    let proto = vm.roots.intrinsics.string_proto;
    def_non_enum_val(vm, proto, "normalize", Value::from_object(method))
}

fn call(vm: &mut Vm, this: Value, args: &[Value], _: u16) -> Result<Value, Value> {
    // Converting the receiver can run guest code and move the form argument.
    let form = vm.push_root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let units = convert(vm, this, form);
    vm.pop_roots(form);
    Ok(Value::from_string(alloc_utf16_units(vm, &units?)?))
}

fn convert(vm: &mut Vm, this: Value, form: usize) -> Result<Vec<u16>, Value> {
    require_coercible_str(vm, this, "normalize")?;
    let input = value_to_utf16_units(vm, this)?;
    normalize(vm, input, vm.root_at(form))
}

fn normalize(vm: &mut Vm, input: Vec<u16>, form: Value) -> Result<Vec<u16>, Value> {
    let name = if form.is_undefined() {
        "NFC".into()
    } else {
        to_string_val(vm, form)?
    };
    if !matches!(name.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
        return Err(vm.make_range_error("Invalid normalization form"));
    }
    // A lone surrogate separates two independently normalizable runs.
    let mut out = Vec::with_capacity(input.len());
    let flush = |out: &mut Vec<u16>, s: &str| {
        let run: String = match name.as_str() {
            "NFC" => s.nfc().collect(),
            "NFD" => s.nfd().collect(),
            "NFKC" => s.nfkc().collect(),
            _ => s.nfkd().collect(),
        };
        out.extend(run.encode_utf16());
    };
    let mut run = String::new();
    for c in char::decode_utf16(input) {
        match c {
            Ok(c) => run.push(c),
            Err(e) => {
                flush(&mut out, &run);
                out.push(e.unpaired_surrogate());
                run.clear();
            }
        }
    }
    flush(&mut out, &run);
    Ok(out)
}
