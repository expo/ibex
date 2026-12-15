//! Hoist read-only collection accessors in an indexed method loop. The
//! callback can update ordinary fields, but never a property used to find
//! the backing array. Shape and target misses leave the current iteration
//! to the original code.
//! @ref LLP 0004#settled-decisions-post-blind-panel — no safepoints or partially committed iterations

use super::{EmitCtx, FuncAnalysis, guard_closure, wrapper};
use crate::analyze::DecodedOp::*;
use std::fmt::Write;

#[derive(Clone, Copy)]
struct Access {
    method: u16,
    ic: u8,
    id: u32,
    field: u16,
    field_ic: u8,
}

fn access(
    fa: &FuncAnalysis,
    method: u16,
    ic: u8,
    indexed: bool,
) -> Option<(Access, Option<(u16, u8)>)> {
    if fa.meta.flags
        & (ibex_bc::FUNC_FLAG_CLASS_CTOR
            | ibex_bc::FUNC_FLAG_NEEDS_ARGC
            | ibex_bc::FUNC_FLAG_ASYNC
            | ibex_bc::FUNC_FLAG_GENERATOR)
        != 0
        || !fa.handlers.is_empty()
        || fa.meta.num_params != u16::from(indexed)
        || fa.meta.num_regs > 12
        || fa.insts.len() != 4
    {
        return None;
    }
    let LoadThis(this) = fa.insts[0].op else {
        return None;
    };
    let GetById {
        dst: array,
        obj,
        atom: field,
        ic: field_ic,
    } = fa.insts[1].op
    else {
        return None;
    };
    let Ret(result) = fa.insts[3].op else {
        return None;
    };
    if obj != this || (indexed && (this == 0 || array == 0)) {
        return None;
    }
    let next = match fa.insts[2].op {
        GetLength { dst, obj } if !indexed && dst == result && obj == array => None,
        GetByVal { dst, obj, key: 0 } if indexed && dst == result && obj == array => None,
        CallProp0 { dst, obj, atom, ic } if !indexed && dst == result && obj == array => {
            Some((atom, ic))
        }
        CallProp1 {
            dst,
            obj,
            a0: 0,
            atom,
            ic,
        } if indexed && dst == result && obj == array => Some((atom, ic)),
        _ => return None,
    };
    Some((
        Access {
            method,
            ic,
            id: fa.fn_id,
            field,
            field_ic,
        },
        next,
    ))
}

// Both projections must walk the same fields. The size and element
// operations can each be direct or delegate through a wrapper.
fn paths(ctx: &EmitCtx<'_>, atom: u16, ic: u8, indexed: bool, depth: u8) -> Vec<Vec<Access>> {
    let mut result = Vec::new();
    if let Some(ids) = ctx.hints.method_targets.get(&atom) {
        for &id in ids.iter().take(6) {
            let Some(fa) = &ctx.hints.analyses[id as usize] else {
                continue;
            };
            let Some((step, next)) = access(fa, atom, ic, indexed) else {
                continue;
            };
            if let Some((inner, site)) = next {
                if depth == 0 {
                    continue;
                }
                for mut path in paths(ctx, inner, site, indexed, depth - 1) {
                    path.insert(0, step);
                    result.push(path);
                }
            } else {
                result.push(vec![step]);
            }
        }
    }
    result
}

fn emit_path(out: &mut String, ctx: &EmitCtx<'_>, path: &[Access], receiver: u8, array: &str) {
    let _ = writeln!(
        out,
        "        uint64_t {array} = r{receiver}; {{ Pic4 *_sites = ics; uint64_t _cv;"
    );
    for step in path {
        let Access {
            method,
            ic,
            id,
            field,
            field_ic,
        } = *step;
        let _ = writeln!(
            out,
            "        if (!aot_get_callee(vm, cage, {array}, {method}u, &_sites[{ic}u], &_cv)) break;"
        );
        guard_closure(out, "_cv", ctx.prefix, id);
        let _ = writeln!(out, "        _sites = vm->funcs[{id}u].ics;
        if (!ibex_aot_get_callee(vm, cage, {array}, {field}u, &_sites[{field_ic}u], &{array}) || ({array} & PTAG_MASK) != PTAG_OBJECT) break;");
    }
    out.push_str("        }\n");
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if ctx.use_ool_helpers || !ctx.fa.handlers.is_empty() {
        return;
    }
    let code = &ctx.fa.insts[top..];
    if code.len() < 7 {
        return;
    }
    let CallProp0 {
        dst: limit,
        obj: recv,
        atom: size,
        ic: size_ic,
    } = code[0].op
    else {
        return;
    };
    let (JLess {
        a: index,
        b,
        target,
    }
    | JLessN {
        a: index,
        b,
        target,
    }) = code[1].op
    else {
        return;
    };
    let (Jmp { target: exit } | Jmp32 { target: exit }) = code[2].op else {
        return;
    };
    let CallProp1 {
        dst: elem,
        obj: source,
        a0,
        atom: at,
        ic: at_ic,
    } = code[3].op
    else {
        return;
    };
    let CallProp0 {
        dst,
        obj,
        atom: action,
        ic,
    } = code[4].op
    else {
        return;
    };
    let (AddI8N {
        dst: inc,
        src,
        imm: 1,
    }
    | IncDec {
        dst: inc,
        old: src,
        delta: 1,
    }) = code[5].op
    else {
        return;
    };
    let (Jmp { target: back } | Jmp32 { target: back }) = code[6].op else {
        return;
    };
    let live = ctx.fa.live_in[top];
    if recv == index
        || recv != source
        || limit != b
        || target != code[3].pc
        || exit <= code[6].pc
        || index != a0
        || index != inc
        || index != src
        || elem != obj
        || code[0].pc != back
        || [limit, elem, dst]
            .iter()
            .any(|&r| live.contains(r) || r == index || r == recv)
    {
        return;
    }
    let lengths = paths(ctx, size, size_ic, false, 1);
    let elements = paths(ctx, at, at_ic, true, 1);
    let Some((len, get)) = lengths.iter().find_map(|len| {
        elements
            .iter()
            .find(|get| get.iter().map(|s| s.field).eq(len.iter().map(|s| s.field)))
            .map(|get| (len, get))
    }) else {
        return;
    };
    // Different property names cannot denote the same ordinary slot,
    // even if an element refers back to the collection or its prototype.
    let distinct = |atom: u16| {
        let name = |a: u16| {
            ctx.view
                .string_entry(u32::from(a))
                .filter(|s| !s.is_two_byte)
                .map(|s| s.raw)
        };
        name(atom).is_some_and(|key| {
            name(action).is_some_and(|v| v != key)
                && len.iter().chain(get).all(|s| {
                    [s.method, s.field]
                        .iter()
                        .all(|&a| name(a).is_some_and(|v| v != key))
                })
        })
    };
    let Some(ids) = ctx.hints.method_targets.get(&action) else {
        return;
    };
    let mut calls = String::new();
    let mut count = 0;
    let mut leaf_calls = String::new();
    let prefix = ctx.prefix;
    let mut copy = None;
    let cost = len.len() + get.len() + 1;
    for &id in ids {
        let Some(fa) = &ctx.hints.analyses[id as usize] else {
            continue;
        };
        if fa
            .insts
            .iter()
            .any(|i| matches!(i.op,PutById{atom,..} if !distinct(atom)))
        {
            continue;
        }
        if let Some(code) = wrapper(ctx, fa, &[], dst, false) {
            if copy.is_none() {
                copy = super::method_copy::emit(ctx, fa, ic, cost);
            }
            calls.push_str(&code);
            count += 1;
        } else if ctx.hints.dispatch_leaf_set.contains(&id)
            && fa.meta.num_params == 0
            && fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) == 0
            && !fa.insts.iter().any(|i| {
                matches!(
                    i.op,
                    CallProp0 { .. }
                        | CallProp1 { .. }
                        | CallProp2 { .. }
                        | NewObjectWithBuffer { .. }
                        | PutOwnBySlot { .. }
                )
            })
        {
            leaf_calls.push_str("        if (!_wrapped) do {\n");
            guard_closure(&mut leaf_calls, "_cp_cv", prefix, id);
            let _ = writeln!(leaf_calls,"          uint64_t _unused;
          if (!{prefix}_fast_leaf_{id}(vm, cage, (uint32_t)_cp_cv, vm->funcs[{id}u].ics, _cp_ov, ETAG_UNDEFINED, ETAG_UNDEFINED, ETAG_UNDEFINED, &_unused)) break;
          --budget; _wrapped = 1;");
            // A prototype method remains the same across equal receiver
            // shapes. Own methods can differ even on adjacent equal shapes.
            if fa.insts.len() > 4 {
                let _ = writeln!(leaf_calls, "          uint64_t _h, _cv; uint32_t _holder;
          memcpy(&_h, cage + _sv, 8);
          uint32_t _shape = (uint32_t)(_h >> 32);
          if ((uint8_t)_h != CELL_OBJECT || !_shape ||
              !aot_loop_method(vm, cage, &ics[{ic}], _shape, &_cv, &_holder) || _cv != _cp_cv) break;
          while (_i + 1u < _len && budget > 2u * {cost}u + 1u) {{
              uint32_t _next; memcpy(&_next, cage + _st + 16 + (size_t)(_i + 1u) * 4u, 4);
              if ((_next & STAG_MASK) != STAG_OBJECT) break;
              memcpy(&_h, cage + _next, 8);
              if ((uint8_t)_h != CELL_OBJECT || (uint32_t)(_h >> 32) != _shape) break;
              if (!{prefix}_fast_leaf_{id}(vm, cage, (uint32_t)_cv, vm->funcs[{id}u].ics, PTAG_OBJECT | (uint64_t)_next, ETAG_UNDEFINED, ETAG_UNDEFINED, ETAG_UNDEFINED, &_unused)) break;
              ++_i; budget -= {cost}u + 1u;
          }}");
            }
            leaf_calls.push_str("        } while (0);\n");
            count += 1;
        }
    }
    if count == 0 || count > 6 {
        return;
    }
    let copy = copy.unwrap_or_default();
    let _ = writeln!(
        out,
        "    do {{ /* indexed collection methods */
        if (budget <= {cost}u + 3u || r{index} >= FIRST_TAG_BITS || vm->aot_depth + 1u >= IBEX_AOT_MAX_DEPTH ||
            vm->frames_end - fp < 3 || vm->reg_stack_end - (fp->regs + fp->num_regs) < 36) break;
        double _start = u64_to_f64(r{index});
        if (!(_start >= 0.0 && _start <= 2147483647.0 && trunc(_start) == _start)) break;"
    );
    emit_path(out, ctx, len, recv, "_length_array");
    emit_path(out, ctx, get, recv, "_array");
    let _=writeln!(out, "        if (_length_array != _array) break;
        const uint8_t *_arr = cage + (uint32_t)_array; uint32_t _m, _len, _st, _props;
        memcpy(&_m, _arr, 4); memcpy(&_len, _arr + 4, 4); memcpy(&_st, _arr + 12, 4); memcpy(&_props, _arr + 16, 4);
        if ((_m & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (_m >> 16) != 1u || _props || !_st) break;
        uint32_t _sl; memcpy(&_sl, cage + _st + 8, 4); if (_sl < _len) _len = _sl;
        uint32_t _i = (uint32_t)_start;
        for (; _i < _len && budget > {cost}u + 3u; ++_i) {{
{copy}            if (_i >= _len || budget <= {cost}u + 3u) break;
            uint32_t _sv; memcpy(&_sv, cage + _st + 16 + (size_t)_i * 4u, 4);
            if ((_sv & STAG_MASK) != STAG_OBJECT) break;
            uint64_t _cp_ov = PTAG_OBJECT | (uint64_t)_sv, _cp_cv;
            if (!aot_get_callee(vm, cage, _cp_ov, {action}u, &ics[{ic}u], &_cp_cv)) break;
            int _wrapped = 0;
{calls}{leaf_calls}            if (!_wrapped) break;
            budget -= {cost}u;
        }}
        if (_i != _start) r{index} = f64_to_u64((double)_i);
    }} while (0);");
}
