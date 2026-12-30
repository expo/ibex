//! Opt-in `Intl` realm bridge (`--features intl`), wiring pure-Rust `ibex-intl` (`icu4x`)
//! into `ibex-vm` with deterministic `HostEnv` default locale and time zone.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — opt-in pure-Rust icu4x Intl bridge

use crate::array::{alloc_array, array_push};
use crate::array_generic::{JOIN_BYTES_PER_FUEL, elem_get, elem_has, to_length};
use crate::builtins::BuiltinId;
use crate::coerce::{NumericVal, to_number, to_numeric, to_string_val};
use crate::collections::collections_builtins::for_each_iterated;
use crate::collections::{SYM_TO_STRING_TAG, symbol_to_prop_key};
use crate::es2024_ops::to_object;
use crate::host::HostEnv;
use crate::intl_collator::CollatorState;
use crate::intrinsics::def_prop_attrs;
use crate::object::{
    alloc_native_fn, alloc_object_with_proto, get_prop_by_atom, get_prop_result,
    put_own_prop_unchecked, read_own_slot,
};
use crate::string::value_to_bool;
use crate::string_es2024::{alloc_utf16_units, append_utf16_units};
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, CellKind, OutOfMemory};
use ibex_intl::{
    DateTimeFormatOptions, DateTimeFormatter, DefaultLocale, IntlError, ListFormatOptions,
    ListJoiner, ListLiterals, ListStyle, ListType, NumberFormatOptions, NumberFormatter,
    NumberStyle, PluralRulesOptions, PluralSelector, ResolvedPluralRulesOptions, StyleLength,
    get_canonical_locales, supported_locales,
};
use ibex_value::{HeapPtr32, Value};
use std::borrow::Cow;

impl DefaultLocale for HostEnv {
    fn tag(&self) -> Cow<'_, str> {
        self.current_locale()
    }
}

/// Maximum number of cached `icu4x` formatters per kind on a `Vm`. Keeps host memory
/// strictly bounded even if guest code creates thousands of distinct formatters.
pub const MAX_INTL_CACHE: usize = 64;

/// The internal property that holds the cache key of an instance.
const PR_SPEC: &str = "\0@intl_pr_spec";
const LF_SPEC: &str = "\0@intl_lf_spec";

/// Formatters keyed by the spec string that each JS object stores, most recently used last.
/// An evicted or snapshot-restored formatter is rebuilt from its key.
pub(crate) struct FormatterCache<T>(Vec<(String, T)>);

impl<T> Default for FormatterCache<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> FormatterCache<T> {
    /// Move the entry for `key` to the end. Returns false if there is none.
    fn touch(&mut self, key: &str) -> bool {
        let Some(pos) = self.0.iter().position(|(k, _)| k == key) else {
            return false;
        };
        self.0[pos..].rotate_left(1);
        true
    }

    fn insert(&mut self, key: &str, formatter: T) {
        if self.touch(key) {
            return;
        }
        if self.0.len() >= MAX_INTL_CACHE {
            self.0.remove(0);
        }
        self.0.push((key.to_string(), formatter));
    }

    pub(crate) fn get_or_rebuild(
        &mut self,
        key: &str,
        rebuild: impl FnOnce(&str) -> Result<T, IntlError>,
    ) -> Result<&T, IntlError> {
        if !self.touch(key) {
            self.insert(key, rebuild(key)?);
        }
        Ok(&self.0.last().unwrap().1)
    }
}

#[derive(Default)]
pub struct IntlState {
    nf_cache: FormatterCache<NumberFormatter>,
    dtf_cache: FormatterCache<DateTimeFormatter>,
    pr_cache: FormatterCache<PluralSelector>,
    lf_cache: FormatterCache<ListJoiner>,
    pub(crate) collators: CollatorState,
}

impl IntlState {
    pub fn cache_len(&self) -> [usize; 5] {
        [
            self.nf_cache.0.len(),
            self.dtf_cache.0.len(),
            self.pr_cache.0.len(),
            self.lf_cache.0.len(),
            self.collators.cache.0.len(),
        ]
    }

    pub fn insert_nf(&mut self, nf: NumberFormatter) -> String {
        let key = nf.to_cache_key();
        self.nf_cache.insert(&key, nf);
        key
    }

    pub fn get_or_rebuild_nf(&mut self, key: &str) -> Result<&NumberFormatter, IntlError> {
        self.nf_cache
            .get_or_rebuild(key, NumberFormatter::from_cache_key)
    }

    pub fn insert_dtf(&mut self, dtf: DateTimeFormatter) -> String {
        let key = dtf.to_cache_key();
        self.dtf_cache.insert(&key, dtf);
        key
    }

    pub fn get_or_rebuild_dtf(&mut self, key: &str) -> Result<&DateTimeFormatter, IntlError> {
        self.dtf_cache
            .get_or_rebuild(key, DateTimeFormatter::from_cache_key)
    }

    pub fn insert_pr(&mut self, rules: PluralSelector) -> String {
        let key = rules.to_cache_key();
        self.pr_cache.insert(&key, rules);
        key
    }

    pub fn get_or_rebuild_pr(&mut self, key: &str) -> Result<&PluralSelector, IntlError> {
        self.pr_cache
            .get_or_rebuild(key, PluralSelector::from_cache_key)
    }

    pub fn insert_lf(&mut self, list: ListJoiner) -> String {
        let key = list.to_cache_key();
        self.lf_cache.insert(&key, list);
        key
    }

    pub fn get_or_rebuild_lf(&mut self, key: &str) -> Result<&ListJoiner, IntlError> {
        self.lf_cache
            .get_or_rebuild(key, ListJoiner::from_cache_key)
    }
}

pub(crate) fn intl_err_to_vm(vm: &mut Vm, err: IntlError) -> Value {
    match err {
        IntlError::Type(msg) => vm.make_type_error(&msg),
        IntlError::Range(msg) => vm.make_range_error(&msg),
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) enum LocaleDateMode {
    DateTime,
    DateOnly,
    TimeOnly,
}

pub(crate) fn def_method(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    id: BuiltinId,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let fn_ptr = alloc_native_fn(vm, id as u32, name, 0)?;
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    def_member(vm, t_live, name, Value::from_object(fn_ptr))
}

/// Define a member of `Intl` or of a constructor or prototype: not enumerable, and
/// `prototype` is also read-only.
fn def_member(vm: &mut Vm, target: HeapPtr32, name: &str, val: Value) -> Result<(), OutOfMemory> {
    let open = name != "prototype";
    def_prop_attrs(vm, target, name, val, open, false, open)
}

/// Define `Symbol.toStringTag`: read-only and not enumerable.
fn def_tag(vm: &mut Vm, target: usize, tag: &str) -> Result<(), OutOfMemory> {
    let value = Value::from_string(vm.alloc_str(tag)?);
    let target = vm.root_at(target).as_ptr().unwrap();
    let key = symbol_to_prop_key(SYM_TO_STRING_TAG);
    def_prop_attrs(vm, target, &key, value, false, false, true)
}

struct IntlClass {
    name: &'static str,
    ctor: BuiltinId,
    methods: &'static [(&'static str, BuiltinId)],
}

const INTL_CLASSES: [IntlClass; 4] = [
    IntlClass {
        name: "NumberFormat",
        ctor: BuiltinId::IntlNumberFormatCtor,
        methods: &[
            ("format", BuiltinId::IntlNumberFormatFormat),
            (
                "resolvedOptions",
                BuiltinId::IntlNumberFormatResolvedOptions,
            ),
        ],
    },
    IntlClass {
        name: "DateTimeFormat",
        ctor: BuiltinId::IntlDateTimeFormatCtor,
        methods: &[
            ("format", BuiltinId::IntlDateTimeFormatFormat),
            (
                "resolvedOptions",
                BuiltinId::IntlDateTimeFormatResolvedOptions,
            ),
        ],
    },
    IntlClass {
        name: "PluralRules",
        ctor: BuiltinId::IntlPluralRulesCtor,
        methods: &[
            ("select", BuiltinId::IntlPluralRulesSelect),
            ("resolvedOptions", BuiltinId::IntlPluralRulesResolvedOptions),
        ],
    },
    IntlClass {
        name: "ListFormat",
        ctor: BuiltinId::IntlListFormatCtor,
        methods: &[
            ("format", BuiltinId::IntlListFormatFormat),
            ("formatToParts", BuiltinId::IntlListFormatFormatToParts),
            ("resolvedOptions", BuiltinId::IntlListFormatResolvedOptions),
        ],
    },
];

/// Register `globalThis.Intl` with `getCanonicalLocales`, [`INTL_CLASSES`], `Locale` and `Collator`.
pub fn init_intl_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let intl_obj = alloc_object_with_proto(vm, op, 6)?;
    let r_intl = vm.push_root(Value::from_object(intl_obj));
    def_method(
        vm,
        intl_obj,
        "getCanonicalLocales",
        BuiltinId::IntlGetCanonicalLocales,
    )?;
    def_tag(vm, r_intl, "Intl")?;
    for class in &INTL_CLASSES {
        init_intl_class(vm, r_intl, class)?;
    }
    crate::intl_locale::init(vm, r_intl)?;
    crate::intl_collator::init(vm, r_intl)?;
    let intl_v = vm.root_at(r_intl);
    let g = vm.roots.intrinsics.global_obj;
    def_member(vm, g, "Intl", intl_v)?;
    vm.pop_roots(r_intl);
    Ok(())
}

fn init_intl_class(vm: &mut Vm, intl: usize, class: &IntlClass) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(vm, op, 4)?;
    let r_proto = vm.push_root(Value::from_object(proto));
    for &(name, id) in class.methods {
        def_method(vm, vm.root_at(r_proto).as_ptr().unwrap(), name, id)?;
    }
    let r_ctor = link_class(vm, intl, r_proto, class.name, class.ctor)?;
    def_method(
        vm,
        vm.root_at(r_ctor).as_ptr().unwrap(),
        "supportedLocalesOf",
        BuiltinId::IntlSupportedLocalesOf,
    )?;
    vm.pop_roots(r_proto);
    Ok(())
}

/// Create the constructor `Intl[name]` for a rooted prototype. The constructor stays rooted.
pub(crate) fn link_class(
    vm: &mut Vm,
    intl: usize,
    proto: usize,
    name: &str,
    ctor: BuiltinId,
) -> Result<usize, OutOfMemory> {
    def_tag(vm, proto, &format!("Intl.{name}"))?;
    let ctor = alloc_native_fn(vm, ctor as u32, name, 0)?;
    let r_ctor = vm.push_root(Value::from_object(ctor));
    for (target, name, value) in [
        (r_ctor, "prototype", proto),
        (proto, "constructor", r_ctor),
        (intl, name, r_ctor),
    ] {
        let value = vm.root_at(value);
        def_member(vm, vm.root_at(target).as_ptr().unwrap(), name, value)?;
    }
    Ok(r_ctor)
}

/// Freeze `Intl` and its prototypes/constructors during `lockdown_intrinsics`.
pub fn lockdown_intl_intrinsics(vm: &mut Vm) {
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let a_intl = vm.roots.atoms.intern("Intl");
    let intl_v = get_prop_by_atom(vm, g, a_intl);
    let Some(intl_p) = intl_v.as_ptr().filter(|_| intl_v.is_object()) else {
        return;
    };
    let mut targets = vec![Value::from_object(intl_p)];
    for name in INTL_CLASSES
        .map(|class| class.name)
        .into_iter()
        .chain(["Locale", "Collator"])
    {
        let a_ctor = vm.roots.atoms.intern(name);
        let ctor = get_prop_by_atom(vm, intl_v, a_ctor);
        if ctor.is_object() {
            targets.push(ctor);
            targets.push(get_prop_by_atom(vm, ctor, vm.wk.prototype));
        }
    }
    for v in targets {
        if let Some(p) = v.as_ptr().filter(|_| v.is_object()) {
            crate::object::freeze_intrinsic(vm, p);
        }
    }
}

/// Read the `locales` argument, then the `options` argument: `localeMatcher`, and the options
/// that `parse` reads. Any of these reads can run guest code that moves both arguments, so each
/// step gets a root index and not a `Value`.
fn read_args<T>(
    vm: &mut Vm,
    args: &[Value],
    name: &str,
    parse: fn(&mut Vm, usize) -> Result<T, Value>,
) -> Result<(Vec<String>, T), Value> {
    let locales = vm.push_root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let opts = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let res = extract_locale_list(vm, locales).and_then(|list| {
        root_to_object(vm, opts)?;
        // Both values select the same locale.
        opt_enum_prop(vm, opts, name, "localeMatcher", |s| {
            matches!(s, "lookup" | "best fit").then_some(())
        })?;
        Ok((list, parse(vm, opts)?))
    });
    vm.pop_roots(locales);
    res
}

/// `ToObject` for a rooted argument that can also be undefined.
pub(crate) fn root_to_object(vm: &mut Vm, root: usize) -> Result<(), Value> {
    let v = vm.root_at(root);
    if !v.is_undefined() {
        let obj = to_object(vm, v)?;
        vm.set_root(root, obj);
    }
    Ok(())
}

/// ECMA-402 `CanonicalizeLocaleList`, without the canonicalization.
pub(crate) fn extract_locale_list(vm: &mut Vm, locales: usize) -> Result<Vec<String>, Value> {
    let v = vm.root_at(locales);
    if v.is_undefined() {
        return Ok(Vec::new());
    }
    if v.is_string() {
        return Ok(vec![vm.format_value(v)]);
    }
    if let Some(tag) = crate::intl_locale::tag_of(vm, v) {
        return Ok(vec![tag]);
    }
    root_to_object(vm, locales)?;
    let len = to_length(vm, vm.root_at(locales))?;
    let mut out = Vec::with_capacity(len.min(32) as usize);
    for i in 0..len {
        vm.charge_array_callback_step(i)?;
        if !elem_has(vm, vm.root_at(locales), i)? {
            continue;
        }
        let elem = elem_get(vm, vm.root_at(locales), i)?;
        if !elem.is_string() && !elem.is_object() {
            return Err(vm.make_type_error("Language ID should be string or object"));
        }
        out.push(match crate::intl_locale::tag_of(vm, elem) {
            Some(tag) => tag,
            None => to_string_val(vm, elem)?,
        });
    }
    Ok(out)
}

/// The value of an option, or `None` if it is undefined or there is no options object.
fn opt_prop(vm: &mut Vm, opts: usize, name: &str) -> Result<Option<Value>, Value> {
    let v = vm.root_at(opts);
    if !v.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(name);
    let v = get_prop_result(vm, v, atom, None)?;
    Ok((!v.is_undefined()).then_some(v))
}

pub(crate) fn opt_str_prop(vm: &mut Vm, opts: usize, name: &str) -> Result<Option<String>, Value> {
    match opt_prop(vm, opts, name)? {
        Some(v) => to_string_val(vm, v).map(Some),
        None => Ok(None),
    }
}

pub(crate) fn opt_bool_prop(vm: &mut Vm, opts: usize, name: &str) -> Result<Option<bool>, Value> {
    let v = opt_prop(vm, opts, name)?;
    Ok(v.map(|v| unsafe { value_to_bool(vm.heap.cage_base(), v) }))
}

fn opt_u8_prop(vm: &mut Vm, opts: usize, name: &str) -> Result<Option<u8>, Value> {
    let Some(v) = opt_prop(vm, opts, name)? else {
        return Ok(None);
    };
    let n = to_number(vm, v)?;
    if !(0.0..=20.0).contains(&n) {
        return Err(vm.make_range_error(&format!("{name} value is out of range")));
    }
    Ok(Some(n.floor() as u8))
}

fn opt_style_prop(vm: &mut Vm, opts: usize, name: &str) -> Result<Option<StyleLength>, Value> {
    opt_str_prop(vm, opts, name)?
        .map(|s| StyleLength::parse(&s).map_err(|e| vm.make_range_error(&e)))
        .transpose()
}

/// An option with a fixed set of values, or the default if it is undefined.
pub(crate) fn opt_enum_prop<T: Default>(
    vm: &mut Vm,
    opts: usize,
    class: &str,
    name: &str,
    parse: fn(&str) -> Option<T>,
) -> Result<T, Value> {
    let Some(text) = opt_str_prop(vm, opts, name)? else {
        return Ok(T::default());
    };
    parse(&text).ok_or_else(|| {
        vm.make_range_error(&format!(
            "Value {text:?} out of range for Intl.{class} options property {name}"
        ))
    })
}

fn parse_nf_options(vm: &mut Vm, opts: usize) -> Result<NumberFormatOptions, Value> {
    let style = opt_enum_prop(vm, opts, "NumberFormat", "style", |s| match s {
        "decimal" => Some(NumberStyle::Decimal),
        "currency" => Some(NumberStyle::Currency),
        "percent" => Some(NumberStyle::Percent),
        _ => None,
    })?;
    Ok(NumberFormatOptions {
        style,
        currency: opt_str_prop(vm, opts, "currency")?,
        use_grouping: opt_bool_prop(vm, opts, "useGrouping")?,
        minimum_fraction_digits: opt_u8_prop(vm, opts, "minimumFractionDigits")?,
        maximum_fraction_digits: opt_u8_prop(vm, opts, "maximumFractionDigits")?,
    })
}

fn parse_dtf_options(vm: &mut Vm, opts: usize) -> Result<DateTimeFormatOptions, Value> {
    Ok(DateTimeFormatOptions {
        date_style: opt_style_prop(vm, opts, "dateStyle")?,
        time_style: opt_style_prop(vm, opts, "timeStyle")?,
        year: opt_str_prop(vm, opts, "year")?,
        month: opt_str_prop(vm, opts, "month")?,
        day: opt_str_prop(vm, opts, "day")?,
        hour: opt_str_prop(vm, opts, "hour")?,
        minute: opt_str_prop(vm, opts, "minute")?,
        second: opt_str_prop(vm, opts, "second")?,
        time_zone: opt_str_prop(vm, opts, "timeZone")?,
    })
}

fn parse_pr_options(vm: &mut Vm, opts: usize) -> Result<PluralRulesOptions, Value> {
    let ordinal = opt_enum_prop(vm, opts, "PluralRules", "type", |s| match s {
        "cardinal" => Some(false),
        "ordinal" => Some(true),
        _ => None,
    })?;
    Ok(PluralRulesOptions {
        ordinal,
        minimum_fraction_digits: opt_u8_prop(vm, opts, "minimumFractionDigits")?,
        maximum_fraction_digits: opt_u8_prop(vm, opts, "maximumFractionDigits")?,
    })
}

fn parse_lf_options(vm: &mut Vm, opts: usize) -> Result<ListFormatOptions, Value> {
    Ok(ListFormatOptions {
        kind: opt_enum_prop(vm, opts, "ListFormat", "type", ListType::parse)?,
        style: opt_enum_prop(vm, opts, "ListFormat", "style", ListStyle::parse)?,
    })
}

/// Create an instance of an `Intl` class with its cache key as the spec string.
pub(crate) fn alloc_instance(
    vm: &mut Vm,
    class: &str,
    spec: &str,
    key: &str,
) -> Result<Value, Value> {
    let proto = lookup_intl_proto(vm, class);
    let obj =
        alloc_object_with_proto(vm, proto, 4).map_err(|_| vm.make_range_error("Out of memory"))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    let stored = put_str_prop(vm, r_obj, spec, key);
    let out = vm.root_at(r_obj);
    vm.pop_roots(r_obj);
    stored.map(|()| out)
}

/// Read the spec string from the object itself, as an internal slot: a Proxy or an object that
/// inherits from an instance has none, and no guest code runs.
pub(crate) fn instance_spec(vm: &mut Vm, value: Value, spec: &str) -> Option<String> {
    let spec = instance_slot(vm, value, spec)?;
    Some(vm.format_value(spec))
}

/// The value of an internal property of the object itself.
pub(crate) fn instance_slot(vm: &mut Vm, value: Value, name: &str) -> Option<Value> {
    let ptr = value.as_ptr().filter(|_| value.is_object())?;
    let atom = vm.roots.atoms.intern_internal(name);
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return None;
    }
    let slot = vm.shapes.lookup(hdr.extra, atom)?.slot;
    Some(read_own_slot(vm, ptr, slot))
}

/// The spec string of the receiver `this`, which must be an instance of `Intl[class]`.
pub(crate) fn instance_key(
    vm: &mut Vm,
    this: Value,
    class: &str,
    spec: &str,
) -> Result<String, Value> {
    instance_spec(vm, this, spec)
        .ok_or_else(|| vm.make_type_error(&format!("this is not an Intl.{class} object")))
}

fn alloc_string_array<S: AsRef<str>>(vm: &mut Vm, items: &[S]) -> Result<Value, OutOfMemory> {
    let arr = alloc_array(
        vm,
        items.len().max(4),
        ibex_heap::ElementsKind::PackedValues,
    )?;
    let r_arr = vm.push_root(Value::from_object(arr));
    let filled = items.iter().try_for_each(|item| {
        let s = vm.alloc_str(item.as_ref())?;
        let arr_live = vm.root_at(r_arr).as_ptr().unwrap();
        array_push(vm, arr_live, Value::from_string(s)).map(|_| ())
    });
    let out = vm.root_at(r_arr);
    vm.pop_roots(r_arr);
    filled.map(|()| out)
}

pub(crate) fn put_result(
    vm: &mut Vm,
    obj_root: usize,
    name: &str,
    value: Value,
) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern(name);
    let obj = vm.root_at(obj_root).as_ptr().unwrap();
    put_own_prop_unchecked(vm, obj, atom, value)
}

/// Create a plain object and let `fill` add its properties through the root index.
pub(crate) fn alloc_result(
    vm: &mut Vm,
    fill: impl FnOnce(&mut Vm, usize) -> Result<(), Value>,
) -> Result<Value, Value> {
    let op = vm.roots.intrinsics.object_proto;
    let obj =
        alloc_object_with_proto(vm, op, 6).map_err(|_| vm.make_range_error("Out of memory"))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    let filled = fill(vm, r_obj);
    let out = vm.root_at(r_obj);
    vm.pop_roots(r_obj);
    filled.map(|()| out)
}

fn fill_plural_rules_options(
    vm: &mut Vm,
    obj_root: usize,
    res: &ResolvedPluralRulesOptions,
    categories: &[&str],
) -> Result<(), OutOfMemory> {
    let kind = if res.ordinal { "ordinal" } else { "cardinal" };
    for (name, text) in [("locale", res.locale.as_str()), ("type", kind)] {
        let s = vm.alloc_str(text)?;
        put_result(vm, obj_root, name, Value::from_string(s))?;
    }
    for (name, digits) in [
        ("minimumFractionDigits", res.minimum_fraction_digits),
        ("maximumFractionDigits", res.maximum_fraction_digits),
    ] {
        put_result(vm, obj_root, name, Value::from_f64(digits.into()))?;
    }
    let list = alloc_string_array(vm, categories)?;
    put_result(vm, obj_root, "pluralCategories", list)
}

fn lookup_intl_proto(vm: &mut Vm, ctor_name: &str) -> HeapPtr32 {
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let a_intl = vm.roots.atoms.intern("Intl");
    let intl = get_prop_by_atom(vm, g, a_intl);
    if intl.is_object() {
        let a_ctor = vm.roots.atoms.intern(ctor_name);
        let ctor = get_prop_by_atom(vm, intl, a_ctor);
        if ctor.is_object() {
            let proto = get_prop_by_atom(vm, ctor, vm.wk.prototype);
            if let Some(p) = proto.as_ptr().filter(|_| proto.is_object()) {
                return p;
            }
        }
    }
    vm.roots.intrinsics.object_proto
}

pub(crate) fn format_number_locale(vm: &mut Vm, num: NumericVal, args: &[Value]) -> Result<Value, Value> {
    let (locales, opts) = read_args(vm, args, "NumberFormat", parse_nf_options)?;
    let nf = NumberFormatter::try_new(&locales, &vm.host_env, opts)
        .map_err(|e| intl_err_to_vm(vm, e))?;
    let key = vm.intl_state.insert_nf(nf);
    format_with(vm, &key, num)
}

fn format_with(vm: &mut Vm, key: &str, num: NumericVal) -> Result<Value, Value> {
    let out = match (vm.intl_state.get_or_rebuild_nf(key), num) {
        (Ok(f), NumericVal::Number(n)) => Ok(f.format(n)),
        (Ok(f), NumericVal::BigInt(n)) => f.format_integer(&n.to_radix_string(10)),
        (Err(e), _) => Err(e),
    }
    .map_err(|e| intl_err_to_vm(vm, e))?;
    let p = vm
        .alloc_str(&out)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

// @ref LLP 0019.003#3-built-in-identity-and-discovery — keep the formatter's
// named zone independent of later TZ changes. Its cached ICU calendar uses
// UTC, with the offset for each supplied instant applied just before format.
#[cfg(feature = "host-time-zone")]
fn calendar_zone(
    vm: &Vm,
    opts: &mut DateTimeFormatOptions,
) -> Option<std::sync::Arc<dyn crate::host::TimeZone>> {
    let zone = vm.host_env.time_zone.as_ref()?.current();
    let selected = match opts.time_zone.as_deref() {
        None => zone,
        Some(name) if ibex_intl::resolve_time_zone(Some(name), 0).is_ok() => return None,
        Some(name) => zone.lookup(name)?,
    };
    opts.time_zone = Some("UTC".into());
    Some(selected)
}

#[cfg(feature = "host-time-zone")]
fn formatter_zone(vm: &mut Vm, this: Value) -> Option<String> {
    let atom = vm.roots.atoms.lookup_internal("\0@intl_dtf_zone")?;
    let name = get_prop_by_atom(vm, this, atom);
    name.is_string().then(|| vm.format_value(name))
}

/// The host gives the offset, or else the formatter has a fixed one.
fn format_date(f: &DateTimeFormatter, ms: f64, offset: Option<i32>) -> Result<String, String> {
    match offset {
        Some(offset) => f.format_with_offset(ms, offset),
        None => f.format(ms),
    }
}

pub(crate) fn format_date_locale(
    vm: &mut Vm,
    ms: f64,
    args: &[Value],
    mode: LocaleDateMode,
) -> Result<Value, Value> {
    let (locales, mut opts) = read_args(vm, args, "DateTimeFormat", parse_dtf_options)?;
    #[cfg(feature = "host-time-zone")]
    let offset = calendar_zone(vm, &mut opts).map(|zone| zone.offset_seconds(ms as i64));
    #[cfg(not(feature = "host-time-zone"))]
    let offset = None;
    let has_any = opts.date_style.is_some()
        || opts.time_style.is_some()
        || opts.year.is_some()
        || opts.month.is_some()
        || opts.day.is_some()
        || opts.hour.is_some()
        || opts.minute.is_some()
        || opts.second.is_some();
    if !has_any {
        match mode {
            LocaleDateMode::DateTime => {
                opts.year = Some("numeric".to_string());
                opts.month = Some("numeric".to_string());
                opts.day = Some("numeric".to_string());
                opts.hour = Some("numeric".to_string());
                opts.minute = Some("numeric".to_string());
                opts.second = Some("numeric".to_string());
            }
            LocaleDateMode::DateOnly => {
                // Default DateTimeFormat gives numeric 4-digit year/month/day (e.g. "1/15/2025")
            }
            LocaleDateMode::TimeOnly => {
                opts.time_style = Some(StyleLength::Medium);
            }
        }
    }
    let dtf = DateTimeFormatter::try_new(
        &locales,
        &vm.host_env,
        vm.host_env.tz_offset_minutes,
        opts,
    )
    .map_err(|e| intl_err_to_vm(vm, e))?;
    let key = vm.intl_state.insert_dtf(dtf);
    let out = match vm.intl_state.get_or_rebuild_dtf(&key) {
        Ok(f) => format_date(f, ms, offset).map_err(|e| vm.make_range_error(&e))?,
        Err(e) => return Err(intl_err_to_vm(vm, e)),
    };
    let p = vm
        .alloc_str(&out)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

fn attach_bound_format(
    vm: &mut Vm,
    obj_root: usize,
    proto_root: usize,
    fallback_id: BuiltinId,
) -> Result<(), Value> {
    let a_fmt = vm.roots.atoms.intern("format");
    let proto_v = vm.root_at(proto_root);
    let proto_fn = get_prop_by_atom(vm, proto_v, a_fmt);
    let target_v = if proto_fn.is_object() {
        proto_fn
    } else {
        let nf = alloc_native_fn(vm, fallback_id as u32, "format", 1)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
        Value::from_object(nf)
    };
    let r_target = vm.push_root(target_v);
    let bound = alloc_native_fn(
        vm,
        BuiltinId::BoundCallback as u32,
        "bound format",
        u32::MAX,
    )
    .map_err(|_| {
        vm.pop_roots(r_target);
        vm.make_range_error("Out of memory")
    })?;
    let target_live = vm.root_at(r_target);
    let obj_live = vm.root_at(obj_root);
    vm.attach_bound_callback(
        bound,
        BoundCallback::BoundFn {
            target: target_live,
            this_arg: obj_live,
            preset_args: Vec::new(),
        },
    );
    let obj_ptr = vm.root_at(obj_root).as_ptr().unwrap();
    let res = put_own_prop_unchecked(vm, obj_ptr, a_fmt, Value::from_object(bound))
        .map_err(|_| vm.make_range_error("Out of memory"));
    vm.pop_roots(r_target);
    res
}

pub(crate) fn put_str_prop(
    vm: &mut Vm,
    obj_root: usize,
    key: &str,
    val: &str,
) -> Result<(), Value> {
    let s = vm
        .alloc_str(val)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let atom = if key.starts_with('\0') {
        vm.roots.atoms.intern_internal(key)
    } else {
        vm.roots.atoms.intern(key)
    };
    let ptr = vm.root_at(obj_root).as_ptr().unwrap();
    put_own_prop_unchecked(vm, ptr, atom, Value::from_string(s))
        .map_err(|_| vm.make_range_error("Out of memory"))
}

/// The items of a list as UTF-16, because a JavaScript string can hold lone surrogates.
#[derive(Default)]
struct ListItems {
    units: Vec<u16>,
    /// Where each item ends in `units`.
    ends: Vec<usize>,
}

impl ListItems {
    fn get(&self, index: usize) -> &[u16] {
        let start = index.checked_sub(1).map_or(0, |prev| self.ends[prev]);
        &self.units[start..self.ends[index]]
    }
}

/// ECMA-402 `StringListFromIterable`.
fn collect_list_items(vm: &mut Vm, iterable: Value) -> Result<ListItems, Value> {
    /// The end offset of an item and the literal text after it.
    const ITEM_BYTES: usize = 16;
    let mut items = ListItems::default();
    if iterable.is_undefined() {
        return Ok(items);
    }
    let mut charged = 0;
    for_each_iterated(vm, iterable, &mut |vm, item, i| {
        if !item.is_string() {
            return Err(vm.make_type_error("Intl.ListFormat items must be strings"));
        }
        append_utf16_units(vm, item, &mut items.units)?;
        items.ends.push(items.units.len());
        let text_bytes = items.units.len() * size_of::<u16>();
        if text_bytes + items.ends.len() * ITEM_BYTES > vm.heap.max_heap_bytes {
            vm.state.status = crate::abi::DISPATCH_OOM;
            return Err(Value::UNDEFINED);
        }
        // One unit for each item, and the rate of `Array.prototype.join` for the text.
        let due = i + text_bytes / JOIN_BYTES_PER_FUEL - charged;
        if due >= 1024 {
            vm.charge_synchronous_fuel(due as u64)
                .map_err(|_| Value::UNDEFINED)?;
            charged += due;
        }
        Ok(())
    })?;
    Ok(items)
}

fn join_list(vm: &mut Vm, items: &ListItems, literals: &ListLiterals) -> Result<Value, Value> {
    let mut out: Vec<u16> = literals.before().encode_utf16().collect();
    for i in 0..items.ends.len() {
        out.extend_from_slice(items.get(i));
        out.extend(literals.after(i).encode_utf16());
    }
    alloc_utf16_units(vm, &out).map(Value::from_string)
}

/// The array of `{ type, value }` objects that `formatToParts` returns.
fn list_parts(vm: &mut Vm, items: &ListItems, literals: &ListLiterals) -> Result<Value, Value> {
    let arr = alloc_array(vm, 4, ibex_heap::ElementsKind::PackedValues)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let r_arr = vm.push_root(Value::from_object(arr));
    let filled = push_literal(vm, r_arr, literals.before()).and_then(|()| {
        (0..items.ends.len()).try_for_each(|i| {
            push_part(vm, r_arr, "element", items.get(i))?;
            push_literal(vm, r_arr, literals.after(i))
        })
    });
    let out = vm.root_at(r_arr);
    vm.pop_roots(r_arr);
    filled.map(|()| out)
}

/// An empty literal has no part.
fn push_literal(vm: &mut Vm, arr_root: usize, text: &str) -> Result<(), Value> {
    if text.is_empty() {
        return Ok(());
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    push_part(vm, arr_root, "literal", &units)
}

fn push_part(vm: &mut Vm, arr_root: usize, kind: &str, text: &[u16]) -> Result<(), Value> {
    let part = alloc_result(vm, |vm, r| {
        put_str_prop(vm, r, "type", kind)?;
        let value = alloc_utf16_units(vm, text)?;
        put_result(vm, r, "value", Value::from_string(value))
            .map_err(|_| vm.make_range_error("Out of memory"))
    })?;
    let arr = vm.root_at(arr_root).as_ptr().unwrap();
    array_push(vm, arr, part)
        .map(|_| ())
        .map_err(|_| vm.make_range_error("Out of memory"))
}

pub(crate) fn dispatch_intl(
    vm: &mut Vm,
    id: BuiltinId,
    this: Value,
    args: &[Value],
) -> Result<Value, Value> {
    match id {
        BuiltinId::IntlGetCanonicalLocales => {
            let locales = vm.push_root(args.first().copied().unwrap_or(Value::UNDEFINED));
            let requested = extract_locale_list(vm, locales);
            vm.pop_roots(locales);
            let canonical =
                get_canonical_locales(&requested?).map_err(|e| vm.make_range_error(&e))?;
            alloc_string_array(vm, &canonical).map_err(|_| vm.make_range_error("Out of memory"))
        }
        BuiltinId::IntlSupportedLocalesOf => {
            let (requested, ()) = read_args(vm, args, "supportedLocalesOf", |_, _| Ok(()))?;
            let supported = supported_locales(&requested).map_err(|e| vm.make_range_error(&e))?;
            alloc_string_array(vm, &supported).map_err(|_| vm.make_range_error("Out of memory"))
        }
        BuiltinId::IntlNumberFormatCtor => {
            let (locales, opts) = read_args(vm, args, "NumberFormat", parse_nf_options)?;
            let nf = NumberFormatter::try_new(&locales, &vm.host_env, opts)
                .map_err(|e| intl_err_to_vm(vm, e))?;
            let key = vm.intl_state.insert_nf(nf);
            let proto = lookup_intl_proto(vm, "NumberFormat");
            let r_proto = vm.push_root(Value::from_object(proto));
            let obj = alloc_object_with_proto(vm, vm.root_at(r_proto).as_ptr().unwrap(), 4)
                .map_err(|_| {
                    vm.pop_roots(r_proto);
                    vm.make_range_error("Out of memory")
                })?;
            let r_obj = vm.push_root(Value::from_object(obj));
            if let Err(e) = put_str_prop(vm, r_obj, "\0@intl_nf_spec", &key) {
                vm.pop_roots(r_proto);
                return Err(e);
            }
            if let Err(e) =
                attach_bound_format(vm, r_obj, r_proto, BuiltinId::IntlNumberFormatFormat)
            {
                vm.pop_roots(r_proto);
                return Err(e);
            }
            let out = vm.root_at(r_obj);
            vm.pop_roots(r_proto);
            Ok(out)
        }
        BuiltinId::IntlNumberFormatFormat => {
            let a_spec = vm.roots.atoms.intern_internal("\0@intl_nf_spec");
            let spec_v = get_prop_by_atom(vm, this, a_spec);
            if !spec_v.is_string() {
                return Err(vm.make_type_error("this is not an Intl.NumberFormat object"));
            }
            let key = vm.format_value(spec_v);
            let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
            let val = to_numeric(vm, arg)?;
            format_with(vm, &key, val)
        }
        BuiltinId::IntlNumberFormatResolvedOptions => {
            let a_spec = vm.roots.atoms.intern_internal("\0@intl_nf_spec");
            let spec_v = get_prop_by_atom(vm, this, a_spec);
            if !spec_v.is_string() {
                return Err(vm.make_type_error("this is not an Intl.NumberFormat object"));
            }
            let key = vm.format_value(spec_v);
            let res = match vm.intl_state.get_or_rebuild_nf(&key) {
                Ok(f) => f.resolved_options().clone(),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            let op = vm.roots.intrinsics.object_proto;
            let obj = alloc_object_with_proto(vm, op, 8)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            let r = vm.push_root(Value::from_object(obj));
            put_str_prop(vm, r, "locale", &res.locale)?;
            put_str_prop(vm, r, "style", res.style.as_str())?;
            if let Some(ref cur) = res.currency {
                put_str_prop(vm, r, "currency", cur)?;
            }
            let a_ug = vm.roots.atoms.intern("useGrouping");
            put_own_prop_unchecked(
                vm,
                vm.root_at(r).as_ptr().unwrap(),
                a_ug,
                Value::from_bool(res.use_grouping),
            )
            .map_err(|_| vm.make_range_error("Out of memory"))?;
            let a_min = vm.roots.atoms.intern("minimumFractionDigits");
            put_own_prop_unchecked(
                vm,
                vm.root_at(r).as_ptr().unwrap(),
                a_min,
                Value::from_f64(res.minimum_fraction_digits as f64),
            )
            .map_err(|_| vm.make_range_error("Out of memory"))?;
            let a_max = vm.roots.atoms.intern("maximumFractionDigits");
            put_own_prop_unchecked(
                vm,
                vm.root_at(r).as_ptr().unwrap(),
                a_max,
                Value::from_f64(res.maximum_fraction_digits as f64),
            )
            .map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(r);
            vm.pop_roots(r);
            Ok(out)
        }
        BuiltinId::IntlDateTimeFormatCtor => {
            let (locales, opts) = read_args(vm, args, "DateTimeFormat", parse_dtf_options)?;
            #[cfg(feature = "host-time-zone")]
            let (opts, zone) = {
                let mut opts = opts;
                let zone = calendar_zone(vm, &mut opts);
                (opts, zone)
            };
            let dtf = DateTimeFormatter::try_new(
                &locales,
                &vm.host_env,
                vm.host_env.tz_offset_minutes,
                opts,
            )
            .map_err(|e| intl_err_to_vm(vm, e))?;
            let key = vm.intl_state.insert_dtf(dtf);
            let proto = lookup_intl_proto(vm, "DateTimeFormat");
            let r_proto = vm.push_root(Value::from_object(proto));
            let obj = alloc_object_with_proto(vm, vm.root_at(r_proto).as_ptr().unwrap(), 4)
                .map_err(|_| {
                    vm.pop_roots(r_proto);
                    vm.make_range_error("Out of memory")
                })?;
            let r_obj = vm.push_root(Value::from_object(obj));
            if let Err(e) = put_str_prop(vm, r_obj, "\0@intl_dtf_spec", &key) {
                vm.pop_roots(r_proto);
                return Err(e);
            }
            #[cfg(feature = "host-time-zone")]
            if let Some(zone) = zone
                && let Err(e) = put_str_prop(vm, r_obj, "\0@intl_dtf_zone", zone.name())
            {
                vm.pop_roots(r_proto);
                return Err(e);
            }
            if let Err(e) =
                attach_bound_format(vm, r_obj, r_proto, BuiltinId::IntlDateTimeFormatFormat)
            {
                vm.pop_roots(r_proto);
                return Err(e);
            }
            let out = vm.root_at(r_obj);
            vm.pop_roots(r_proto);
            Ok(out)
        }
        BuiltinId::IntlDateTimeFormatFormat => {
            let a_spec = vm.roots.atoms.intern_internal("\0@intl_dtf_spec");
            let spec_v = get_prop_by_atom(vm, this, a_spec);
            if !spec_v.is_string() {
                return Err(vm.make_type_error("this is not an Intl.DateTimeFormat object"));
            }
            let key = vm.format_value(spec_v);
            #[cfg(feature = "host-time-zone")]
            let zone_name = formatter_zone(vm, this);
            let ms = match args.first().copied() {
                None => vm.host_env.clock.now_ms() as f64,
                Some(v) if v.is_undefined() => vm.host_env.clock.now_ms() as f64,
                Some(v) => to_number(vm, v)?,
            };
            #[cfg(feature = "host-time-zone")]
            let offset = if let Some(name) = zone_name {
                let current = vm.host_env.time_zone.as_ref().map(|z| z.current());
                let zone = current
                    .and_then(|z| {
                        if z.name() == name {
                            Some(z)
                        } else {
                            z.lookup(&name)
                        }
                    })
                    .ok_or_else(|| vm.make_range_error("Unknown time zone"))?;
                Some(zone.offset_seconds(ms as i64))
            } else {
                None
            };
            #[cfg(not(feature = "host-time-zone"))]
            let offset = None;
            let s = match vm.intl_state.get_or_rebuild_dtf(&key) {
                Ok(f) => format_date(f, ms, offset),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            }
            .map_err(|e| vm.make_range_error(&e))?;
            let p = vm
                .alloc_str(&s)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(p))
        }
        BuiltinId::IntlDateTimeFormatResolvedOptions => {
            let a_spec = vm.roots.atoms.intern_internal("\0@intl_dtf_spec");
            let spec_v = get_prop_by_atom(vm, this, a_spec);
            if !spec_v.is_string() {
                return Err(vm.make_type_error("this is not an Intl.DateTimeFormat object"));
            }
            let key = vm.format_value(spec_v);
            #[cfg(feature = "host-time-zone")]
            let zone = formatter_zone(vm, this);
            let res = match vm.intl_state.get_or_rebuild_dtf(&key) {
                Ok(f) => f.resolved_options().clone(),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            let op = vm.roots.intrinsics.object_proto;
            let obj = alloc_object_with_proto(vm, op, 10)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            let r = vm.push_root(Value::from_object(obj));
            put_str_prop(vm, r, "locale", &res.locale)?;
            put_str_prop(vm, r, "calendar", &res.calendar)?;
            let time_zone = &res.time_zone;
            #[cfg(feature = "host-time-zone")]
            let time_zone = zone.as_ref().unwrap_or(time_zone);
            put_str_prop(vm, r, "timeZone", time_zone)?;
            if let Some(ds) = res.date_style {
                put_str_prop(vm, r, "dateStyle", ds.as_str())?;
            }
            if let Some(ts) = res.time_style {
                put_str_prop(vm, r, "timeStyle", ts.as_str())?;
            }
            for (k, v) in [
                ("year", &res.year),
                ("month", &res.month),
                ("day", &res.day),
                ("hour", &res.hour),
                ("minute", &res.minute),
                ("second", &res.second),
            ] {
                if let Some(s) = v {
                    put_str_prop(vm, r, k, s)?;
                }
            }
            let out = vm.root_at(r);
            vm.pop_roots(r);
            Ok(out)
        }
        BuiltinId::IntlPluralRulesCtor => {
            let (locales, opts) = read_args(vm, args, "PluralRules", parse_pr_options)?;
            let rules = PluralSelector::try_new(&locales, &vm.host_env, opts)
                .map_err(|e| intl_err_to_vm(vm, e))?;
            let key = vm.intl_state.insert_pr(rules);
            alloc_instance(vm, "PluralRules", PR_SPEC, &key)
        }
        BuiltinId::IntlPluralRulesSelect => {
            let key = instance_key(vm, this, "PluralRules", PR_SPEC)?;
            let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
            let val = to_number(vm, arg)?;
            let category = match vm.intl_state.get_or_rebuild_pr(&key) {
                Ok(rules) => rules.select(val),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            let p = vm
                .alloc_str(category)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(p))
        }
        BuiltinId::IntlPluralRulesResolvedOptions => {
            let key = instance_key(vm, this, "PluralRules", PR_SPEC)?;
            let (res, categories) = match vm.intl_state.get_or_rebuild_pr(&key) {
                Ok(rules) => (
                    rules.resolved_options().clone(),
                    rules.categories().collect::<Vec<_>>(),
                ),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            alloc_result(vm, |vm, r| {
                fill_plural_rules_options(vm, r, &res, &categories)
                    .map_err(|_| vm.make_range_error("Out of memory"))
            })
        }
        BuiltinId::IntlListFormatCtor => {
            // The other constructors accept a primitive value and convert it to an object.
            if args
                .get(1)
                .is_some_and(|v| !v.is_undefined() && !v.is_object())
            {
                return Err(vm.make_type_error("Intl.ListFormat options must be an object"));
            }
            let (locales, opts) = read_args(vm, args, "ListFormat", parse_lf_options)?;
            let list = ListJoiner::try_new(&locales, &vm.host_env, opts)
                .map_err(|e| intl_err_to_vm(vm, e))?;
            let key = vm.intl_state.insert_lf(list);
            alloc_instance(vm, "ListFormat", LF_SPEC, &key)
        }
        BuiltinId::IntlListFormatFormat | BuiltinId::IntlListFormatFormatToParts => {
            let key = instance_key(vm, this, "ListFormat", LF_SPEC)?;
            let items = collect_list_items(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let count = items.ends.len();
            let last = count.checked_sub(1).map_or(&[][..], |i| items.get(i));
            let literals = match vm.intl_state.get_or_rebuild_lf(&key) {
                Ok(list) => list.literals(count, &String::from_utf16_lossy(last)),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            if id == BuiltinId::IntlListFormatFormat {
                join_list(vm, &items, &literals)
            } else {
                list_parts(vm, &items, &literals)
            }
        }
        BuiltinId::IntlListFormatResolvedOptions => {
            let key = instance_key(vm, this, "ListFormat", LF_SPEC)?;
            let res = match vm.intl_state.get_or_rebuild_lf(&key) {
                Ok(list) => list.resolved_options().clone(),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            alloc_result(vm, |vm, r| {
                put_str_prop(vm, r, "locale", &res.locale)?;
                put_str_prop(vm, r, "type", res.kind.as_str())?;
                put_str_prop(vm, r, "style", res.style.as_str())
            })
        }
        _ => Err(vm.make_type_error("unsupported Intl builtin")),
    }
}
