//! Lazy global intrinsic materialization for unlocked (`lockdown: false`) realms.
//!
//! Defers allocation of heavy, rarely-used namespaces and constructors (`Intl`, Web API classes,
//! `DataView`, the 9 secondary `TypedArray` constructors, `Date`, `Reflect`, `EvalError`,
//! `URIError`, `AggregateError`, URI/clone helpers, and `WeakSet`) until first observable access on
//! `globalThis` (or until lockdown / snapshot / template capture / non-extensible transition).
//!
//! Hot globals (`Object`, `Array`, `Function`, `String`, `Promise`, `Map`, `Set`, `WeakMap`,
//! `Uint8Array`, etc.) stay eagerly installed so `GetGlobalById` PICs and `globalThis` hits never
//! touch this path. Overwriting or deleting a pending lazy global (`globalThis.URL = Polyfill` or
//! `delete globalThis.Intl`) clears its bit without allocating the built-in class.
//!
//! @ref LLP 0021.005#3-settled-design-option-4a -- fast realm cold boot and low startup shapes

use crate::builtins::BuiltinId;
use crate::intrinsics::{def_method, def_non_enum_val, def_prop_attrs};
use crate::object::{alloc_native_fn, alloc_object_with_proto};
use crate::vm::Vm;
use ibex_heap::OutOfMemory;
use ibex_value::Value;

pub(crate) const BIT_INTL: u32 = 0;
pub(crate) const BIT_TEXT_ENCODER: u32 = 1;
pub(crate) const BIT_TEXT_DECODER: u32 = 2;
pub(crate) const BIT_URL_SEARCH_PARAMS: u32 = 3;
pub(crate) const BIT_URL: u32 = 4;
pub(crate) const BIT_HEADERS: u32 = 5;
pub(crate) const BIT_FINALIZATION_REGISTRY: u32 = 6;
pub(crate) const BIT_ESCAPE: u32 = 7;
pub(crate) const BIT_UNESCAPE: u32 = 8;
pub(crate) const BIT_DATAVIEW: u32 = 9;
pub(crate) const BIT_EXTRA_TA_BASE: u32 = 10; // bits 10..=18 (9 extra TypedArrays)
pub(crate) const BIT_DATE: u32 = 19;
pub(crate) const BIT_REFLECT: u32 = 20;
pub(crate) const BIT_EVAL_ERROR: u32 = 21;
pub(crate) const BIT_URI_ERROR: u32 = 22;
pub(crate) const BIT_AGGREGATE_ERROR: u32 = 23;
pub(crate) const BIT_ENCODE_URI: u32 = 24;
pub(crate) const BIT_DECODE_URI: u32 = 25;
pub(crate) const BIT_ENCODE_URI_COMPONENT: u32 = 26;
pub(crate) const BIT_DECODE_URI_COMPONENT: u32 = 27;
pub(crate) const BIT_STRUCTURED_CLONE: u32 = 28;
pub(crate) const BIT_WEAKSET: u32 = 29;

const LAZY_COUNT: usize = 30;

const LAZY_NAMES: [&str; LAZY_COUNT] = [
    "Intl",
    "TextEncoder",
    "TextDecoder",
    "URLSearchParams",
    "URL",
    "Headers",
    "FinalizationRegistry",
    "escape",
    "unescape",
    "DataView",
    "Int8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Uint32Array",
    "Float32Array",
    "BigInt64Array",
    "BigUint64Array",
    "Float16Array",
    "Date",
    "Reflect",
    "EvalError",
    "URIError",
    "AggregateError",
    "encodeURI",
    "decodeURI",
    "encodeURIComponent",
    "decodeURIComponent",
    "structuredClone",
    "WeakSet",
];

#[inline]
fn bit_for_name(name: &str) -> Option<u32> {
    match name {
        "Intl" => Some(BIT_INTL),
        "TextEncoder" => Some(BIT_TEXT_ENCODER),
        "TextDecoder" => Some(BIT_TEXT_DECODER),
        "URLSearchParams" => Some(BIT_URL_SEARCH_PARAMS),
        "URL" => Some(BIT_URL),
        "Headers" => Some(BIT_HEADERS),
        "FinalizationRegistry" => Some(BIT_FINALIZATION_REGISTRY),
        "escape" => Some(BIT_ESCAPE),
        "unescape" => Some(BIT_UNESCAPE),
        "DataView" => Some(BIT_DATAVIEW),
        "Int8Array" => Some(BIT_EXTRA_TA_BASE),
        "Uint8ClampedArray" => Some(BIT_EXTRA_TA_BASE + 1),
        "Int16Array" => Some(BIT_EXTRA_TA_BASE + 2),
        "Uint16Array" => Some(BIT_EXTRA_TA_BASE + 3),
        "Uint32Array" => Some(BIT_EXTRA_TA_BASE + 4),
        "Float32Array" => Some(BIT_EXTRA_TA_BASE + 5),
        "BigInt64Array" => Some(BIT_EXTRA_TA_BASE + 6),
        "BigUint64Array" => Some(BIT_EXTRA_TA_BASE + 7),
        "Float16Array" => Some(BIT_EXTRA_TA_BASE + 8),
        "Date" => Some(BIT_DATE),
        "Reflect" => Some(BIT_REFLECT),
        "EvalError" => Some(BIT_EVAL_ERROR),
        "URIError" => Some(BIT_URI_ERROR),
        "AggregateError" => Some(BIT_AGGREGATE_ERROR),
        "encodeURI" => Some(BIT_ENCODE_URI),
        "decodeURI" => Some(BIT_DECODE_URI),
        "encodeURIComponent" => Some(BIT_ENCODE_URI_COMPONENT),
        "decodeURIComponent" => Some(BIT_DECODE_URI_COMPONENT),
        "structuredClone" => Some(BIT_STRUCTURED_CLONE),
        "WeakSet" => Some(BIT_WEAKSET),
        _ => None,
    }
}

/// Compute the initial lazy-global bitmask for `vm` based on enabled features and linked subsystems.
pub(crate) fn initial_mask(vm: &Vm) -> u32 {
    let mut mask = (1u32 << BIT_REFLECT)
        | (1u32 << BIT_EVAL_ERROR)
        | (1u32 << BIT_URI_ERROR)
        | (1u32 << BIT_AGGREGATE_ERROR);
    #[cfg(feature = "intl")]
    {
        mask |= 1u32 << BIT_INTL;
    }
    #[cfg(feature = "web-apis")]
    {
        mask |= (1u32 << BIT_TEXT_ENCODER)
            | (1u32 << BIT_TEXT_DECODER)
            | (1u32 << BIT_URL_SEARCH_PARAMS)
            | (1u32 << BIT_URL)
            | (1u32 << BIT_HEADERS)
            | (1u32 << BIT_FINALIZATION_REGISTRY)
            | (1u32 << BIT_ESCAPE)
            | (1u32 << BIT_UNESCAPE);
    }
    if vm.subsystems.typed_array.is_some() {
        mask |= 1u32 << BIT_DATAVIEW;
        for slot in 0..9u32 {
            mask |= 1u32 << (BIT_EXTRA_TA_BASE + slot);
        }
    }
    if vm.subsystems.date.is_some() {
        mask |= 1u32 << BIT_DATE;
    }
    if vm.subsystems.uri_clone.is_some() {
        mask |= (1u32 << BIT_ENCODE_URI)
            | (1u32 << BIT_DECODE_URI)
            | (1u32 << BIT_ENCODE_URI_COMPONENT)
            | (1u32 << BIT_DECODE_URI_COMPONENT)
            | (1u32 << BIT_STRUCTURED_CLONE);
    }
    if vm.subsystems.collections.is_some() {
        mask |= 1u32 << BIT_WEAKSET;
    }
    mask
}

pub(crate) fn init_reflect_intrinsic(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.reflect_obj = alloc_object_with_proto(vm, op, 16)?;
    for (n, id) in [
        ("get", BuiltinId::ReflectGet),
        ("set", BuiltinId::ReflectSet),
        ("has", BuiltinId::ReflectHas),
        ("deleteProperty", BuiltinId::ReflectDelete),
        ("apply", BuiltinId::ReflectApply),
        ("getPrototypeOf", BuiltinId::ReflectGetProto),
        ("setPrototypeOf", BuiltinId::ReflectSetPrototypeOf),
        ("ownKeys", BuiltinId::ReflectOwnKeys),
        ("construct", BuiltinId::ReflectConstruct),
        ("defineProperty", BuiltinId::ReflectDefineProperty),
        ("getOwnPropertyDescriptor", BuiltinId::ReflectGetOwnPropertyDescriptor),
        ("isExtensible", BuiltinId::ReflectIsExtensible),
        ("preventExtensions", BuiltinId::ReflectPreventExtensions),
    ] {
        def_method(vm, vm.roots.intrinsics.reflect_obj, n, id)?;
    }
    let sym_tag_k = crate::collections::symbol_to_prop_key(crate::collections::SYM_TO_STRING_TAG);
    let tag_s = vm.alloc_ascii(b"Reflect")?;
    let refl = vm.roots.intrinsics.reflect_obj;
    def_prop_attrs(vm, refl, &sym_tag_k, Value::from_string(tag_s), false, false, true)?;
    let v = Value::from_object(vm.roots.intrinsics.reflect_obj);
    def_non_enum_val(vm, vm.roots.intrinsics.global_obj, "Reflect", v)
}

pub(crate) fn init_sub_error(vm: &mut Vm, name: &str, id: BuiltinId) -> Result<(), OutOfMemory> {
    let ep = vm.roots.intrinsics.error_proto;
    let sub_proto = alloc_object_with_proto(vm, ep, 4)?;
    let r_sp = vm.push_root(Value::from_object(sub_proto));
    let sub_name = vm.alloc_ascii(name.as_bytes())?;
    def_non_enum_val(vm, vm.root_at(r_sp).as_ptr().unwrap(), "name", Value::from_string(sub_name))?;
    let empty = vm.alloc_ascii(b"")?;
    def_non_enum_val(vm, vm.root_at(r_sp).as_ptr().unwrap(), "message", Value::from_string(empty))?;
    let ctor = alloc_native_fn(vm, id as u32, name, 0)?;
    let r_ctor = vm.push_root(Value::from_object(ctor));
    let _ = crate::object::set_prototype_of(
        vm,
        vm.root_at(r_ctor).as_ptr().unwrap(),
        vm.roots.intrinsics.error_ctor,
    );
    let sp_val = vm.root_at(r_sp);
    def_prop_attrs(vm, vm.root_at(r_ctor).as_ptr().unwrap(), "prototype", sp_val, false, false, false)?;
    let ctor_val = vm.root_at(r_ctor);
    def_non_enum_val(vm, vm.root_at(r_sp).as_ptr().unwrap(), "constructor", ctor_val)?;
    let ctor_val = vm.root_at(r_ctor);
    def_non_enum_val(vm, vm.roots.intrinsics.global_obj, name, ctor_val)?;
    vm.pop_roots(r_sp);
    Ok(())
}

pub(crate) fn init_weakset_intrinsic(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.weakset_proto = alloc_object_with_proto(vm, op, 8)?;
    for (n, id) in [
        ("add", BuiltinId::WeakSetAdd),
        ("has", BuiltinId::WeakSetHas),
        ("delete", BuiltinId::WeakSetDelete),
    ] {
        def_method(vm, vm.roots.intrinsics.weakset_proto, n, id)?;
    }
    let sym_tag_k = crate::collections::symbol_to_prop_key(crate::collections::SYM_TO_STRING_TAG);
    let tag_s = vm.alloc_ascii(b"WeakSet")?;
    let wsp = vm.roots.intrinsics.weakset_proto;
    def_prop_attrs(vm, wsp, &sym_tag_k, Value::from_string(tag_s), false, false, true)?;
    vm.roots.intrinsics.weakset_ctor = alloc_native_fn(vm, BuiltinId::WeakSetCtor as u32, "WeakSet", 0)?;
    let wsp = vm.roots.intrinsics.weakset_proto;
    def_prop_attrs(vm, vm.roots.intrinsics.weakset_ctor, "prototype", Value::from_object(wsp), false, false, false)?;
    let wsc = vm.roots.intrinsics.weakset_ctor;
    def_non_enum_val(vm, vm.roots.intrinsics.weakset_proto, "constructor", Value::from_object(wsc))?;
    let wsc = vm.roots.intrinsics.weakset_ctor;
    def_non_enum_val(vm, vm.roots.intrinsics.global_obj, "WeakSet", Value::from_object(wsc))
}

fn install_lazy_bit(vm: &mut Vm, bit: u32) -> Result<(), OutOfMemory> {
    match bit {
        #[cfg(feature = "intl")]
        BIT_INTL => crate::intl_bridge::init_intl_intrinsics(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_TEXT_ENCODER => crate::web_apis::install_text_encoder(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_TEXT_DECODER => crate::web_apis::install_text_decoder(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_URL_SEARCH_PARAMS => crate::web_apis::install_url_search_params(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_URL => crate::web_apis::install_url(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_HEADERS => crate::web_apis::install_headers(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_FINALIZATION_REGISTRY => crate::web_apis::install_finalization_registry(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_ESCAPE => crate::web_apis::legacy::install_escape(vm)?,
        #[cfg(feature = "web-apis")]
        BIT_UNESCAPE => crate::web_apis::legacy::install_unescape(vm)?,
        BIT_DATAVIEW => {
            if let Some(h) = vm.subsystems.typed_array {
                (h.init_lazy)(vm, 9)?;
            }
        }
        b if (BIT_EXTRA_TA_BASE..BIT_EXTRA_TA_BASE + 9).contains(&b) => {
            if let Some(h) = vm.subsystems.typed_array {
                (h.init_lazy)(vm, (b - BIT_EXTRA_TA_BASE) as u8)?;
            }
        }
        BIT_DATE => {
            if let Some(h) = vm.subsystems.date {
                (h.init)(vm)?;
            }
        }
        BIT_REFLECT => init_reflect_intrinsic(vm)?,
        BIT_EVAL_ERROR => init_sub_error(vm, "EvalError", BuiltinId::EvalErrorCtor)?,
        BIT_URI_ERROR => init_sub_error(vm, "URIError", BuiltinId::URIErrorCtor)?,
        BIT_AGGREGATE_ERROR => init_sub_error(vm, "AggregateError", BuiltinId::AggregateErrorCtor)?,
        BIT_ENCODE_URI => def_method(vm, vm.roots.intrinsics.global_obj, "encodeURI", BuiltinId::EncodeURI)?,
        BIT_DECODE_URI => def_method(vm, vm.roots.intrinsics.global_obj, "decodeURI", BuiltinId::DecodeURI)?,
        BIT_ENCODE_URI_COMPONENT => def_method(
            vm,
            vm.roots.intrinsics.global_obj,
            "encodeURIComponent",
            BuiltinId::EncodeURIComponent,
        )?,
        BIT_DECODE_URI_COMPONENT => def_method(
            vm,
            vm.roots.intrinsics.global_obj,
            "decodeURIComponent",
            BuiltinId::DecodeURIComponent,
        )?,
        BIT_STRUCTURED_CLONE => {
            def_method(vm, vm.roots.intrinsics.global_obj, "structuredClone", BuiltinId::StructuredClone)?;
        }
        BIT_WEAKSET => init_weakset_intrinsic(vm)?,
        _ => {}
    }
    Ok(())
}

impl Vm {
    #[inline]
    pub(crate) fn has_pending_lazy_global(&self, atom: u32) -> bool {
        if self.lazy_globals_mask == 0 {
            return false;
        }
        let Some(name) = self.roots.atoms.try_get_str(atom) else {
            return false;
        };
        bit_for_name(name).is_some_and(|bit| (self.lazy_globals_mask & (1u32 << bit)) != 0)
    }

    /// Look up `name` in the atom table, interning it on demand when it matches a pending lazy
    /// global so host reads (`Vm::get_global`, `ibex-seam`) do not miss uninterned lazy globals.
    #[inline]
    pub fn lookup_global_atom_for_read(&mut self, name: &str) -> Option<u32> {
        if let Some(atom) = self.roots.atoms.lookup(name) {
            return Some(atom);
        }
        if self.lazy_globals_mask != 0
            && bit_for_name(name).is_some_and(|bit| (self.lazy_globals_mask & (1u32 << bit)) != 0)
        {
            let atom = self.roots.atoms.intern(name);
            if !self.roots.atoms.is_oom() {
                return Some(atom);
            }
        }
        None
    }

    #[inline]
    pub(crate) fn suppress_lazy_global(&mut self, atom: u32) -> bool {
        if self.lazy_globals_mask == 0 {
            return false;
        }
        let Some(name) = self.roots.atoms.try_get_str(atom) else {
            return false;
        };
        if let Some(bit) = bit_for_name(name)
            && (self.lazy_globals_mask & (1u32 << bit)) != 0
        {
            self.lazy_globals_mask &= !(1u32 << bit);
            return true;
        }
        false
    }

    pub(crate) fn try_resolve_lazy_global(&mut self, atom: u32) -> Result<bool, OutOfMemory> {
        if self.lazy_globals_mask == 0 {
            return Ok(false);
        }
        let Some(name) = self.roots.atoms.try_get_str(atom) else {
            return Ok(false);
        };
        let Some(bit) = bit_for_name(name) else {
            return Ok(false);
        };
        if (self.lazy_globals_mask & (1u32 << bit)) == 0 {
            return Ok(false);
        }
        self.lazy_globals_mask &= !(1u32 << bit);
        if let Err(err) = install_lazy_bit(self, bit) {
            self.lazy_globals_mask |= 1u32 << bit;
            return Err(err);
        }
        let g = self.roots.intrinsics.global_obj;
        let g_shape = unsafe { (*(self.heap.ptr_to_raw(g) as *const ibex_heap::ObjectCell)).header.extra };
        if self.shapes.is_dict(g_shape) {
            self.sync_epoch_and_caches();
        }
        Ok(true)
    }

    /// Materialize every remaining pending lazy global on `globalThis` (used before lockdown,
    /// `Object.freeze/seal/preventExtensions(globalThis)`, `RealmTemplate` capture, and snapshots).
    pub(crate) fn materialize_all_lazy_globals(&mut self) -> Result<(), OutOfMemory> {
        let mut remaining = self.lazy_globals_mask;
        if remaining == 0 {
            return Ok(());
        }
        self.lazy_globals_mask = 0;
        while remaining != 0 {
            let bit = remaining.trailing_zeros();
            remaining &= remaining - 1;
            if let Err(err) = install_lazy_bit(self, bit) {
                self.lazy_globals_mask |= remaining | (1u32 << bit);
                return Err(err);
            }
        }
        let g = self.roots.intrinsics.global_obj;
        if !g.is_null() {
            let g_shape = unsafe {
                (*(self.heap.ptr_to_raw(g) as *const ibex_heap::ObjectCell))
                    .header
                    .extra
            };
            if self.shapes.is_dict(g_shape) {
                self.sync_epoch_and_caches();
            }
        }
        Ok(())
    }

    pub(crate) fn pending_lazy_global_names(&self) -> impl Iterator<Item = &'static str> {
        let mut mask = self.lazy_globals_mask;
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            LAZY_NAMES.get(bit).copied()
        })
    }
}

/// If `ptr` is `globalThis` with pending lazy globals, materialize all of them and return the
/// (possibly GC-relocated) `globalThis` pointer.
#[inline]
pub(crate) fn materialize_if_global(
    vm: &mut Vm,
    ptr: ibex_value::HeapPtr32,
) -> Result<ibex_value::HeapPtr32, OutOfMemory> {
    if ptr == vm.roots.intrinsics.global_obj && vm.lazy_globals_mask != 0 {
        vm.materialize_all_lazy_globals()?;
        Ok(vm.roots.intrinsics.global_obj)
    } else {
        Ok(ptr)
    }
}

/// If `ptr` is `globalThis` and `atom` is an unmaterialized lazy global, materialize it and
/// return the (possibly GC-relocated) `globalThis` pointer.
#[inline]
pub(crate) fn resolve_if_global(
    vm: &mut Vm,
    ptr: ibex_value::HeapPtr32,
    atom: u32,
) -> Result<ibex_value::HeapPtr32, Value> {
    if ptr == vm.roots.intrinsics.global_obj && vm.lazy_globals_mask != 0 {
        let sh = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::ObjectCell)).header.extra };
        if vm.shapes.lookup(sh, atom).is_none() {
            vm.try_resolve_lazy_global(atom)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            return Ok(vm.roots.intrinsics.global_obj);
        }
    }
    Ok(ptr)
}

/// Handle `Object.defineProperty(globalThis, atom, pd)` for a pending lazy global: suppress it
/// without allocation when `pd` specifies every attribute, otherwise materialize first so ES2024
/// partial-descriptor inheritance sees `{ writable: true, enumerable: false, configurable: true }`.
#[inline]
pub(crate) fn prepare_define_on_global(
    vm: &mut Vm,
    target_r: usize,
    atom: u32,
    pd: &crate::descriptor::ParsedDesc,
) -> Result<(), Value> {
    if vm.lazy_globals_mask == 0 {
        return Ok(());
    }
    let ptr = vm.root_at(target_r).as_ptr().unwrap();
    if ptr != vm.roots.intrinsics.global_obj {
        return Ok(());
    }
    let sh = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::ObjectCell)).header.extra };
    if vm.shapes.lookup(sh, atom).is_some() || !vm.has_pending_lazy_global(atom) {
        return Ok(());
    }
    let complete_data = !pd.is_accessor()
        && pd.has_value
        && pd.has_writable
        && pd.has_enumerable
        && pd.has_configurable;
    let complete_accessor = pd.is_accessor() && pd.has_enumerable && pd.has_configurable;
    if complete_data || complete_accessor {
        vm.suppress_lazy_global(atom);
    } else {
        vm.try_resolve_lazy_global(atom)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VmConfig;
    use ibex_compile::{CompileOptions, compile_source};

    fn eval_lazy(src: &str, gc_stress: bool) -> (Vm, Value) {
        let ibc = compile_source(src, &CompileOptions::classic_script()).unwrap();
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        vm.heap.gc_stress = gc_stress;
        vm.sync_state_from_heap();
        let module = crate::VerifiedModule::from_bytes(ibc).unwrap();
        let val = vm.run_verified_script(&module, false).unwrap();
        (vm, val)
    }

    #[test]
    fn lazy_intrinsics_reduce_boot_shapes_atoms_and_nursery() {
        let eager = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: false,
            ..VmConfig::default()
        })
        .unwrap();
        let lazy = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        assert_eq!(eager.lazy_globals_mask, 0);
        assert_ne!(lazy.lazy_globals_mask, 0);
        assert!(
            lazy.shapes.len() + 150 < eager.shapes.len(),
            "expected lazy shapes ({}) << eager shapes ({})",
            lazy.shapes.len(),
            eager.shapes.len()
        );
        assert!(
            lazy.roots.atoms.cells.len() + 80 < eager.roots.atoms.cells.len(),
            "expected lazy atoms ({}) << eager atoms ({})",
            lazy.roots.atoms.cells.len(),
            eager.roots.atoms.cells.len()
        );
    }

    #[test]
    fn lazy_globals_preserve_es2024_mop_and_suppress_overrides() {
        for gc_stress in [false, true] {
            let (vm, val) = eval_lazy(
                r#"
                // 1. Queries without materializing: in, hasOwn, getOwnPropertyNames
                const names = Object.getOwnPropertyNames(globalThis);
                if (!("Reflect" in globalThis) || !Object.hasOwn(globalThis, "DataView")) {
                    throw new Error("missing lazy global in/hasOwn");
                }
                if (!names.includes("Date") || !names.includes("Float32Array") || !names.includes("WeakSet")) {
                    throw new Error("missing lazy global in getOwnPropertyNames");
                }

                // 2. Direct override skips Object.prototype setter and preserves non-enumerable
                let setterRan = false;
                Object.defineProperty(Object.prototype, "EvalError", {
                    set() { setterRan = true; },
                    configurable: true,
                });
                globalThis.EvalError = 123;
                delete Object.prototype.EvalError;
                if (setterRan || globalThis.EvalError !== 123) {
                    throw new Error("override failed");
                }
                const ovDesc = Object.getOwnPropertyDescriptor(globalThis, "EvalError");
                if (ovDesc.enumerable !== false || ovDesc.writable !== true || ovDesc.configurable !== true) {
                    throw new Error("override descriptor mismatch");
                }

                // 3. delete suppresses without materializing
                if (!delete globalThis.Float16Array || ("Float16Array" in globalThis) || typeof Float16Array !== "undefined") {
                    throw new Error("delete failed");
                }

                // 4. Partial defineProperty materializes first and inherits existing value/writable/configurable
                Object.defineProperty(globalThis, "Reflect", { enumerable: true });
                const reflDesc = Object.getOwnPropertyDescriptor(globalThis, "Reflect");
                if (typeof reflDesc.value !== "object" || !reflDesc.enumerable || !reflDesc.writable || !reflDesc.configurable) {
                    throw new Error("partial defineProperty failed");
                }
                if (Reflect.get({ a: 7 }, "a") !== 7 || Object.prototype.toString.call(Reflect) !== "[object Reflect]") {
                    throw new Error("Reflect broken");
                }

                // 5. Complete defineProperty suppresses without allocating
                Object.defineProperty(globalThis, "Int16Array", {
                    value: 99, writable: true, enumerable: true, configurable: true
                });
                if (globalThis.Int16Array !== 99) throw new Error("complete defineProperty failed");

                // 6. Access via prototype chain Object.create(globalThis)
                const child = Object.create(globalThis);
                const dv = new child.DataView(new ArrayBuffer(8));
                dv.setInt32(0, 42, true);
                if (dv.getInt32(0, true) !== 42) throw new Error("DataView via proto failed");

                // 7. Standard usage: Date, WeakSet, Float32Array, URIError, AggregateError, encodeURI
                const d = new Date(0);
                if (d.getUTCFullYear() !== 1970) throw new Error("Date failed");
                const ws = new WeakSet();
                const k = {};
                ws.add(k);
                if (!ws.has(k) || Object.prototype.toString.call(ws) !== "[object WeakSet]") {
                    throw new Error("WeakSet failed");
                }
                const f32 = new Float32Array([1.5, 2.5]);
                if (f32.length !== 2 || f32[0] !== 1.5) throw new Error("Float32Array failed");
                let uriThrew = false;
                try { decodeURI("%E0%A4%A"); } catch (e) { uriThrew = e instanceof URIError; }
                if (!uriThrew) throw new Error("URIError failed");
                const ae = new AggregateError([1], "m");
                if (!(ae instanceof AggregateError) || ae.errors.length !== 1) {
                    throw new Error("AggregateError failed");
                }
                42
                "#,
                gc_stress,
            );
            assert_eq!(val.as_f64(), Some(42.0));
            // Untouched globals stay unmaterialized (e.g. BigInt64Array, Int8Array, Uint32Array)
            assert_ne!(vm.lazy_globals_mask & (1u32 << BIT_EXTRA_TA_BASE), 0);
        }
    }

    #[cfg(feature = "web-apis")]
    #[test]
    fn lazy_web_apis_and_url_search_params_independence() {
        let (vm, val) = eval_lazy(
            r#"
            // Delete URLSearchParams before accessing URL: URL.searchParams still works and
            // does not resurrect globalThis.URLSearchParams!
            if (!delete globalThis.URLSearchParams) throw new Error("delete usp failed");
            const u = new URL("https://expo.dev/?a=1&b=2");
            if (u.searchParams.get("b") !== "2") throw new Error("searchParams broken");
            if ("URLSearchParams" in globalThis) throw new Error("URLSearchParams resurrected");
            const te = new TextEncoder();
            if (te.encode("hi").length !== 2) throw new Error("TextEncoder failed");
            const h = new Headers({ "x-test": "ok" });
            if (h.get("x-test") !== "ok") throw new Error("Headers failed");
            7
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(7.0));
        // TextDecoder and FinalizationRegistry were never touched
        assert_ne!(vm.lazy_globals_mask & (1u32 << BIT_TEXT_DECODER), 0);
        assert_ne!(vm.lazy_globals_mask & (1u32 << BIT_FINALIZATION_REGISTRY), 0);
    }

    #[cfg(feature = "intl")]
    #[test]
    fn lazy_intl_materializes_on_demand() {
        let (vm, val) = eval_lazy(
            r#"
            if (!("Intl" in globalThis)) throw new Error("Intl missing");
            const fmt = new Intl.NumberFormat("en-US");
            if (fmt.format(1234) !== "1,234") throw new Error("Intl.NumberFormat failed");
            1
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(1.0));
        assert_eq!(vm.lazy_globals_mask & (1u32 << BIT_INTL), 0);
    }

    #[test]
    fn freeze_lockdown_and_template_materialize_all_lazy_globals() {
        let (vm, val) = eval_lazy(
            r#"
            Object.freeze(globalThis);
            if (!Object.isFrozen(globalThis)) throw new Error("not frozen");
            if (typeof Date !== "function" || typeof DataView !== "function") {
                throw new Error("missing after freeze");
            }
            9
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(9.0));
        assert_eq!(vm.lazy_globals_mask, 0);

        let mut vm2 = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        assert_ne!(vm2.lazy_globals_mask, 0);
        let tmpl = vm2.capture_realm_template().unwrap();
        assert_eq!(vm2.lazy_globals_mask, 0);
        let mut vm3 = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        vm3.reset_from_template(&tmpl).unwrap();
        assert_eq!(vm3.lazy_globals_mask, 0);
    }

    #[test]
    fn classic_decls_reflect_proxy_host_globals_and_for_in_honor_lazy_globals() {
        // 1. Classic script `var` preserves lazy built-in; `function` suppresses it cleanly
        // without duplicate names or clobbering on `Object.freeze(globalThis)`.
        let (vm, val) = eval_lazy(
            r#"
            var Date;
            var Reflect = Reflect || {};
            function WeakSet() { return 77; }
            if (typeof Date !== "function" || typeof Reflect.get !== "function") {
                throw new Error("var clobbered lazy global");
            }
            if (WeakSet() !== 77) throw new Error("function decl failed");
            const names = Object.getOwnPropertyNames(globalThis);
            if (names.filter((n) => n === "WeakSet").length !== 1) {
                throw new Error("duplicate WeakSet name");
            }
            Object.freeze(globalThis);
            if (WeakSet() !== 77) throw new Error("freeze clobbered function WeakSet");
            1
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(1.0));
        assert_eq!(vm.lazy_globals_mask, 0);

        // 2. Reflect.get with distinct receiver, Proxy(globalThis), for..in shadowing,
        // inherited set shadowing, and prototype-mutation resilience on TypedArray.
        let (_vm, val) = eval_lazy(
            r#"
            const recv = {};
            const dCtor = Reflect.get(globalThis, "Date", recv);
            if (typeof dCtor !== "function") throw new Error("Reflect.get Date failed");
            const proxy = new Proxy(globalThis, {});
            if (typeof proxy.DataView !== "function") throw new Error("Proxy.DataView failed");

            // Pending non-enumerable global shadows enumerable Object.prototype property in for..in
            Object.defineProperty(Object.prototype, "Float16Array", {
                value: 99, enumerable: true, configurable: true, writable: true
            });
            const seen = [];
            for (const k in globalThis) {
                if (k === "Float16Array") seen.push(k);
            }
            delete Object.prototype.Float16Array;
            if (seen.length !== 0) throw new Error("for..in leaked shadowed lazy global");

            // Inherited [[Set]] through Object.create(globalThis) stops at pending writable global
            // and does not invoke Object.prototype setter, and does not record a stale PIC_ADD
            // that would bypass the setter after `delete globalThis.Int8Array`.
            let protoSetHits = 0;
            Object.defineProperty(Object.prototype, "Int8Array", {
                set() { protoSetHits++; }, configurable: true
            });
            function assignInherited(o) { o.Int8Array = 55; }
            const child1 = Object.create(globalThis);
            assignInherited(child1);
            if (protoSetHits !== 0 || child1.Int8Array !== 55) {
                throw new Error("inherited set invoked Object.prototype setter");
            }
            delete globalThis.Int8Array;
            const child2 = Object.create(globalThis);
            assignInherited(child2);
            delete Object.prototype.Int8Array;
            if (protoSetHits !== 1 || Object.hasOwn(child2, "Int8Array")) {
                throw new Error("stale PIC_ADD bypassed Object.prototype setter after delete");
            }

            // Mutating Uint8Array prototype before materializing Float32Array must still inherit
            // intrinsic %TypedArray% and %TypedArray%.prototype.
            const origTaCtor = Object.getPrototypeOf(Uint8Array);
            const origTaProto = Object.getPrototypeOf(Uint8Array.prototype);
            Object.setPrototypeOf(Uint8Array, null);
            Object.setPrototypeOf(Uint8Array.prototype, null);
            const f32 = new Float32Array([1.5]);
            const f32Ok = Object.getPrototypeOf(Float32Array) === origTaCtor
                && Object.getPrototypeOf(Float32Array.prototype) === origTaProto
                && f32[0] === 1.5;
            Object.setPrototypeOf(Uint8Array, origTaCtor);
            Object.setPrototypeOf(Uint8Array.prototype, origTaProto);
            if (!f32Ok) throw new Error("Float32Array inherited mutated Uint8Array proto");
            2
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(2.0));

        // 3. Host `set_global` suppresses lazy bit so lockdown does not overwrite it;
        // host `get_global` finds uninterned pending globals; detached `construct_date_obj`
        // keeps a valid prototype even after `globalThis.Date` is replaced.
        let mut vm_host = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        let date_val = vm_host.get_global("Date");
        assert!(date_val.is_object(), "get_global should materialize uninterned Date");
        vm_host.set_global("Reflect", Value::from_f64(123.0)).unwrap();
        vm_host.lockdown_intrinsics();
        assert_eq!(vm_host.get_global("Reflect").as_f64(), Some(123.0));

        let mut vm_date = Vm::new(VmConfig {
            lockdown: false,
            lazy_intrinsics: true,
            ..VmConfig::default()
        })
        .unwrap();
        vm_date.set_global("Date", Value::from_f64(999.0)).unwrap();
        let constructed = crate::date::construct_date_obj(&mut vm_date, &[Value::from_f64(0.0)])
            .expect("construct_date_obj should allocate detached Date.prototype");
        assert!(constructed.is_object());
        assert!(!vm_date.roots.intrinsics.date_proto.is_null());
        assert_eq!(vm_date.get_global("Date").as_f64(), Some(999.0));
    }

    #[cfg(feature = "web-apis")]
    #[test]
    fn lazy_url_search_params_ignores_mutated_proto_constructor() {
        let (_vm, val) = eval_lazy(
            r#"
            const u = new URL("https://expo.dev/?k=v");
            const uspProto = Object.getPrototypeOf(u.searchParams);
            delete uspProto.constructor;
            if (typeof URLSearchParams !== "function") {
                throw new Error("URLSearchParams lost after proto.constructor delete");
            }
            const p = new URLSearchParams("a=1");
            if (p.get("a") !== "1") throw new Error("new URLSearchParams failed");
            1
            "#,
            false,
        );
        assert_eq!(val.as_f64(), Some(1.0));
    }

    #[cfg(feature = "web-apis")]
    #[test]
    fn web_api_class_descriptors_match_between_eager_and_lazy() {
        let src = r#"
            const names = [
                "TextEncoder",
                "TextDecoder",
                "URLSearchParams",
                "URL",
                "Headers",
                "FinalizationRegistry",
            ];
            for (const name of names) {
                const d = Object.getOwnPropertyDescriptor(globalThis, name);
                if (!d || typeof d.value !== "function"
                    || d.writable !== true || d.enumerable !== false || d.configurable !== true) {
                    throw new Error("unexpected descriptor for " + name);
                }
            }
            names.length
        "#;
        let ibc = compile_source(src, &CompileOptions::classic_script()).unwrap();
        let module = crate::VerifiedModule::from_bytes(ibc).unwrap();
        for lazy in [false, true] {
            let mut vm = Vm::new(VmConfig {
                lockdown: false,
                lazy_intrinsics: lazy,
                ..VmConfig::default()
            })
            .unwrap();
            assert_eq!(vm.run_verified_script(&module, false).unwrap().as_f64(), Some(6.0));
        }
    }

    #[test]
    fn classify_shortcuts_false_executes_and_survives_template_reset() {
        let src = r#"
            function inner(a, b, c) { return a + b + c; }
            function forward(...args) { return inner(...args); }
            function maybeNull(x) { return x ?? 40; }
            forward(1, 1, maybeNull(null))
        "#;
        let ibc = compile_source(src, &CompileOptions::classic_script()).unwrap();
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            classify_shortcuts: false,
            ..VmConfig::default()
        })
        .unwrap();
        assert!(!vm.classify_shortcuts);
        let tmpl = vm.capture_realm_template().unwrap();
        let module = crate::VerifiedModule::from_bytes(ibc).unwrap();
        assert_eq!(vm.run_verified_script(&module, false).unwrap().as_f64(), Some(42.0));
        vm.reset_from_template(&tmpl).unwrap();
        assert!(!vm.classify_shortcuts);
        assert_eq!(vm.run_verified_script(&module, false).unwrap().as_f64(), Some(42.0));
    }
}
