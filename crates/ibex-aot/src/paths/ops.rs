//! @ref LLP 0037.000.000#3 — use noncollecting, nonreentrant probes.
//! Never overwrite a destination until a potentially failing operation
//! succeeds. The destination may also hold an input needed on a miss.
use super::*;
use Op::*;

fn capture(dst: u8, idx: u8) -> String {
    format!("v{dst}=unpack_sv(c,rd_u32(c+(uint32_t)fn+OFF_CL_UPVALS+{idx}u*4u));")
}

fn branch(inst: &Inst, target: usize) -> Option<String> {
    let guard = if target <= inst.pc {
        "if (*left<=1u) MISS; --*left;"
    } else {
        ""
    };
    let mut prefix = String::new();
    let cond = match inst.op {
        Jmp { .. } | Jmp32 { .. } => "1".into(),
        JTrue { cond, .. } => format!("inline_truthy(vm,c,v{cond})"),
        JFalse { cond, .. } => format!("!inline_truthy(vm,c,v{cond})"),
        JTypeOf { src, tag, .. } => format!("inline_typeof_matches(vm,c,v{src},{tag}u)"),
        JNullish { cond, .. } => format!("v{cond}==ETAG_UNDEFINED || v{cond}==ETAG_NULL"),
        JNotNullish { cond, .. } => format!("v{cond}!=ETAG_UNDEFINED && v{cond}!=ETAG_NULL"),
        JStrictEq { a, b, .. } => format!("ib4_equal(vm,v{a},v{b})"),
        JStrictNeq { a, b, .. } => format!("!ib4_equal(vm,v{a},v{b})"),
        JStrictEqI8 { a, imm, .. } => format!("u64_to_f64(v{a}) == {imm}"),
        JStrictNeqI8 { a, imm, .. } => format!("u64_to_f64(v{a}) != {imm}"),
        JLess { a, b, .. } | JLessN { a, b, .. } | JLeN { a, b, .. } => {
            prefix = numbers(a, b);
            let op = if matches!(inst.op, JLeN { .. }) {
                "<="
            } else {
                "<"
            };
            format!("u64_to_f64(v{a}) {op} u64_to_f64(v{b})")
        }
        IncAndJLessN { ra, rb, .. } if ra != rb => {
            let check = numbers(ra, rb);
            return Some(format!(
                "{{ {check} double x=u64_to_f64(v{ra})+1.; if (x<u64_to_f64(v{rb})) {{ {guard} v{ra}=f64_to_u64(x); goto at_{target}; }} v{ra}=f64_to_u64(x); }}"
            ));
        }
        _ => return None,
    };
    Some(format!(
        "{prefix} if ({cond}) {{ {guard} goto at_{target}; }}"
    ))
}

fn numbers(a: u8, b: u8) -> String {
    format!("if (v{a}>=FIRST_TAG_BITS || v{b}>=FIRST_TAG_BITS) MISS;")
}

pub(crate) fn emit(view: &ModuleView<'_>, inst: &Inst) -> Option<String> {
    if let Some(target) = inst.op.jump_target() {
        return branch(inst, target);
    }
    let assign = |dst, expr: String| format!("if (!({expr})) MISS; v{dst}=tmp;");
    let constant = |dst, number| {
        format!(
            "v{dst}=UINT64_C(0x{:016x});",
            crate::loop_opt::canonical_f64_bits(number)
        )
    };
    Some(match inst.op {
        Ret(r) => format!("*out=v{r}; return 1;"),
        RetUndef => "*out=ETAG_UNDEFINED; return 1;".into(),
        Mov { dst, src } => format!("v{dst}=v{src};"),
        LoadUndef(r) => format!("v{r}=ETAG_UNDEFINED;"),
        LoadNull(r) => format!("v{r}=ETAG_NULL;"),
        LoadTrue(r) => format!("v{r}=ETAG_TRUE;"),
        LoadFalse(r) => format!("v{r}=ETAG_FALSE;"),
        LoadZero(r) => format!("v{r}=0;"),
        LoadI8 { dst, imm } => constant(dst, imm.into()),
        LoadI32 { dst, imm } => constant(dst, imm.into()),
        LoadConstF64 { dst, idx } => constant(dst, view.const_f64(idx)?),
        LoadStr { dst, sid } => format!(
            "if (!vm->mod_strings[{sid}u]) MISS; v{dst}=PTAG_STRING|vm->mod_strings[{sid}u];"
        ),
        LoadGlobal(r) => format!("v{r}=PTAG_OBJECT|vm->global_obj;"),
        LoadThis(r) => format!("v{r}=tv;"),
        GetUpval { dst, idx } => capture(dst, idx),
        GetUpvals { dst, start, count } => {
            (0..count).map(|j| capture(dst + j, start + j)).collect()
        }
        LoadCell { dst, cell } => {
            format!("v{dst}=unpack_sv(c,rd_u32(c+(uint32_t)v{cell}+OFF_UPVAL_VALUE));")
        }
        StoreCell { cell, val } => format!(
            "if (!ibex_aot_store_slot(vm,c,(uint32_t)v{cell},OFF_UPVAL_VALUE,v{val})) MISS;"
        ),
        RequireObject { src } => format!("if (v{src}==ETAG_UNDEFINED || v{src}==ETAG_NULL) MISS;"),
        GetById { dst, obj, atom, ic } => {
            assign(dst, format!("ib4_read(vm,v{obj},{atom},ics+{ic},&tmp)"))
        }
        GetGlobalById { dst, ic, atom } => assign(
            dst,
            format!(
                "((uint8_t)ics[{ic}].entries[0].kind_epoch==PIC_OWN_INLINE || (uint8_t)ics[{ic}].entries[0].kind_epoch==PIC_OWN_OVERFLOW) && ics[{ic}].entries[0].shape_id && ics[{ic}].entries[0].shape_id==rd_u32(c+vm->global_obj+4) && ib4_read(vm,PTAG_OBJECT|vm->global_obj,{atom},ics+{ic},&tmp)"
            ),
        ),
        PutById { obj, val, atom, ic } => {
            format!("if (!ib4_write(vm,c,v{obj},v{val},{atom},ics+{ic})) MISS;")
        }
        GetLength { dst, obj } => assign(dst, format!("ib4_length(c,v{obj},&tmp)")),
        GetByVal { dst, obj, key } => assign(dst, format!("ib4_index(vm,c,v{obj},v{key},&tmp)==1")),
        GetByIdx { dst, obj, idx } => assign(
            dst,
            format!("ib4_index(vm,c,v{obj},f64_to_u64({idx}.0),&tmp)==1"),
        ),
        PutByVal { obj, key, val } => {
            format!("if (!ibex_aot_compact_put_by_val(vm,c,v{obj},v{key},v{val})) MISS;")
        }
        PutByIdx { obj, idx, val } => format!(
            "if (!ibex_aot_compact_put_by_val(vm,c,v{obj},f64_to_u64({idx}.0),v{val})) MISS;"
        ),
        PutOwnBySlot { obj, slot, val } => format!(
            "{{ if ((v{obj}&PTAG_MASK)!=PTAG_OBJECT) MISS; uint32_t m=rd_u32(c+(uint32_t)v{obj}); if ((m&(255u|FLAG_FROZEN|FLAG_IMMUTABLE_PROTO))!=CELL_OBJECT || {slot}u >= (m>>16) || !ibex_aot_store_slot(vm,c,(uint32_t)v{obj},OFF_OBJ_SLOTS+{slot}u*4,v{val})) MISS; }}"
        ),
        ArrayPush { arr, val } => {
            format!("if (!ibex_aot_try_array_push(vm,c,v{arr},v{val})) MISS;")
        }
        Construct { dst, base, argc } if argc <= 1 => {
            let args = if argc == 0 {
                "NULL".into()
            } else {
                format!("&v{}", base.checked_add(2)?)
            };
            assign(dst, format!("ib4_array(vm,c,v{base},{args},{argc}u,&tmp)"))
        }
        NewObject { dst, cap } => assign(dst, format!("ibex_aot_try_new_object(vm,c,{cap},&tmp)")),
        NewObjectWithBuffer { dst, tid } => {
            assign(dst, format!("ibex_aot_try_new_object_buf(vm,c,{tid},&tmp)"))
        }
        NewArray { dst, cap } => assign(dst, format!("ibex_aot_try_new_array(vm,c,{cap},&tmp)")),
        NewArrayWithBuffer { dst, tid } => {
            assign(dst, format!("ibex_aot_try_new_array_buf(vm,c,{tid},&tmp)"))
        }
        NewClosure { dst, fn_id, nuv } => assign(
            dst,
            format!("ibex_aot_try_new_closure(vm,c,{fn_id},{nuv},ETAG_UNDEFINED,&tmp)"),
        ),
        NewClosure1 { dst, fn_id, uv } => assign(
            dst,
            format!("ibex_aot_try_new_closure(vm,c,{fn_id},1,v{uv},&tmp)"),
        ),
        SetClosureUpval { cl, idx, val } => format!(
            "if (!ibex_aot_store_slot(vm,c,(uint32_t)v{cl},OFF_CL_UPVALS+4u*{idx},v{val})) MISS;"
        ),
        NewCell { dst, src } => assign(dst, format!("ibex_aot_try_new_cell(vm,c,v{src},&tmp)")),
        StrictEq { dst, a, b } => {
            format!("v{dst}=ib4_equal(vm,v{a},v{b}) ? ETAG_TRUE : ETAG_FALSE;")
        }
        StrictNeq { dst, a, b } => {
            format!("v{dst}=ib4_equal(vm,v{a},v{b}) ? ETAG_FALSE : ETAG_TRUE;")
        }
        Not { dst, src } => format!("v{dst}=inline_truthy(vm,c,v{src}) ? ETAG_FALSE : ETAG_TRUE;"),
        TypeOf { dst, src } => format!("v{dst}=inline_typeof_val(vm,c,v{src});"),
        _ => numeric(inst.op)?,
    })
}

fn numeric(op: Op) -> Option<String> {
    let unary = |dst: u8, src: u8, expr: &str| {
        format!(
            "{{ if(v{src}>=FIRST_TAG_BITS) MISS; double x=u64_to_f64(v{src}); v{dst}=f64_to_u64({expr}); }}"
        )
    };
    Some(match op {
        Neg { dst, src } => unary(dst, src, "-x"),
        AddI8N { dst, src, imm } => unary(dst, src, &format!("x + ({imm})")),
        IncDec { dst, old, delta: 0 } => unary(dst, old, "x"),
        IncDec { dst, old, delta } => unary(dst, old, &format!("x + ({delta})")),
        BitNot { dst, src } => unary(dst, src, "~js_to_i32(x)"),
        BitAndI8N { dst, src, imm } => unary(dst, src, &format!("js_to_i32(x) & ({imm})")),
        BitAndU16N { dst, src, imm } => unary(dst, src, &format!("js_to_i32(x) & {imm}")),
        ShlI8 { dst, src, imm } => unary(
            dst,
            src,
            &format!("(int32_t)((uint32_t)js_to_i32(x)<<({imm}&31))"),
        ),
        ShrI8 { dst, src, imm } => unary(dst, src, &format!("js_to_i32(x)>>({imm}&31)")),
        UShrI8 { dst, src, imm } => unary(dst, src, &format!("(uint32_t)js_to_i32(x)>>({imm}&31)")),
        Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b } => {
            let sign = match op {
                Lt { .. } => "<",
                Le { .. } => "<=",
                Gt { .. } => ">",
                _ => ">=",
            };
            format!(
                "{} v{dst}=u64_to_f64(v{a}) {sign} u64_to_f64(v{b}) ? ETAG_TRUE : ETAG_FALSE;",
                numbers(a, b)
            )
        }
        Add { dst, a, b }
        | AddN { dst, a, b }
        | Sub { dst, a, b }
        | SubN { dst, a, b }
        | Mul { dst, a, b }
        | MulN { dst, a, b }
        | Div { dst, a, b }
        | DivN { dst, a, b }
        | BitAnd { dst, a, b }
        | BitXor { dst, a, b }
        | BitOr { dst, a, b }
        | Shl { dst, a, b }
        | Shr { dst, a, b }
        | UShr { dst, a, b } => {
            let expr = match op {
                Add { .. } | AddN { .. } => "x+y",
                Sub { .. } | SubN { .. } => "x-y",
                Mul { .. } | MulN { .. } => "x*y",
                Div { .. } | DivN { .. } => "x/y",
                BitAnd { .. } => "js_to_i32(x) & js_to_i32(y)",
                BitXor { .. } => "js_to_i32(x) ^ js_to_i32(y)",
                BitOr { .. } => "js_to_i32(x) | js_to_i32(y)",
                Shl { .. } => "(int32_t)((uint32_t)js_to_i32(x)<<(js_to_i32(y)&31))",
                Shr { .. } => "js_to_i32(x)>>(js_to_i32(y)&31)",
                _ => "(uint32_t)js_to_i32(x)>>(js_to_i32(y)&31)",
            };
            format!(
                "{{ {} double x=u64_to_f64(v{a}), y=u64_to_f64(v{b}); v{dst}=f64_to_u64({expr}); }}",
                numbers(a, b)
            )
        }
        _ => return None,
    })
}
