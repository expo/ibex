//! @ref LLP 0004#named-native-calls — guarded calls after ordinary method lookup.

use super::{DecodedOp, EmitCtx};

/// Use the preceding load as a code-size hint. The generated C checks the actual callee.
pub(super) fn named_native_call(ctx: &EmitCtx<'_>, index: usize) -> Option<(&'static str, String)> {
    use DecodedOp::*;
    let name = |atom: u16| {
        ctx.view
            .string_entry(atom.into())
            .filter(|s| !s.is_two_byte)
            .map(|s| s.raw)
    };
    let origin = |reg| {
        // A wide call can move one operand per argument after loading its callee.
        let limit = match ctx.fa.insts[index].op {
            Call { argc, .. } => 12 + usize::from(argc),
            _ => 20,
        };
        for inst in ctx.fa.insts[index.saturating_sub(limit)..index]
            .iter()
            .rev()
        {
            let defs = crate::analyze::op_use_def(inst.op, ctx.fa.meta.num_regs).1;
            if defs.contains(reg) {
                return Some(inst.op);
            }
            if ctx.fa.label_pcs.contains(&inst.pc) {
                break;
            }
        }
        None
    };
    let stack_loop = ctx.fa.has_loops && !ctx.has_frame_slots;
    // Pair appends without nearby pops often build numeric buffers. Keep
    // this a bounded code-size hint. The call checks the live receiver.
    let stack_receiver = |receiver| {
        stack_loop
            && ctx.fa.insts[index.saturating_sub(128)..(index + 129).min(ctx.fa.insts.len())]
                .iter()
                .any(|inst| matches!(inst.op, CallProp0 { obj, atom, .. }
                    if obj == receiver && name(atom) == Some(b"pop")))
    };
    let binary = |atom, receiver, a0, a1| {
        let (builtin, op) = match name(atom)? {
            b"push" if stack_receiver(receiver) => {
                return Some((
                    "BID_ARRAY_PUSH",
                    format!("aot_push_refs(vm, cage, _tv, (const uint64_t[]){{ r{a0}, r{a1} }}, 2u, &_nret)"),
                ));
            }
            b"max" => ("BID_MATH_MAX", "ibex_js_max"),
            b"min" => ("BID_MATH_MIN", "ibex_js_min"),
            _ => return None,
        };
        Some((
            builtin,
            format!(
                "r{a0} < FIRST_TAG_BITS && r{a1} < FIRST_TAG_BITS && ((_nret = f64_to_u64({op}(u64_to_f64(r{a0}), u64_to_f64(r{a1})))), 1)"
            ),
        ))
    };
    let unary = |atom, a0| {
        let search = |bid| Some((bid, format!("ibex_try_str_indexof_1(cage, _nbid, _tv, r{a0}, &_nret)")));
        let (builtin, op) = match name(atom)? {
            // @ref LLP 0004#named-native-calls — avoid preparing a frame for a checked append.
            b"push" if ctx.has_frame_slots => {
                return Some((
                    "BID_ARRAY_PUSH",
                    format!("ibex_try_call_native_fast(vm, cage, BID_ARRAY_PUSH, _tv, (const uint64_t[]){{ r{a0} }}, 1u, &_nret)"),
                ));
            }
            b"push" => {
                return Some((
                    "BID_ARRAY_PUSH",
                    format!("aot_push_refs(vm, cage, _tv, (const uint64_t[]){{ r{a0} }}, 1u, &_nret)"),
                ));
            }
            b"exec" => {
                return Some((
                    "BID_REGEXP_EXEC",
                    format!("aot_exec_miss(vm, cage, _tv, r{a0}, &_nret)"),
                ));
            }
            b"round" => {
                return Some((
                    "BID_MATH_ROUND",
                    format!("inline_unary_math(BID_MATH_ROUND, r{a0}, &_nret)"),
                ));
            }
            b"includes" => return search("BID_STRING_INCLUDES"),
            b"indexOf" => return search("BID_STRING_INDEX_OF"),
            b"exp" => ("BID_MATH_EXP", "exp"),
            b"cos" => ("BID_MATH_COS", "cos"),
            b"sin" => ("BID_MATH_SIN", "sin"),
            b"sqrt" => ("BID_MATH_SQRT", "sqrt"),
            b"abs" => ("BID_MATH_ABS", "fabs"),
            b"floor" => ("BID_MATH_FLOOR", "floor"),
            b"ceil" => ("BID_MATH_CEIL", "ceil"),
            b"trunc" => ("BID_MATH_TRUNC", "trunc"),
            _ => return None,
        };
        Some((
            builtin,
            format!("r{a0} < FIRST_TAG_BITS && ((_nret = f64_to_u64({op}(u64_to_f64(r{a0})))), 1)"),
        ))
    };
    match ctx.fa.insts[index].op {
        Call {
            base,
            argc: argc @ 5..=16,
            ..
        } => {
            let GetById { atom, .. } = origin(base)? else {
                return None;
            };
            if name(atom)? != b"push" {
                return None;
            }
            let args = (0..argc)
                .map(|i| format!("r{}", usize::from(base) + 2 + usize::from(i)))
                .collect::<Vec<_>>()
                .join(", ");
            let this = base + 1;
            Some((
                "BID_ARRAY_PUSH",
                format!(
                    "(aot_push_refs(vm, cage, r{this}, (const uint64_t[]){{ {args} }}, {argc}u, &_nret) || ibex_try_call_native_fast(vm, cage, BID_ARRAY_PUSH, r{this}, (const uint64_t[]){{ {args} }}, {argc}u, &_nret))"
                ),
            ))
        }
        CallProp0 { atom, .. } if stack_loop && name(atom)? == b"pop" => Some((
            "BID_ARRAY_POP",
            "aot_pop_packed(cage, _tv, &_nret)".to_owned(),
        )),
        CallProp1 { atom, a0, .. } => match name(atom)? {
            b"toFixed" => Some((
                "BID_NUMBER_TO_FIXED",
                format!("try_to_fixed_two(vm, cage, _tv, r{a0}, &_nret)"),
            )),
            b"isArray" => Some((
                "BID_ARRAY_IS_ARRAY",
                format!("inline_try_array_is_array(vm, cage, r{a0}, &_nret)"),
            )),
            _ => unary(atom, a0),
        },
        // @ref LLP 0004#named-native-calls — only the live builtin can satisfy this hint.
        Call1 { dst, callee, a0 }
            if matches!(ctx.fa.insts.get(index + 1)?.op, JFalse { cond, .. } | JTrue { cond, .. } if cond == dst)
                && matches!(ctx.fa.insts.get(index.checked_sub(1)?)?.op, GetUpval { dst: r, .. } if r == callee) =>
        {
            Some(("BID_ARRAY_IS_ARRAY", format!("inline_try_array_is_array(vm, cage, r{a0}, &_nret)")))
        }
        Call1 { callee, a0, .. } => {
            let GetGlobalById { atom, .. } = origin(callee)? else {
                return None;
            };
            match name(atom)? {
                b"Number" => Some((
                    "BID_NUMBER_CTOR",
                    format!("try_short_decimal(vm, r{a0}, &_nret)"),
                )),
                b"String" => Some((
                    "BID_STRING_CTOR",
                    format!("(r{a0} & PTAG_MASK) == PTAG_STRING && ((_nret = r{a0}), 1)"),
                )),
                _ => None,
            }
        }
        // A getter or other effect in the argument separates the property
        // lookup from the call. Use the already resolved function and value.
        CallThis1 { callee, a0, .. } => {
            let GetById { atom, .. } = origin(callee)? else {
                return None;
            };
            unary(atom, a0)
        }
        CallProp2 { obj, atom, a0, a1, .. } => binary(atom, obj, a0, a1),
        CallThis2 { callee, this_r, a0, a1, .. } => {
            let GetById { atom, .. } = origin(callee)? else {
                return None;
            };
            binary(atom, this_r, a0, a1)
        }
        _ => None,
    }
}

// Compact loop calls bypass the expanded call emitter. Try the predicted
// builtin before the shared native dispatcher and keep its fallback intact.
pub(super) fn compact_native(ctx: &EmitCtx<'_>, index: usize, args: &[String], native_hint: bool, route: Option<u32>) -> Option<String> {
    use std::fmt::Write;
    let argc = args.len();
    let generic = !ctx.has_frame_slots || ctx.after_exit() || native_hint;
    let inline = !ctx.use_ool_helpers && ctx.fa.has_loops && argc > 0;
    let predicted = named_native_call(ctx, index)
        .filter(|(builtin, _)| {
            (generic && inline)
                || builtin.starts_with("BID_MATH_")
                || matches!(*builtin, "BID_ARRAY_PUSH" | "BID_ARRAY_POP" | "BID_REGEXP_EXEC" | "BID_ARRAY_IS_ARRAY")
        });
    if !generic && predicted.is_none() {
        return None;
    }
    let mut out = String::from(
        "      if (!_fl_hit && (_cv & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)_cv] == CELL_NATIVE_FN) { ",
    );
    if let Some((builtin, call)) = predicted {
        let _ = write!(
            out,
            "const uint8_t *_cl = cage + (uint32_t)_cv; uint32_t _nbid = rd_u32(_cl + 4); uint64_t _nret; if (_nbid == {builtin} && !rd_u32(_cl + OFF_NF_BOUND_CAP) && {call}) {{ _cret = _nret; _fl_hit = 1; }}"
        );
        if generic {
            out.push_str(" else ");
        }
    }
    if generic {
        // @ref LLP 0007.006#1-aot-inline-leaf-calls-monomorphic-getbyid-and-ctz-dead-register-clearing — compact native dispatch
        // The register ABI also admits five and six arguments. The
        // arity-specific native helpers only exist through four.
        if let Some(bid) = route {
            let args = if argc == 0 { "NULL".to_string() } else { format!("(uint64_t[]){{{}}}", args.join(", ")) };
            let _ = write!(out, "_fl_hit = ib4_route(vm,cage,_cv,_tv,{bid}u,{args},{argc}u,&_cret);");
        } else if inline && argc <= 4 {
            let _ = write!(
                out,
                "_fl_hit = ibex_aot_call_leaf_{argc}(vm, cage, _cv, _tv, {}, &_cret);",
                args.join(", ")
            );
        } else if argc > 0 {
            let _ = write!(
                out,
                "{{ uint64_t _na[{argc}] = {{ {} }}; _fl_hit = ibex_try_call_native_or_cap_fast(vm, cage, _cv, _tv, _na, {argc}u, &_cret); }}",
                args.join(", ")
            );
        } else {
            out.push_str(
                "_fl_hit = ibex_try_call_native_or_cap_fast(vm, cage, _cv, _tv, NULL, 0u, &_cret);",
            );
        }
    }
    out.push_str(" }\n");
    Some(out)
}

// @ref LLP 0004#named-native-calls — try the primitive prototype before object dispatch.
pub(super) fn primitive_lookup(name: Option<&[u8]>, ic: u8) -> String {
    let (guard, shape) = match name {
        Some(b"toFixed") => ("_cp_ov < FIRST_TAG_BITS", "SYNTH_SHAPE_NUMBER"),
        Some(b"includes" | b"indexOf") => ("(_cp_ov & PTAG_MASK) == PTAG_STRING", "SYNTH_SHAPE_STRING"),
        _ => return String::new(),
    };
    format!("{guard} ? !inline_pic_get_proto_synth(vm, cage, {shape}, &ics[{ic}u], &_cp_cv) : ")
}

pub(crate) fn static_method(name: Option<&[u8]>) -> bool {
    matches!(name, Some(b"isArray" | b"keys" | b"values" | b"entries" | b"assign" | b"from"))
}

pub(crate) fn prototype(name: Option<&[u8]>) -> Option<&'static str> {
    Some(match name? {
        b"push" | b"pop" | b"join" | b"sort" | b"map" | b"filter" => "SYNTH_SHAPE_ARRAY",
        b"call" | b"apply" => "SYNTH_SHAPE_FUNCTION",
        b"exec" | b"test" => "SYNTH_SHAPE_REGEXP",
        b"get" => "SYNTH_SHAPE_MAP",
        _ => return None,
    })
}
