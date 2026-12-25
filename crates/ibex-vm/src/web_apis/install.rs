//! Per-class Web API installers supporting lazy global materialization.

use super::*;
use crate::intrinsics::def_non_enum_val;

const CTOR_USP: usize = 7;

fn ensure_protos_record(vm: &mut Vm) -> Result<HeapPtr32, OutOfMemory> {
    let global = Value::from_object(vm.roots.intrinsics.global_obj);
    if let Some(rec) = host_record(vm, global, PROTOS_RECORD) {
        return Ok(rec);
    }
    let protos = alloc_array(vm, 8, ElementsKind::PackedValues)?;
    let r_protos = vm.push_root(Value::from_object(protos));
    array_push(vm, vm.root_at(r_protos).as_ptr().unwrap(), Value::from_i32(PROTOS_RECORD))?;
    for _ in 0..7 {
        array_push(vm, vm.root_at(r_protos).as_ptr().unwrap(), Value::UNDEFINED)?;
    }
    let global = Value::from_object(vm.roots.intrinsics.global_obj);
    let protos_val = vm.root_at(r_protos);
    set_host_record(vm, global, protos_val)?;
    let ptr = vm.root_at(r_protos).as_ptr().unwrap();
    vm.pop_roots(r_protos);
    Ok(ptr)
}

fn store_proto_slot(vm: &mut Vm, slot: usize, proto: HeapPtr32) -> Result<(), OutOfMemory> {
    let r_proto = vm.push_root(Value::from_object(proto));
    let protos = ensure_protos_record(vm)?;
    let val = vm.root_at(r_proto);
    vm.pop_roots(r_proto);
    crate::array::array_set(vm, protos, slot, val)
}

pub(super) fn build_class_detached(
    vm: &mut Vm,
    name: &str,
    ctor_cap: u32,
    methods: &[(&str, u32)],
    static_methods: &[(&str, u32)],
    iter_cap: Option<u32>,
) -> Result<(HeapPtr32, HeapPtr32), OutOfMemory> {
    let attrs = if ctor_cap == finalizers::FIRST {
        PROP_NON_ENUM
    } else {
        PROP_DEFAULT
    };
    let op = vm.roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(vm, op, (methods.len() + 4) as u16)?;
    let r_proto = vm.push_root(Value::from_object(proto));

    for &(m_name, cap) in methods {
        let p = vm.root_at(r_proto).as_ptr().unwrap();
        def_wa_method(vm, p, m_name, cap, attrs)?;
    }
    if let Some(ic) = iter_cap {
        let fn_ptr = alloc_native_fn(vm, BuiltinId::WebApi as u32, "[Symbol.iterator]", ic)?;
        let a_iter = vm.roots.atoms.intern_symbol(SYM_ITERATOR);
        let p = vm.root_at(r_proto).as_ptr().unwrap();
        put_own_prop_with_attrs(vm, p, a_iter, Value::from_object(fn_ptr), PROP_NON_ENUM)?;
    }
    let tag_s = vm.alloc_ascii(name.as_bytes())?;
    let a_tag = vm.roots.atoms.intern_symbol(SYM_TO_STRING_TAG);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_proto).as_ptr().unwrap(),
        a_tag,
        Value::from_string(tag_s),
        PROP_CONFIGURABLE,
    )?;

    let ctor = alloc_native_fn(vm, BuiltinId::WebApi as u32, name, ctor_cap)?;
    let r_ctor = vm.push_root(Value::from_object(ctor));
    for &(s_name, cap) in static_methods {
        let c = vm.root_at(r_ctor).as_ptr().unwrap();
        def_wa_method(vm, c, s_name, cap, attrs)?;
    }
    let a_proto = vm.wk.prototype;
    let a_ctor = vm.roots.atoms.intern("constructor");
    let p_val = vm.root_at(r_proto);
    put_own_prop_with_attrs(vm, vm.root_at(r_ctor).as_ptr().unwrap(), a_proto, p_val, 0)?;
    let c_val = vm.root_at(r_ctor);
    let p_live = vm.root_at(r_proto).as_ptr().unwrap();
    put_own_prop_with_attrs(vm, p_live, a_ctor, c_val, PROP_NON_ENUM)?;

    let proto = vm.root_at(r_proto).as_ptr().unwrap();
    let ctor = vm.root_at(r_ctor).as_ptr().unwrap();
    vm.pop_roots(r_proto);
    Ok((proto, ctor))
}

fn attach_class_on_global(
    vm: &mut Vm,
    name: &str,
    slot: usize,
    proto: HeapPtr32,
    ctor: HeapPtr32,
) -> Result<(), OutOfMemory> {
    let r_proto = vm.push_root(Value::from_object(proto));
    let r_ctor = vm.push_root(Value::from_object(ctor));
    store_proto_slot(vm, slot, vm.root_at(r_proto).as_ptr().unwrap())?;
    let g = vm.roots.intrinsics.global_obj;
    let c_val = vm.root_at(r_ctor);
    def_non_enum_val(vm, g, name, c_val)?;
    vm.pop_roots(r_proto);
    Ok(())
}

pub(crate) fn install_text_encoder(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let (proto, ctor) = build_class_detached(
        vm,
        "TextEncoder",
        WA_TEXT_ENCODER_CTOR,
        &[
            ("encode", WA_TEXT_ENCODER_ENCODE),
            ("encodeInto", WA_TEXT_ENCODER_ENCODE_INTO),
        ],
        &[],
        None,
    )?;
    attach_class_on_global(vm, "TextEncoder", PROTO_TEXT_ENCODER, proto, ctor)
}

pub(crate) fn install_text_decoder(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let (proto, ctor) = build_class_detached(
        vm,
        "TextDecoder",
        WA_TEXT_DECODER_CTOR,
        &[("decode", WA_TEXT_DECODER_DECODE)],
        &[],
        None,
    )?;
    attach_class_on_global(vm, "TextDecoder", PROTO_TEXT_DECODER, proto, ctor)
}

fn ensure_usp_proto(vm: &mut Vm) -> Result<(HeapPtr32, HeapPtr32), OutOfMemory> {
    let global = Value::from_object(vm.roots.intrinsics.global_obj);
    if let Some(rec) = host_record(vm, global, PROTOS_RECORD) {
        let existing_p = array_get(vm, rec, PROTO_USP);
        let existing_c = array_get(vm, rec, CTOR_USP);
        if let (Some(p), Some(c)) = (
            existing_p.as_ptr().filter(|_| existing_p.is_object()),
            existing_c.as_ptr().filter(|_| existing_c.is_object()),
        ) {
            return Ok((p, c));
        }
    }
    let (proto, ctor) = build_class_detached(
        vm,
        "URLSearchParams",
        WA_USP_CTOR,
        &[
            ("append", WA_USP_APPEND),
            ("delete", WA_USP_DELETE),
            ("get", WA_USP_GET),
            ("getAll", WA_USP_GET_ALL),
            ("has", WA_USP_HAS),
            ("set", WA_USP_SET),
            ("sort", WA_USP_SORT),
            ("toString", WA_USP_TO_STRING),
            ("entries", WA_USP_ENTRIES),
            ("keys", WA_USP_KEYS),
            ("values", WA_USP_VALUES),
            ("forEach", WA_USP_FOR_EACH),
        ],
        &[],
        Some(WA_USP_ENTRIES),
    )?;
    let r_usp = vm.push_root(Value::from_object(proto));
    let r_ctor = vm.push_root(Value::from_object(ctor));
    let getter = alloc_native_fn(vm, BuiltinId::WebApi as u32, "get size", WA_USP_GET_SIZE)?;
    let pair =
        crate::descriptor::alloc_accessor_pair(vm, Value::from_object(getter), Value::UNDEFINED)?;
    let a_size = vm.roots.atoms.intern("size");
    let attrs = crate::shape::PROP_ACCESSOR
        | crate::shape::PROP_CONFIGURABLE
        | crate::shape::PROP_ENUMERABLE;
    let usp_proto = vm.root_at(r_usp).as_ptr().unwrap();
    put_own_prop_with_attrs(vm, usp_proto, a_size, pair, attrs)?;
    let usp_proto = vm.root_at(r_usp).as_ptr().unwrap();
    store_proto_slot(vm, PROTO_USP, usp_proto)?;
    let usp_ctor = vm.root_at(r_ctor).as_ptr().unwrap();
    store_proto_slot(vm, CTOR_USP, usp_ctor)?;
    let usp_proto = vm.root_at(r_usp).as_ptr().unwrap();
    let usp_ctor = vm.root_at(r_ctor).as_ptr().unwrap();
    vm.pop_roots(r_usp);
    Ok((usp_proto, usp_ctor))
}

pub(crate) fn install_url_search_params(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let (_proto, ctor) = ensure_usp_proto(vm)?;
    let g = vm.roots.intrinsics.global_obj;
    def_non_enum_val(vm, g, "URLSearchParams", Value::from_object(ctor))
}

pub(crate) fn install_url(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let _ = ensure_usp_proto(vm)?;
    let (proto, ctor) = build_class_detached(
        vm,
        "URL",
        WA_URL_CTOR,
        &[("toString", WA_URL_TO_STRING), ("toJSON", WA_URL_TO_STRING)],
        &[("canParse", WA_URL_CAN_PARSE)],
        None,
    )?;
    attach_class_on_global(vm, "URL", PROTO_URL, proto, ctor)
}

pub(crate) fn install_headers(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let (proto, ctor) = build_class_detached(
        vm,
        "Headers",
        WA_HEADERS_CTOR,
        &[
            ("append", WA_HEADERS_APPEND),
            ("delete", WA_HEADERS_DELETE),
            ("get", WA_HEADERS_GET),
            ("has", WA_HEADERS_HAS),
            ("set", WA_HEADERS_SET),
            ("getSetCookie", WA_HEADERS_GET_SET_COOKIE),
            ("entries", WA_HEADERS_ENTRIES),
            ("keys", WA_HEADERS_KEYS),
            ("values", WA_HEADERS_VALUES),
            ("forEach", WA_HEADERS_FOR_EACH),
        ],
        &[],
        Some(WA_HEADERS_ENTRIES),
    )?;
    attach_class_on_global(vm, "Headers", PROTO_HEADERS, proto, ctor)
}

pub(crate) fn install_finalization_registry(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let (proto, ctor) = finalizers::build_detached(vm)?;
    attach_class_on_global(vm, "FinalizationRegistry", PROTO_FINALIZERS, proto, ctor)
}
