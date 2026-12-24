//! Opt-in `Intl` realm bridge (`--features intl`), wiring pure-Rust `ibex-intl` (`icu4x`)
//! into `ibex-vm` with deterministic `HostEnv` default locale and time zone.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — opt-in pure-Rust icu4x Intl bridge

use crate::array::{alloc_array, array_get, array_push};
use crate::builtins::BuiltinId;
use crate::intrinsics::def_prop_attrs;
use crate::object::{
    alloc_native_fn, alloc_object_with_proto, get_prop_by_atom, put_own_prop_unchecked,
    read_own_slot, value_to_number,
};
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, CellKind, OutOfMemory};
use ibex_intl::{
    DateTimeFormatOptions, DateTimeFormatter, IntlError, NumberFormatOptions, NumberFormatter,
    NumberStyle, PluralRulesOptions, PluralSelector, ResolvedPluralRulesOptions, StyleLength,
    get_canonical_locales,
};
use ibex_value::{HeapPtr32, Value};

/// Maximum number of cached `icu4x` formatters per kind on a `Vm`. Keeps host memory
/// strictly bounded even if guest code creates thousands of distinct formatters.
pub const MAX_INTL_CACHE: usize = 64;

/// Formatters keyed by the spec string that each JS object stores, most recently used last.
/// An evicted or snapshot-restored formatter is rebuilt from its key.
struct FormatterCache<T>(Vec<(String, T)>);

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

    fn get_or_rebuild(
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
}

impl IntlState {
    pub fn cache_len(&self) -> (usize, usize, usize) {
        (
            self.nf_cache.0.len(),
            self.dtf_cache.0.len(),
            self.pr_cache.0.len(),
        )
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
}

fn intl_err_to_vm(vm: &mut Vm, err: IntlError) -> Value {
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

fn def_method(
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

/// Register `globalThis.Intl` (`getCanonicalLocales`, `NumberFormat`, `DateTimeFormat`,
/// `PluralRules`).
pub fn init_intl_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let intl_obj = alloc_object_with_proto(vm, op, 6)?;
    let r_intl = vm.push_root(Value::from_object(intl_obj));

    let op = vm.roots.intrinsics.object_proto;
    let nf_proto = alloc_object_with_proto(vm, op, 4)?;
    let r_nfp = vm.push_root(Value::from_object(nf_proto));
    def_method(
        vm,
        vm.root_at(r_nfp).as_ptr().unwrap(),
        "format",
        BuiltinId::IntlNumberFormatFormat,
    )?;
    def_method(
        vm,
        vm.root_at(r_nfp).as_ptr().unwrap(),
        "resolvedOptions",
        BuiltinId::IntlNumberFormatResolvedOptions,
    )?;
    let nf_ctor = alloc_native_fn(
        vm,
        BuiltinId::IntlNumberFormatCtor as u32,
        "NumberFormat",
        0,
    )?;
    let r_nfc = vm.push_root(Value::from_object(nf_ctor));
    let nfp_v = vm.root_at(r_nfp);
    def_member(vm, vm.root_at(r_nfc).as_ptr().unwrap(), "prototype", nfp_v)?;
    let nfc_v = vm.root_at(r_nfc);
    def_member(
        vm,
        vm.root_at(r_nfp).as_ptr().unwrap(),
        "constructor",
        nfc_v,
    )?;

    let op = vm.roots.intrinsics.object_proto;
    let dtf_proto = alloc_object_with_proto(vm, op, 4)?;
    let r_dtfp = vm.push_root(Value::from_object(dtf_proto));
    def_method(
        vm,
        vm.root_at(r_dtfp).as_ptr().unwrap(),
        "format",
        BuiltinId::IntlDateTimeFormatFormat,
    )?;
    def_method(
        vm,
        vm.root_at(r_dtfp).as_ptr().unwrap(),
        "resolvedOptions",
        BuiltinId::IntlDateTimeFormatResolvedOptions,
    )?;
    let dtf_ctor = alloc_native_fn(
        vm,
        BuiltinId::IntlDateTimeFormatCtor as u32,
        "DateTimeFormat",
        0,
    )?;
    let r_dtfc = vm.push_root(Value::from_object(dtf_ctor));
    let dtfp_v = vm.root_at(r_dtfp);
    def_member(
        vm,
        vm.root_at(r_dtfc).as_ptr().unwrap(),
        "prototype",
        dtfp_v,
    )?;
    let dtfc_v = vm.root_at(r_dtfc);
    def_member(
        vm,
        vm.root_at(r_dtfp).as_ptr().unwrap(),
        "constructor",
        dtfc_v,
    )?;

    let op = vm.roots.intrinsics.object_proto;
    let pr_proto = alloc_object_with_proto(vm, op, 4)?;
    let r_prp = vm.push_root(Value::from_object(pr_proto));
    for (name, id) in [
        ("select", BuiltinId::IntlPluralRulesSelect),
        ("resolvedOptions", BuiltinId::IntlPluralRulesResolvedOptions),
    ] {
        def_method(vm, vm.root_at(r_prp).as_ptr().unwrap(), name, id)?;
    }
    let pr_ctor = alloc_native_fn(vm, BuiltinId::IntlPluralRulesCtor as u32, "PluralRules", 0)?;
    let r_prc = vm.push_root(Value::from_object(pr_ctor));
    let prp_v = vm.root_at(r_prp);
    def_member(vm, vm.root_at(r_prc).as_ptr().unwrap(), "prototype", prp_v)?;
    let prc_v = vm.root_at(r_prc);
    def_member(
        vm,
        vm.root_at(r_prp).as_ptr().unwrap(),
        "constructor",
        prc_v,
    )?;

    let intl_ptr = vm.root_at(r_intl).as_ptr().unwrap();
    def_method(
        vm,
        intl_ptr,
        "getCanonicalLocales",
        BuiltinId::IntlGetCanonicalLocales,
    )?;
    let nfc_v = vm.root_at(r_nfc);
    def_member(
        vm,
        vm.root_at(r_intl).as_ptr().unwrap(),
        "NumberFormat",
        nfc_v,
    )?;
    let dtfc_v = vm.root_at(r_dtfc);
    def_member(
        vm,
        vm.root_at(r_intl).as_ptr().unwrap(),
        "DateTimeFormat",
        dtfc_v,
    )?;
    let prc_v = vm.root_at(r_prc);
    def_member(
        vm,
        vm.root_at(r_intl).as_ptr().unwrap(),
        "PluralRules",
        prc_v,
    )?;

    let intl_v = vm.root_at(r_intl);
    let g = vm.roots.intrinsics.global_obj;
    def_member(vm, g, "Intl", intl_v)?;

    vm.pop_roots(r_intl);
    Ok(())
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
    for name in ["NumberFormat", "DateTimeFormat", "PluralRules"] {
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

fn extract_locale_list(vm: &mut Vm, arg: Option<Value>) -> Result<Vec<String>, Value> {
    let Some(v) = arg else {
        return Ok(Vec::new());
    };
    if v.is_undefined() {
        return Ok(Vec::new());
    }
    if v.is_string() {
        return Ok(vec![vm.format_value(v)]);
    }
    if !v.is_object() {
        return Err(vm.make_type_error("Locales argument must be a string or array of strings"));
    }
    let a_len = vm.wk.length;
    let len_v = get_prop_by_atom(vm, v, a_len);
    let len = value_to_number(vm, len_v).max(0.0) as usize;
    let mut out = Vec::with_capacity(len.min(32));
    for i in 0..len {
        let elem = read_index(vm, v, i);
        if !elem.is_string() {
            return Err(vm.make_type_error("Language ID should be string or object"));
        }
        out.push(vm.format_value(elem));
    }
    Ok(out)
}

fn read_index(vm: &mut Vm, receiver: Value, idx: usize) -> Value {
    if let Some(ptr) = receiver.as_ptr().filter(|_| receiver.is_object()) {
        let kind = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CellHeader)).kind() };
        if kind == Some(CellKind::Array) {
            return array_get(vm, ptr, idx);
        }
    }
    let key = idx.to_string();
    let atom = vm.roots.atoms.intern(&key);
    get_prop_by_atom(vm, receiver, atom)
}

fn opt_str_prop(vm: &mut Vm, opts: Value, name: &str) -> Option<String> {
    if !opts.is_object() {
        return None;
    }
    let atom = vm.roots.atoms.intern(name);
    let v = get_prop_by_atom(vm, opts, atom);
    if v.is_undefined() {
        None
    } else {
        Some(vm.format_value(v))
    }
}

fn opt_bool_prop(vm: &mut Vm, opts: Value, name: &str) -> Option<bool> {
    if !opts.is_object() {
        return None;
    }
    let atom = vm.roots.atoms.intern(name);
    let v = get_prop_by_atom(vm, opts, atom);
    if v.is_undefined() {
        None
    } else if v.is_bool() {
        Some(v == Value::TRUE)
    } else if v.is_null() {
        Some(false)
    } else if let Some(n) = v.as_f64() {
        Some(n != 0.0 && !n.is_nan())
    } else if v.is_string() {
        Some(!vm.format_value(v).is_empty())
    } else {
        Some(true)
    }
}

fn opt_u8_prop(vm: &mut Vm, opts: Value, name: &str) -> Result<Option<u8>, Value> {
    if !opts.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(name);
    let v = get_prop_by_atom(vm, opts, atom);
    if v.is_undefined() {
        return Ok(None);
    }
    let n = value_to_number(vm, v);
    if !n.is_finite() || !(0.0..=20.0).contains(&n) {
        return Err(vm.make_range_error(&format!("{name} value is out of range")));
    }
    Ok(Some(n.floor() as u8))
}

fn parse_nf_options(vm: &mut Vm, opts_val: Option<Value>) -> Result<NumberFormatOptions, Value> {
    let Some(opts) = opts_val else {
        return Ok(NumberFormatOptions::default());
    };
    if opts.is_undefined() {
        return Ok(NumberFormatOptions::default());
    }
    if !opts.is_object() {
        return Err(vm.make_type_error("Intl.NumberFormat options must be an object"));
    }
    let style = match opt_str_prop(vm, opts, "style").as_deref() {
        None | Some("decimal") => NumberStyle::Decimal,
        Some("currency") => NumberStyle::Currency,
        Some("percent") => NumberStyle::Percent,
        Some(other) => {
            return Err(vm.make_range_error(&format!(
                "Value {other:?} out of range for Intl.NumberFormat options property style"
            )));
        }
    };
    let currency = opt_str_prop(vm, opts, "currency");
    let use_grouping = opt_bool_prop(vm, opts, "useGrouping");
    let minimum_fraction_digits = opt_u8_prop(vm, opts, "minimumFractionDigits")?;
    let maximum_fraction_digits = opt_u8_prop(vm, opts, "maximumFractionDigits")?;
    Ok(NumberFormatOptions {
        style,
        currency,
        use_grouping,
        minimum_fraction_digits,
        maximum_fraction_digits,
    })
}

fn parse_dtf_options(vm: &mut Vm, opts_val: Option<Value>) -> Result<DateTimeFormatOptions, Value> {
    let Some(opts) = opts_val else {
        return Ok(DateTimeFormatOptions::default());
    };
    if opts.is_undefined() {
        return Ok(DateTimeFormatOptions::default());
    }
    if !opts.is_object() {
        return Err(vm.make_type_error("Intl.DateTimeFormat options must be an object"));
    }
    let date_style = match opt_str_prop(vm, opts, "dateStyle") {
        Some(s) => Some(StyleLength::parse(&s).map_err(|e| vm.make_range_error(&e))?),
        None => None,
    };
    let time_style = match opt_str_prop(vm, opts, "timeStyle") {
        Some(s) => Some(StyleLength::parse(&s).map_err(|e| vm.make_range_error(&e))?),
        None => None,
    };
    Ok(DateTimeFormatOptions {
        date_style,
        time_style,
        year: opt_str_prop(vm, opts, "year"),
        month: opt_str_prop(vm, opts, "month"),
        day: opt_str_prop(vm, opts, "day"),
        hour: opt_str_prop(vm, opts, "hour"),
        minute: opt_str_prop(vm, opts, "minute"),
        second: opt_str_prop(vm, opts, "second"),
        time_zone: opt_str_prop(vm, opts, "timeZone"),
    })
}

fn parse_pr_options(vm: &mut Vm, opts_root: usize) -> Result<PluralRulesOptions, Value> {
    if vm.root_at(opts_root).is_null() {
        return Err(vm.make_type_error("Intl.PluralRules options must be an object"));
    }
    let kind = opt_str_prop(vm, vm.root_at(opts_root), "type");
    let ordinal = match kind.as_deref() {
        None | Some("cardinal") => false,
        Some("ordinal") => true,
        Some(other) => {
            return Err(vm.make_range_error(&format!(
                "Value {other:?} out of range for Intl.PluralRules options property type"
            )));
        }
    };
    Ok(PluralRulesOptions {
        ordinal,
        minimum_fraction_digits: opt_u8_prop(vm, vm.root_at(opts_root), "minimumFractionDigits")?,
        maximum_fraction_digits: opt_u8_prop(vm, vm.root_at(opts_root), "maximumFractionDigits")?,
    })
}

/// Read the spec string from `this` itself, as an internal slot: a Proxy or an object that
/// inherits from a `PluralRules` instance is not a valid receiver, and no guest code runs.
fn plural_rules_key(vm: &mut Vm, this: Value) -> Result<String, Value> {
    let a_spec = vm.roots.atoms.intern_internal("\0@intl_pr_spec");
    if let Some(ptr) = this.as_ptr().filter(|_| this.is_object()) {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if hdr.kind() == Some(CellKind::Object)
            && let Some(desc) = vm.shapes.lookup(hdr.extra, a_spec)
        {
            let spec = read_own_slot(vm, ptr, desc.slot);
            return Ok(vm.format_value(spec));
        }
    }
    Err(vm.make_type_error("this is not an Intl.PluralRules object"))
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

fn put_result(vm: &mut Vm, obj_root: usize, name: &str, value: Value) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern(name);
    let obj = vm.root_at(obj_root).as_ptr().unwrap();
    put_own_prop_unchecked(vm, obj, atom, value)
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

pub(crate) fn format_number_locale(vm: &mut Vm, num: f64, args: &[Value]) -> Result<Value, Value> {
    let locales = extract_locale_list(vm, args.first().copied())?;
    let opts = parse_nf_options(vm, args.get(1).copied())?;
    let nf = NumberFormatter::try_new(&locales, &vm.host_env.default_locale, opts)
        .map_err(|e| intl_err_to_vm(vm, e))?;
    let key = vm.intl_state.insert_nf(nf);
    let out = match vm.intl_state.get_or_rebuild_nf(&key) {
        Ok(f) => f.format(num),
        Err(e) => return Err(intl_err_to_vm(vm, e)),
    };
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

pub(crate) fn format_date_locale(
    vm: &mut Vm,
    ms: f64,
    args: &[Value],
    mode: LocaleDateMode,
) -> Result<Value, Value> {
    let locales = extract_locale_list(vm, args.first().copied())?;
    let mut opts = parse_dtf_options(vm, args.get(1).copied())?;
    #[cfg(feature = "host-time-zone")]
    let ms = match calendar_zone(vm, &mut opts) {
        Some(zone) => ms + f64::from(zone.offset_seconds(ms as i64)) * 1000.0,
        None => ms,
    };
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
        &vm.host_env.default_locale,
        vm.host_env.tz_offset_minutes,
        opts,
    )
    .map_err(|e| intl_err_to_vm(vm, e))?;
    let key = vm.intl_state.insert_dtf(dtf);
    let out = match vm.intl_state.get_or_rebuild_dtf(&key) {
        Ok(f) => f.format(ms).map_err(|e| vm.make_range_error(&e))?,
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

fn put_str_prop(vm: &mut Vm, obj_root: usize, key: &str, val: &str) -> Result<(), Value> {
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

pub(crate) fn dispatch_intl(
    vm: &mut Vm,
    id: BuiltinId,
    this: Value,
    args: &[Value],
) -> Result<Value, Value> {
    match id {
        BuiltinId::IntlGetCanonicalLocales => {
            let req = extract_locale_list(vm, args.first().copied())?;
            let canonical = get_canonical_locales(&req).map_err(|e| vm.make_range_error(&e))?;
            alloc_string_array(vm, &canonical).map_err(|_| vm.make_range_error("Out of memory"))
        }
        BuiltinId::IntlNumberFormatCtor => {
            let locales = extract_locale_list(vm, args.first().copied())?;
            let opts = parse_nf_options(vm, args.get(1).copied())?;
            let nf = NumberFormatter::try_new(&locales, &vm.host_env.default_locale, opts)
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
            let val = value_to_number(vm, args.first().copied().unwrap_or(Value::UNDEFINED));
            let s = match vm.intl_state.get_or_rebuild_nf(&key) {
                Ok(f) => f.format(val),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            let p = vm
                .alloc_str(&s)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(p))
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
            let locales = extract_locale_list(vm, args.first().copied())?;
            let opts = parse_dtf_options(vm, args.get(1).copied())?;
            #[cfg(feature = "host-time-zone")]
            let (opts, zone) = {
                let mut opts = opts;
                let zone = calendar_zone(vm, &mut opts);
                (opts, zone)
            };
            let dtf = DateTimeFormatter::try_new(
                &locales,
                &vm.host_env.default_locale,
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
                Some(v) => crate::coerce::to_number(vm, v)?,
            };
            #[cfg(feature = "host-time-zone")]
            let ms = if let Some(name) = zone_name {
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
                ms + f64::from(zone.offset_seconds(ms as i64)) * 1000.0
            } else {
                ms
            };
            let s = match vm.intl_state.get_or_rebuild_dtf(&key) {
                Ok(f) => f.format(ms),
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
            // Reading either argument can run guest code that moves the options object.
            let r_opts = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
            let parsed = extract_locale_list(vm, args.first().copied())
                .and_then(|locales| Ok((locales, parse_pr_options(vm, r_opts)?)));
            vm.pop_roots(r_opts);
            let (locales, opts) = parsed?;
            let rules = PluralSelector::try_new(&locales, &vm.host_env.default_locale, opts)
                .map_err(|e| intl_err_to_vm(vm, e))?;
            let key = vm.intl_state.insert_pr(rules);
            let proto = lookup_intl_proto(vm, "PluralRules");
            let obj = alloc_object_with_proto(vm, proto, 4)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            let r_obj = vm.push_root(Value::from_object(obj));
            let stored = put_str_prop(vm, r_obj, "\0@intl_pr_spec", &key);
            let out = vm.root_at(r_obj);
            vm.pop_roots(r_obj);
            stored.map(|()| out)
        }
        BuiltinId::IntlPluralRulesSelect => {
            let key = plural_rules_key(vm, this)?;
            let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
            let val = crate::coerce::to_number(vm, arg)?;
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
            let key = plural_rules_key(vm, this)?;
            let (res, categories) = match vm.intl_state.get_or_rebuild_pr(&key) {
                Ok(rules) => (
                    rules.resolved_options().clone(),
                    rules.categories().collect::<Vec<_>>(),
                ),
                Err(e) => return Err(intl_err_to_vm(vm, e)),
            };
            let op = vm.roots.intrinsics.object_proto;
            let obj = alloc_object_with_proto(vm, op, 6)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            let r = vm.push_root(Value::from_object(obj));
            let filled = fill_plural_rules_options(vm, r, &res, &categories);
            let out = vm.root_at(r);
            vm.pop_roots(r);
            filled
                .map(|()| out)
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        _ => Err(vm.make_type_error("unsupported Intl builtin")),
    }
}
