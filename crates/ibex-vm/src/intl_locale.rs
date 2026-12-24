//! `Intl.Locale`. An instance stores its canonical tag, and each member parses that tag.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 5 of the opt-in icu4x Intl

use crate::builtins::BuiltinId;
use crate::coerce::to_string_val;
use crate::intl_bridge::{
    alloc_instance, alloc_result, instance_key, instance_spec, intl_err_to_vm, link_class,
    opt_bool_prop, opt_str_prop, put_result, put_str_prop, root_to_object,
};
use crate::intrinsics::def_prop_attrs;
use crate::object::{alloc_native_fn, alloc_object_with_proto};
use crate::subsystems::define_bound_getter;
use crate::vm::Vm;
use ibex_heap::OutOfMemory;
use ibex_intl::{LOCALE_FIELDS, LocaleBuilder, expand_locale, locale_direction, locale_field};
use ibex_value::Value;

const SPEC: &str = "\0@intl_locale_spec";

/// The bound value of `IntlLocaleMember` is an index into `METHODS`, and then into
/// `LOCALE_FIELDS`.
const METHODS: [&str; 4] = ["toString", "maximize", "minimize", "getTextInfo"];

/// Define `Intl.Locale` on the rooted `Intl` object.
pub(crate) fn init(vm: &mut Vm, intl: usize) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(vm, op, 18)?;
    let r_proto = vm.push_root(Value::from_object(proto));
    let id = BuiltinId::IntlLocaleMember;
    for (cap, name) in (0..).zip(METHODS) {
        let method = Value::from_object(alloc_native_fn(vm, id as u32, name, cap)?);
        let proto = vm.root_at(r_proto).as_ptr().unwrap();
        def_prop_attrs(vm, proto, name, method, true, false, true)?;
    }
    for (cap, name) in (METHODS.len() as u32..).zip(LOCALE_FIELDS) {
        let proto = vm.root_at(r_proto).as_ptr().unwrap();
        define_bound_getter(vm, proto, name, id, cap)?;
    }
    link_class(vm, intl, r_proto, "Locale", BuiltinId::IntlLocaleCtor)?;
    vm.pop_roots(r_proto);
    Ok(())
}

/// The tag of a `Locale` instance.
pub(crate) fn tag_of(vm: &mut Vm, value: Value) -> Option<String> {
    instance_spec(vm, value, SPEC)
}

/// The options in the order that the constructor reads them.
const OPTIONS: [&str; 11] = [
    "language",
    "script",
    "region",
    "variants",
    "calendar",
    "collation",
    "firstDayOfWeek",
    "hourCycle",
    "caseFirst",
    "numeric",
    "numberingSystem",
];

/// The canonical tag of `new Intl.Locale(tag, options)`.
fn read_tag(vm: &mut Vm, tag: Value, opts: usize) -> Result<String, Value> {
    let tag = match tag_of(vm, tag) {
        Some(tag) => tag,
        None => to_string_val(vm, tag)?,
    };
    root_to_object(vm, opts)?;
    let mut locale = LocaleBuilder::new(tag).map_err(|e| intl_err_to_vm(vm, e))?;
    for name in OPTIONS {
        let value = match name {
            "numeric" => opt_bool_prop(vm, opts, name)?.map(|on| on.to_string()),
            _ => opt_str_prop(vm, opts, name)?,
        };
        if let Some(value) = value {
            locale
                .set(name, &value)
                .map_err(|e| intl_err_to_vm(vm, e))?;
        }
    }
    locale.finish().map_err(|e| intl_err_to_vm(vm, e))
}

pub(crate) fn construct(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let tag = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !tag.is_string() && !tag.is_object() {
        return Err(vm.make_type_error("Intl.Locale tag must be a string or an object"));
    }
    let opts = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let tag = read_tag(vm, tag, opts);
    vm.pop_roots(opts);
    alloc_instance(vm, "Locale", SPEC, &tag?)
}

/// Call a method or getter of `Intl.Locale.prototype`.
pub(crate) fn call_member(vm: &mut Vm, member: u32, this: Value) -> Result<Value, Value> {
    let tag = instance_key(vm, this, "Locale", SPEC)?;
    let member = member as usize;
    let text = match METHODS.get(member) {
        Some(&"toString") => Some(tag),
        Some(&"getTextInfo") => {
            let direction = locale_direction(&tag).map_err(|e| intl_err_to_vm(vm, e))?;
            return alloc_result(vm, |vm, r| match direction {
                Some(text) => put_str_prop(vm, r, "direction", text),
                None => put_result(vm, r, "direction", Value::UNDEFINED)
                    .map_err(|_| vm.make_range_error("Out of memory")),
            });
        }
        Some(&method) => {
            let tag =
                expand_locale(&tag, method == "maximize").map_err(|e| intl_err_to_vm(vm, e))?;
            return alloc_instance(vm, "Locale", SPEC, &tag);
        }
        None => {
            let name = LOCALE_FIELDS[member - METHODS.len()];
            let field = locale_field(&tag, name).map_err(|e| intl_err_to_vm(vm, e))?;
            if name == "numeric" {
                let on = field.is_some_and(|value| matches!(value.as_str(), "" | "true"));
                return Ok(Value::from_bool(on));
            }
            field
        }
    };
    let Some(text) = text else {
        return Ok(Value::UNDEFINED);
    };
    vm.alloc_str(&text)
        .map(Value::from_string)
        .map_err(|_| vm.make_range_error("Out of memory"))
}
