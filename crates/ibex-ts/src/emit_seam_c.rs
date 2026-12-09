//! Descriptor-driven C11 SEAM ABI v3 bridge emitter (`LLP 0020.027 §3.1`).
//!
//! Appends a self-contained static `IbxSeamCLeafDesc` + uniform C11 trampolines (`IbxSeamCThunk`)
//! onto the emitted C11 translation unit of an `.ibx.ts` leaf so `ibex build --aot` and Rust hosts
//! can link native `-O3` kernels directly against the single audited `ibex_seam::c_leaf` dispatcher
//! with zero `rustc` invocation and exact C11 `sizeof`/`_Alignof`/`offsetof` POD layouts.
//!
//! @ref LLP 0020.027#31-uniform-c-abi-descriptor-cratesibex-tssrcemit_seam_crs — C11 SEAM leaf descriptor

use std::fmt::Write as _;

use crate::emit_c::c_fueled_fn_symbol;
use crate::emit_c_contracts::c_pod_struct_name;
use crate::emit_seam::SeamEmitOptions;
use crate::emit_seam_v3::seam_fn_allowed;
use crate::ir::{Function, Module};
use crate::trap::IBX_SEAM_ABI_VERSION;
use crate::types::{StructId, TaKind, Ty, TypeArena};

const SEAM_C_ABI_TYPES_H: &str = r#"
/* --- LLP 0020.027 Descriptor-Driven SEAM ABI v3 C Bridge --- */
typedef struct {
    uint8_t *ptr;
    uint32_t len;
} IbxSeamCBuf;

typedef union {
    uint8_t  b;
    int32_t  i32_v;
    uint32_t u32_v;
    int64_t  i64_v;
    uint64_t u64_v;
    double   f64_v;
    IbxSeamCBuf buf;
    void    *pod_ptr;
} IbxSeamCArg;

typedef uint32_t (*IbxSeamCThunk)(
    const IbxSeamCArg *args,
    IbxSeamCArg *ret_out,
    IbxBudget *budget,
    const char **out_trap_msg
);

typedef struct {
    const char *name;
    uint8_t     kind;
    uint32_t    byte_offset;
} IbxSeamCPodField;

typedef struct {
    uint32_t                byte_size;
    uint32_t                byte_align;
    uint32_t                num_fields;
    const IbxSeamCPodField *fields;
} IbxSeamCPodDesc;

typedef struct {
    uint8_t                kind;
    uint8_t                is_written;
    const IbxSeamCPodDesc *pod_desc;
} IbxSeamCParamDesc;

typedef struct {
    const char              *name;
    IbxSeamCThunk            thunk;
    uint32_t                 num_params;
    const IbxSeamCParamDesc *params;
    uint8_t                  ret_kind;
    const IbxSeamCPodDesc   *ret_pod_desc;
} IbxSeamCFnDesc;

typedef struct {
    const char           *stem;
    uint64_t              content_hash;
    uint32_t              abi_version;
    uint8_t               is_t0;
    uint32_t              num_fns;
    const IbxSeamCFnDesc *fns;
} IbxSeamCLeafDesc;
"#;

fn seam_c_type_kind(ty: Ty) -> u8 {
    match ty {
        Ty::Void | Ty::Error => 0,
        Ty::Bool => 1,
        Ty::I32 => 2,
        Ty::U32 => 3,
        Ty::I53 => 4,
        Ty::I64 => 5,
        Ty::U64 => 6,
        Ty::F64 => 7,
        Ty::TypedArray(TaKind::U8) => 8,
        Ty::TypedArray(TaKind::I8) => 9,
        Ty::TypedArray(TaKind::U16) => 10,
        Ty::TypedArray(TaKind::I16) => 11,
        Ty::TypedArray(TaKind::U32) => 12,
        Ty::TypedArray(TaKind::I32) => 13,
        Ty::TypedArray(TaKind::F32) => 14,
        Ty::TypedArray(TaKind::F64) => 15,
        Ty::TypedArray(TaKind::I64) => 16,
        Ty::TypedArray(TaKind::U64) => 17,
        Ty::BytesView => 18,
        Ty::StrSlice => 19,
        Ty::SlabView(_) => 20,
        Ty::Struct(_) => 21,
        _ => unreachable!("checked by seam_fn_allowed"),
    }
}

fn c_ta_elem_type(k: TaKind) -> &'static str {
    match k {
        TaKind::U8 => "uint8_t",
        TaKind::I8 => "int8_t",
        TaKind::U16 => "uint16_t",
        TaKind::I16 => "int16_t",
        TaKind::U32 => "uint32_t",
        TaKind::I32 => "int32_t",
        TaKind::F32 => "float",
        TaKind::F64 => "double",
        TaKind::I64 => "int64_t",
        TaKind::U64 => "uint64_t",
    }
}

/// Exported C symbol returning `const IbxSeamCLeafDesc *` for a compiled leaf with `prefix`.
pub fn seam_c_leaf_accessor_symbol(prefix: &str) -> String {
    format!("ibx_seam_leaf_{prefix}desc")
}

/// Partition exported functions into `(native_seam_exports, js_only_exports)`.
pub fn classify_seam_exports(module: &Module) -> (Vec<String>, Vec<String>) {
    let mut native = Vec::new();
    let mut js_only = Vec::new();
    for f in &module.functions {
        if !f.exported {
            continue;
        }
        if seam_fn_allowed(f, &module.types) {
            native.push(f.name.clone());
        } else {
            js_only.push(f.name.clone());
        }
    }
    (native, js_only)
}

/// Emit C11 SEAM ABI v3 descriptor tables, uniform trampolines, and the exported
/// `const void *ibx_seam_leaf_<prefix>desc(void)` accessor to be appended to `emit_c(...)`.
pub fn emit_seam_c_bridge(module: &Module, opts: &SeamEmitOptions<'_>) -> String {
    let exports: Vec<&Function> = module
        .functions
        .iter()
        .filter(|f| f.exported && seam_fn_allowed(f, &module.types))
        .collect();
    let prefix = opts.prefix;
    let stem = opts.stem;
    let hash = opts.content_hash;
    let mut out = String::with_capacity(4096);
    out.push_str(SEAM_C_ABI_TYPES_H);

    // 1. Collect and emit `IbxSeamCPodDesc` for every flat scalar-only POD struct used in exports.
    let mut pod_ids: Vec<StructId> = Vec::new();
    for f in &exports {
        for &pid in &f.params {
            if let Ty::Struct(sid) = f.locals[pid.0 as usize].ty
                && !pod_ids.contains(&sid)
            {
                pod_ids.push(sid);
            }
        }
        if let Ty::Struct(sid) = f.ret_ty
            && !pod_ids.contains(&sid)
        {
            pod_ids.push(sid);
        }
    }

    for &sid in &pod_ids {
        emit_pod_desc(sid, &module.types, prefix, &mut out);
    }

    // 2. Emit per-export param descriptor arrays & uniform C11 trampolines.
    for (fi, f) in exports.iter().enumerate() {
        emit_fn_params_and_thunk(fi, f, &module.types, prefix, &mut out);
    }

    // 3. Emit `IbxSeamCFnDesc` table & static `IbxSeamCLeafDesc` + extern accessor.
    if exports.is_empty() {
        out.push_str("static const IbxSeamCFnDesc ibx_seam_c_fns[1] = {{0}};\n");
    } else {
        let _ = writeln!(out, "static const IbxSeamCFnDesc ibx_seam_c_fns[{}] = {{", exports.len());
        for (fi, f) in exports.iter().enumerate() {
            let params_ptr = if f.params.is_empty() {
                "NULL".to_owned()
            } else {
                format!("ibx_seam_c_params_{fi}")
            };
            let ret_pod_ptr = match f.ret_ty {
                Ty::Struct(sid) => format!("&ibx_seam_c_pod_{}", sid.0),
                _ => "NULL".to_owned(),
            };
            let _ = writeln!(
                out,
                "    {{ \"{name}\", ibx_seam_c_thunk_{fi}, {np}u, {params_ptr}, {rk}u, {ret_pod_ptr} }},",
                name = f.name,
                np = f.params.len(),
                rk = seam_c_type_kind(f.ret_ty),
            );
        }
        out.push_str("};\n");
    }

    let fns_ptr = if exports.is_empty() {
        "NULL"
    } else {
        "ibx_seam_c_fns"
    };
    let is_t0 = u8::from(opts.is_t0);
    let _ = writeln!(
        out,
        "static const IbxSeamCLeafDesc ibx_seam_c_leaf_desc = {{\n    \"{stem}\",\n    UINT64_C(0x{hash:016x}),\n    {IBX_SEAM_ABI_VERSION}u,\n    {is_t0}u,\n    {}u,\n    {fns_ptr}\n}};",
        exports.len()
    );
    let accessor = seam_c_leaf_accessor_symbol(prefix);
    let _ = writeln!(
        out,
        "const void *{accessor}(void) {{ return (const void *)&ibx_seam_c_leaf_desc; }}\n"
    );
    out
}

fn emit_pod_desc(sid: StructId, types: &TypeArena, prefix: &str, out: &mut String) {
    let s = types.struct_def(sid);
    let cname = c_pod_struct_name(&s.name, prefix);
    if !s.fields.is_empty() {
        let _ = writeln!(
            out,
            "static const IbxSeamCPodField ibx_seam_c_pod_fields_{}[{}] = {{",
            sid.0,
            s.fields.len()
        );
        for fld in &s.fields {
            let _ = writeln!(
                out,
                "    {{ \"{fname}\", {kind}u, (uint32_t)offsetof({cname}, f_{fname}) }},",
                fname = fld.name,
                kind = seam_c_type_kind(fld.ty),
            );
        }
        out.push_str("};\n");
    }
    let fields_ptr = if s.fields.is_empty() {
        "NULL".to_owned()
    } else {
        format!("ibx_seam_c_pod_fields_{}", sid.0)
    };
    let _ = writeln!(
        out,
        "static const IbxSeamCPodDesc ibx_seam_c_pod_{} = {{\n    (uint32_t)sizeof({cname}),\n    (uint32_t)_Alignof({cname}),\n    {}u,\n    {fields_ptr}\n}};",
        sid.0,
        s.fields.len()
    );
}

fn emit_fn_params_and_thunk(
    fi: usize,
    f: &Function,
    types: &TypeArena,
    prefix: &str,
    out: &mut String,
) {
    if !f.params.is_empty() {
        let _ = writeln!(
            out,
            "static const IbxSeamCParamDesc ibx_seam_c_params_{fi}[{}] = {{",
            f.params.len()
        );
        for (idx, &pid) in f.params.iter().enumerate() {
            let p = &f.locals[pid.0 as usize];
            let is_written = u8::from(f.written_params.get(idx).copied().unwrap_or(false));
            let pod_ptr = match p.ty {
                Ty::Struct(sid) => format!("&ibx_seam_c_pod_{}", sid.0),
                _ => "NULL".to_owned(),
            };
            let _ = writeln!(
                out,
                "    {{ {}u, {is_written}u, {pod_ptr} }},",
                seam_c_type_kind(p.ty)
            );
        }
        out.push_str("};\n");
    }

    let sym = c_fueled_fn_symbol(f, prefix);
    let has_ret = !matches!(f.ret_ty, Ty::Void | Ty::Error);
    let _ = writeln!(
        out,
        "static uint32_t ibx_seam_c_thunk_{fi}(const IbxSeamCArg *args, IbxSeamCArg *ret_out, IbxBudget *budget, const char **out_trap_msg) {{"
    );
    if f.params.is_empty() {
        out.push_str("    (void)args;\n");
    }
    if !has_ret {
        out.push_str("    (void)ret_out;\n");
    }

    let mut call_args: Vec<String> = Vec::with_capacity(f.params.len() * 2 + 3);
    for (idx, &pid) in f.params.iter().enumerate() {
        let p = &f.locals[pid.0 as usize];
        let is_written = f.written_params.get(idx).copied().unwrap_or(false);
        match p.ty {
            Ty::Bool => call_args.push(format!("args[{idx}].b")),
            Ty::I32 => call_args.push(format!("args[{idx}].i32_v")),
            Ty::U32 => call_args.push(format!("args[{idx}].u32_v")),
            Ty::I53 | Ty::I64 => call_args.push(format!("args[{idx}].i64_v")),
            Ty::U64 => call_args.push(format!("args[{idx}].u64_v")),
            Ty::F64 => call_args.push(format!("args[{idx}].f64_v")),
            Ty::TypedArray(k) => {
                let elem = c_ta_elem_type(k);
                let qual = if is_written { "" } else { "const " };
                call_args.push(format!("({qual}{elem} *)args[{idx}].buf.ptr"));
                call_args.push(format!("args[{idx}].buf.len"));
            }
            Ty::BytesView | Ty::StrSlice | Ty::SlabView(_) => {
                call_args.push(format!("(const uint8_t *)args[{idx}].buf.ptr"));
                call_args.push(format!("args[{idx}].buf.len"));
            }
            Ty::Struct(sid) => {
                let cname = c_pod_struct_name(&types.struct_def(sid).name, prefix);
                let _ = writeln!(
                    out,
                    "    {cname} pod_arg_{idx};\n    memcpy(&pod_arg_{idx}, args[{idx}].pod_ptr, sizeof({cname}));"
                );
                call_args.push(format!("pod_arg_{idx}"));
            }
            _ => unreachable!("checked by seam_fn_allowed"),
        }
    }
    call_args.push("budget".to_owned());

    if has_ret {
        match f.ret_ty {
            Ty::Bool => call_args.push("&ret_out->b".to_owned()),
            Ty::I32 => call_args.push("&ret_out->i32_v".to_owned()),
            Ty::U32 => call_args.push("&ret_out->u32_v".to_owned()),
            Ty::I53 | Ty::I64 => call_args.push("&ret_out->i64_v".to_owned()),
            Ty::U64 => call_args.push("&ret_out->u64_v".to_owned()),
            Ty::F64 => call_args.push("&ret_out->f64_v".to_owned()),
            Ty::Struct(sid) => {
                let cname = c_pod_struct_name(&types.struct_def(sid).name, prefix);
                let _ = writeln!(out, "    {cname} pod_ret = {{0}};");
                call_args.push("&pod_ret".to_owned());
            }
            _ => unreachable!("checked by seam_fn_allowed"),
        }
    }
    call_args.push("out_trap_msg".to_owned());

    if let Ty::Struct(sid) = f.ret_ty {
        let cname = c_pod_struct_name(&types.struct_def(sid).name, prefix);
        let _ = writeln!(out, "    uint32_t st = {sym}({});", call_args.join(", "));
        let _ = writeln!(
            out,
            "    if (st == IBX_OK) {{ memcpy(ret_out->pod_ptr, &pod_ret, sizeof({cname})); }}"
        );
        out.push_str("    return st;\n}\n");
    } else {
        let _ = writeln!(out, "    return {sym}({});\n}}", call_args.join(", "));
    }
}
