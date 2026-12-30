//! `Intl.Collator` and `String.prototype.localeCompare`.
//!
//! The comparison comes from `HostEnv::collation`, or else from ICU4X with the feature
//! `collator-data`. Without both there is no `Intl.Collator`, and `localeCompare` compares the
//! UTF-16 units.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 6 of the opt-in icu4x Intl

use crate::array_generic::JOIN_BYTES_PER_FUEL;
use crate::builtins::BuiltinId;
use crate::coerce::{PrimHint, to_primitive, to_string_val};
use crate::host::{HostCollation, HostEnv};
use crate::intl_bridge::{
    FormatterCache, alloc_instance, alloc_result, def_method, extract_locale_list, instance_key,
    instance_slot, intl_err_to_vm, link_class, opt_bool_prop, opt_enum_prop, opt_str_prop,
    put_result, put_str_prop, root_to_object,
};
use crate::intrinsics::def_prop_attrs;
use crate::object::{alloc_native_fn, alloc_object_with_proto, put_own_prop_unchecked};
use crate::regexp_unicode::UnicodeProperty;
use crate::string::string_parts;
use crate::string_es2024::append_raw_units;
use crate::subsystems::define_bound_getter;
use crate::vm::{BoundCallback, Vm};
use ibex_heap::OutOfMemory;
use ibex_intl::{
    AsciiOrder, CaseFirst, Collate, CollatorOptions, DefaultLocale, IntlError,
    ResolvedCollatorOptions, Sensitivity,
};
use ibex_value::Value;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::sync::LazyLock;

/// The internal properties of an instance: its cache key, and the function of `compare`.
const SPEC: &str = "\0@intl_collator_spec";
const COMPARE_FN: &str = "\0@intl_collator_compare";

/// The bound values of `BuiltinId::IntlCollator`. The constructor is 0.
const GET_COMPARE: u32 = 1;
const RESOLVED_OPTIONS: u32 = 2;
const COMPARE: u32 = 3;

pub(crate) struct Collator {
    /// The order of the texts that do not need `collate`.
    ascii: Option<AsciiOrder>,
    collate: Box<dyn Collate>,
}

/// The collators of a realm, and what the last `localeCompare` used.
#[derive(Default)]
pub(crate) struct CollatorState {
    pub(crate) cache: FormatterCache<Collator>,
    last: Option<LastCompare>,
}

/// A sort calls `localeCompare` many times with equal arguments.
struct LastCompare {
    locales: Vec<String>,
    options: CollatorOptions,
    /// The default locale, if `locales` has no supported one. The host can change it at any time.
    default: Option<String>,
    key: String,
}

/// Remembers the default locale if the resolution asks for it.
struct AskedLocale<'a> {
    host: &'a HostEnv,
    tag: OnceCell<String>,
}

impl DefaultLocale for AskedLocale<'_> {
    fn tag(&self) -> Cow<'_, str> {
        let read = || self.host.current_locale().into_owned();
        Cow::Borrowed(self.tag.get_or_init(read))
    }
}

pub(crate) fn has_collation(host: &HostEnv) -> bool {
    cfg!(feature = "collator-data") || host.collation.is_some()
}

impl Vm {
    /// Replace the collation of the host. The collators that a script already has use the new one.
    /// `Intl.Collator` itself exists only if there is a collation when the realm creates `Intl`: at
    /// its first use, or earlier for a realm template, a snapshot or a lockdown.
    pub fn set_host_collation(&mut self, collation: Option<HostCollation>) {
        self.host_env.collation = collation;
        self.state.has_collation = has_collation(&self.host_env).into();
        self.intl_state.collators = CollatorState::default();
    }
}

/// The order of the UTF-16 units, for a host that cannot create a collator.
struct Units;

impl Collate for Units {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
        left.cmp(right)
    }
}

/// The longest run of marks that a collator of the host gets.
const MAX_HOST_MARKS: usize = 256;

/// A collator of the host. The time of CoreFoundation and of `android.icu` is quadratic for a long
/// run of different marks, so they get no such run.
struct HostCollate(Box<dyn Collate>);

impl Collate for HostCollate {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
        let [left, right] = [left, right].map(split_marks);
        self.0.compare(&left, &right)
    }
}

/// Puts U+034F, which has no weight, after each [`MAX_HOST_MARKS`] marks of a longer run.
fn split_marks(text: &[u16]) -> Cow<'_, [u16]> {
    static MARKS: LazyLock<UnicodeProperty> =
        LazyLock::new(|| UnicodeProperty::parse("M").expect("a general category"));
    if text.len() <= MAX_HOST_MARKS {
        return Cow::Borrowed(text);
    }
    let (mut result, mut copied) = (Vec::new(), 0);
    let (mut position, mut marks) = (0, 0);
    for c in char::decode_utf16(text.iter().copied()) {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        if !MARKS.matches(c.into()) {
            marks = 0;
        } else if marks == MAX_HOST_MARKS {
            result.extend_from_slice(&text[copied..position]);
            result.push(0x34F);
            copied = position;
            marks = 1;
        } else {
            marks += 1;
        }
        position += c.len_utf16();
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    result.extend_from_slice(&text[copied..]);
    Cow::Owned(result)
}

fn create(host: &HostEnv, key: &str) -> Result<Collator, IntlError> {
    let resolved = ResolvedCollatorOptions::from_cache_key(key)?;
    let collate = match &host.collation {
        Some(collation) => collation
            .create(&resolved)
            .map(|collate| Box::new(HostCollate(collate)) as _),
        #[cfg(feature = "collator-data")]
        None => Some(Box::new(ibex_intl::IcuCollator::try_new(&resolved)?) as _),
        #[cfg(not(feature = "collator-data"))]
        None => None,
    };
    Ok(match collate {
        Some(collate) => Collator { ascii: resolved.ascii_order(), collate },
        None => Collator { ascii: None, collate: Box::new(Units) },
    })
}

/// Define `Intl.Collator` on the rooted `Intl` object.
pub(crate) fn init(vm: &mut Vm, intl: usize) -> Result<(), OutOfMemory> {
    if !has_collation(&vm.host_env) {
        return Ok(());
    }
    let id = BuiltinId::IntlCollator;
    let op = vm.roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(vm, op, 4)?;
    let r_proto = vm.push_root(Value::from_object(proto));
    define_bound_getter(vm, proto, "compare", id, GET_COMPARE)?;
    let method = alloc_native_fn(vm, id as u32, "resolvedOptions", RESOLVED_OPTIONS)?;
    let proto = vm.root_at(r_proto).as_ptr().unwrap();
    let method = Value::from_object(method);
    def_prop_attrs(vm, proto, "resolvedOptions", method, true, false, true)?;
    let r_ctor = link_class(vm, intl, r_proto, "Collator", id)?;
    let ctor = vm.root_at(r_ctor).as_ptr().unwrap();
    def_method(vm, ctor, "supportedLocalesOf", BuiltinId::IntlSupportedLocalesOf)?;
    vm.pop_roots(r_proto);
    Ok(())
}

pub(crate) fn call(
    vm: &mut Vm,
    member: u32,
    this: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(Value::UNDEFINED);
    match member {
        GET_COMPARE => {
            instance_key(vm, this, "Collator", SPEC)?;
            Ok(instance_slot(vm, this, COMPARE_FN).unwrap_or(Value::UNDEFINED))
        }
        RESOLVED_OPTIONS => resolved_options(vm, this),
        COMPARE => {
            let key = instance_key(vm, this, "Collator", SPEC)?;
            let left = vm.push_root(arg(0));
            let right = vm.push_root(arg(1));
            let result = root_to_string(vm, left)
                .and_then(|()| root_to_string(vm, right))
                .and_then(|()| compare_strings(vm, &key, left, right));
            vm.pop_roots(left);
            result
        }
        _ => {
            let roots = vm.push_root(arg(0));
            vm.push_root(arg(1));
            let args = read_args(vm, roots);
            vm.pop_roots(roots);
            let (locales, options) = args?;
            let resolved = ResolvedCollatorOptions::try_new(&locales, &vm.host_env, options)
                .map_err(|e| intl_err_to_vm(vm, e))?;
            construct(vm, &resolved.to_cache_key())
        }
    }
}

fn construct(vm: &mut Vm, key: &str) -> Result<Value, Value> {
    let instance = alloc_instance(vm, "Collator", SPEC, key)?;
    let root = vm.push_root(instance);
    let bound = attach_compare(vm, root);
    let instance = vm.root_at(root);
    vm.pop_roots(root);
    bound
        .map(|()| instance)
        .map_err(|_| vm.make_range_error("Out of memory"))
}

/// Create the function that the `compare` getter returns. It is always the same one, and keeps its
/// collator, so a script can give it to `sort`.
fn attach_compare(vm: &mut Vm, instance: usize) -> Result<(), OutOfMemory> {
    let target = alloc_native_fn(vm, BuiltinId::IntlCollator as u32, "", COMPARE)?;
    let r_target = vm.push_root(Value::from_object(target));
    let bound = alloc_native_fn(vm, BuiltinId::BoundCallback as u32, "", u32::MAX)?;
    let r_bound = vm.push_root(Value::from_object(bound));
    let callback = BoundCallback::BoundFn {
        target: vm.root_at(r_target),
        this_arg: vm.root_at(instance),
        preset_args: Vec::new(),
    };
    vm.attach_bound_callback(bound, callback);
    def_prop_attrs(vm, bound, "length", Value::from_f64(2.0), false, false, true)?;
    let atom = vm.roots.atoms.intern_internal(COMPARE_FN);
    let object = vm.root_at(instance).as_ptr().unwrap();
    let bound = vm.root_at(r_bound);
    put_own_prop_unchecked(vm, object, atom, bound)?;
    vm.pop_roots(r_target);
    Ok(())
}

/// Read the locales and the options from two roots, in the order of ECMA-402.
fn read_args(vm: &mut Vm, roots: usize) -> Result<(Vec<String>, CollatorOptions), Value> {
    const CLASS: &str = "Collator";
    let locales = extract_locale_list(vm, roots)?;
    let opts = roots + 1;
    root_to_object(vm, opts)?;
    if vm.root_at(opts).is_undefined() {
        return Ok((locales, CollatorOptions::default()));
    }
    let search = opt_enum_prop(vm, opts, CLASS, "usage", |s| match s {
        "sort" => Some(false),
        "search" => Some(true),
        _ => None,
    })?;
    // Both values select the same locale.
    opt_enum_prop(vm, opts, CLASS, "localeMatcher", |s| {
        matches!(s, "lookup" | "best fit").then_some(())
    })?;
    let collation = opt_str_prop(vm, opts, "collation")?
        .map(|name| CollatorOptions::parse_collation(&name))
        .transpose()
        .map_err(|e| intl_err_to_vm(vm, e))?;
    Ok((
        locales,
        CollatorOptions {
            search,
            collation,
            numeric: opt_bool_prop(vm, opts, "numeric")?,
            case_first: opt_enum_prop(vm, opts, CLASS, "caseFirst", |s| {
                CaseFirst::parse(s).map(Some)
            })?,
            sensitivity: opt_enum_prop(vm, opts, CLASS, "sensitivity", Sensitivity::parse)?,
            ignore_punctuation: opt_bool_prop(vm, opts, "ignorePunctuation")?,
        },
    ))
}

fn resolved_options(vm: &mut Vm, this: Value) -> Result<Value, Value> {
    let key = instance_key(vm, this, "Collator", SPEC)?;
    let res = ResolvedCollatorOptions::from_cache_key(&key).map_err(|e| intl_err_to_vm(vm, e))?;
    let put_bool = |vm: &mut Vm, r, name, on| {
        put_result(vm, r, name, Value::from_bool(on))
            .map_err(|_| vm.make_range_error("Out of memory"))
    };
    alloc_result(vm, |vm, r| {
        put_str_prop(vm, r, "locale", &res.locale)?;
        put_str_prop(vm, r, "usage", if res.search { "search" } else { "sort" })?;
        put_str_prop(vm, r, "sensitivity", res.sensitivity.as_str())?;
        put_bool(vm, r, "ignorePunctuation", res.ignore_punctuation)?;
        put_str_prop(vm, r, "collation", res.collation.as_deref().unwrap_or("default"))?;
        put_bool(vm, r, "numeric", res.numeric)?;
        put_str_prop(vm, r, "caseFirst", res.case_first.as_str())
    })
}

/// Replace a rooted value by its string.
fn root_to_string(vm: &mut Vm, root: usize) -> Result<(), Value> {
    if vm.root_at(root).is_string() {
        return Ok(());
    }
    let primitive = to_primitive(vm, vm.root_at(root), PrimHint::String)?;
    let string = if primitive.is_string() {
        primitive
    } else {
        let text = to_string_val(vm, primitive)?;
        let text = vm.alloc_str(&text);
        Value::from_string(text.map_err(|_| vm.make_range_error("Out of memory"))?)
    };
    vm.set_root(root, string);
    Ok(())
}

/// An estimate of what a collator needs for one UTF-16 unit: two copies, and in ICU4X a collation
/// element of 8 bytes. Some characters have more elements, for example 3 for a Hangul syllable.
const COLLATOR_BYTES_PER_UNIT: usize = 12;

/// A collator does a table lookup for each unit.
const COLLATOR_UNITS_PER_FUEL: usize = 16;

/// Compare two rooted strings with the collator of `key`, or by their UTF-16 units without one.
fn compare_strings(vm: &mut Vm, key: &str, left: usize, right: usize) -> Result<Value, Value> {
    let [left, right] = [left, right].map(|root| vm.root_at(root).as_ptr().unwrap());
    // SAFETY: both are string cells, and nothing in this function moves them.
    let [(a, _, a_count, _), (b, _, b_count, _)] =
        unsafe { [string_parts(&vm.heap, left), string_parts(&vm.heap, right)] };
    let bytes = a.len() + b.len();
    let count = a_count as usize + b_count as usize;
    // The rate of `Array.prototype.join`.
    if bytes >= JOIN_BYTES_PER_FUEL {
        vm.charge_synchronous_fuel((bytes / JOIN_BYTES_PER_FUEL) as u64)
            .map_err(|_| Value::UNDEFINED)?;
    }
    let (a, a_wide, ..) = unsafe { string_parts(&vm.heap, left) };
    let (b, b_wide, ..) = unsafe { string_parts(&vm.heap, right) };
    if a_wide == b_wide && a == b {
        return Ok(to_value(Ordering::Equal));
    }
    let units = |vm: &Vm| {
        [left, right].map(|string| {
            let (raw, wide, ..) = unsafe { string_parts(&vm.heap, string) };
            let mut units = Vec::new();
            append_raw_units(&mut units, raw, wide);
            units
        })
    };
    if !has_collation(&vm.host_env) {
        let [a, b] = units(vm);
        return Ok(to_value(a.cmp(&b)));
    }
    let state = &mut vm.intl_state.collators;
    let ascii = match state.cache.get_or_rebuild(key, |key| create(&vm.host_env, key)) {
        Ok(collator) => collator.ascii.filter(|_| !a_wide && !b_wide),
        Err(e) => return Err(intl_err_to_vm(vm, e)),
    };
    if let Some(order) = ascii.and_then(|ascii| ascii.compare(a, b)) {
        return Ok(to_value(order));
    }
    if count > vm.heap.max_heap_bytes / COLLATOR_BYTES_PER_UNIT {
        vm.state.status = crate::abi::DISPATCH_OOM;
        return Err(Value::UNDEFINED);
    }
    if count >= 4 * COLLATOR_UNITS_PER_FUEL {
        vm.charge_synchronous_fuel((count / COLLATOR_UNITS_PER_FUEL) as u64)
            .map_err(|_| Value::UNDEFINED)?;
    }
    let [a, b] = units(vm);
    let state = &mut vm.intl_state.collators;
    match state.cache.get_or_rebuild(key, |key| create(&vm.host_env, key)) {
        Ok(collator) => Ok(to_value(collator.collate.compare(&a, &b))),
        Err(e) => Err(intl_err_to_vm(vm, e)),
    }
}

fn to_value(order: Ordering) -> Value {
    Value::from_f64(f64::from(order as i8))
}

/// `String.prototype.localeCompare`.
pub(crate) fn locale_compare(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Value, Value> {
    if this.is_null() || this.is_undefined() {
        return Err(vm.make_type_error("String.prototype.localeCompare called on null or undefined"));
    }
    let arg = |i: usize| args.get(i).copied().unwrap_or(Value::UNDEFINED);
    let roots = vm.push_root(this);
    for i in 0..3 {
        vm.push_root(arg(i));
    }
    let result = compare_in_locale(vm, roots);
    vm.pop_roots(roots);
    result
}

/// The roots are the two strings, the locales and the options.
fn compare_in_locale(vm: &mut Vm, roots: usize) -> Result<Value, Value> {
    root_to_string(vm, roots)?;
    root_to_string(vm, roots + 1)?;
    if !has_collation(&vm.host_env) {
        return compare_strings(vm, "", roots, roots + 1);
    }
    let (locales, options) = read_args(vm, roots + 2)?;
    let last = vm.intl_state.collators.last.take().filter(|last| {
        let is_default = |tag: &String| *tag == vm.host_env.current_locale();
        last.locales == locales
            && last.options == options
            && last.default.as_ref().is_none_or(is_default)
    });
    let last = match last {
        Some(last) => last,
        None => {
            let host = AskedLocale { host: &vm.host_env, tag: OnceCell::new() };
            let resolved = ResolvedCollatorOptions::try_new(&locales, &host, options.clone());
            let default = host.tag.into_inner();
            let key = resolved.map_err(|e| intl_err_to_vm(vm, e))?.to_cache_key();
            LastCompare { locales, options, default, key }
        }
    };
    let result = compare_strings(vm, &last.key, roots, roots + 1);
    vm.intl_state.collators.last = Some(last);
    result
}
