//! @ref LLP 0031.021#numeric-output-loops — commit at the final typed store.
use super::{Context, declare, math_guard, numeric};
use crate::analyze::{DecodedOp::*, RegSet, op_use_def};
use crate::loop_opt::emit_unboxed_body;
use crate::loop_opt_typed::{emit_binary_math, emit_unary_math, resolve_math_intrinsic};
use std::fmt::Write;

pub(super) fn emit(ctx: &Context<'_>, top: usize) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts;
    let pc = code[top].pc;
    let GetLength { dst: len, obj } = code[top].op else {
        return None;
    };
    let JLess {
        a: index,
        b,
        target,
    } = code.get(top + 1)?.op
    else {
        return None;
    };
    if b != len
        || len == obj
        || index == len
        || index == obj
        || !matches!(code.get(top + 2)?.op, Jmp { .. })
        || target != code.get(top + 3)?.pc
    {
        return None;
    }
    let mut arrays = RegSet::EMPTY;
    arrays.insert(obj);
    let mut writes = RegSet::EMPTY;
    let back = code[top..]
        .iter()
        .take(96)
        .position(|i| matches!(i.op,Jmp {target} if target == pc))?
        + top;
    for inst in &code[top..back] {
        if let GetByVal {
            obj: source, key, ..
        } = inst.op
        {
            if key != index {
                return None;
            }
            arrays.insert(source);
        }
        writes.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
    }
    if arrays.len() > 3
        || !arrays.intersect(writes).is_empty()
        || !arrays.difference(fa.live_in[top]).is_empty()
    {
        return None;
    }
    let inputs = fa.live_in[top].difference(arrays);
    let mut nums = inputs;
    let mut regs = inputs;
    let mut guards = String::new();
    let mut body = String::new();
    let mut global = None;
    let mut method = None;
    let mut pos = top + 3;
    let mut stored = false;
    let mut branch = None;
    // Follow one forward path. A taken conditional retries the entire current
    // iteration at the original header, with no speculative writes visible.
    while pos < back {
        if let Some((join, skipped)) = branch {
            if pos > join {
                return None;
            }
            if pos == join {
                if global.is_some() {
                    return None;
                }
                nums = nums.intersect(skipped);
                body.push_str("            }\n");
                branch = None;
            }
        }
        let inst = code.get(pos)?;
        let (uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        if defs.contains(obj) {
            return None;
        }
        let mut call = None;
        let mut args = uses;
        match inst.op {
            GetByVal {
                dst,
                obj: source,
                key,
            } if !stored => {
                if global.is_some_and(|(r, _)| dst == r) || method.is_some_and(|(r, _, _)| dst == r)
                {
                    return None;
                }
                args.remove(source);
                writeln!(body,"            if (!(_d{key} >= 0 && _d{key} < _size) || (uint32_t)_d{key} != _d{key}) break;
            memcpy(&_d{dst}, _p{source} + 8u*(size_t)_d{key}, 8);").ok()?;
            }
            Jmp { target } if target > inst.pc && global.is_none() && !stored => {
                pos = *fa.pc_to_idx.get(&target)?;
                continue;
            }
            JLess { a, b, target } if !stored && global.is_none() => {
                // A forward arm can do any supported read-only work. The
                // skipped path retains its own set of known numeric values.
                if branch.is_none()
                    && let Jmp { target: end } = code.get(pos + 1)?.op
                    && code.get(pos + 2)?.pc == target
                    && !matches!(code[pos+2].op, Jmp { .. })
                    && target < end
                    && end < code[back].pc
                {
                    if !args.difference(nums).is_empty() {
                        return None;
                    }
                    branch = Some((*fa.pc_to_idx.get(&end)?, nums));
                    writeln!(body, "            if (_d{a} < _d{b}) {{").ok()?;
                    pos += 2;
                    continue;
                }
                writeln!(body, "            if (_d{a} < _d{b}) break;").ok()?;
            }
            GetGlobalById { dst, atom, ic } if fa.needs_ics && !stored && global.is_none() => {
                let name = ctx.view.string_entry(atom.into())?;
                if name.is_two_byte || name.raw != b"Math" {
                    return None;
                }
                global = Some((dst, ic));
                nums.remove(dst);
                pos += 1;
                continue;
            }
            GetById {
                dst,
                obj: receiver,
                atom,
                ic,
            } if method.is_none() && receiver == global?.0 && dst != receiver => {
                method = Some((dst, atom, ic));
                nums.remove(dst);
                pos += 1;
                continue;
            }
            CallProp1 {
                dst,
                obj: receiver,
                atom,
                ic,
                a0,
            } if method.is_none() && receiver == global?.0 => {
                call = Some((dst, atom, ic, a0, None));
            }
            CallThis1 {
                dst,
                callee,
                this_r,
                a0,
            } if this_r == global?.0 && callee == method?.0 => {
                call = Some((dst, method?.1, method?.2, a0, None));
            }
            CallThis2 {
                dst,
                callee,
                this_r,
                a0,
                a1,
            } if this_r == global?.0 && callee == method?.0 => {
                call = Some((dst, method?.1, method?.2, a0, Some(a1)));
            }
            PutByVal {
                obj: array,
                key,
                val,
            } if !stored && array == obj && key == index && global.is_none() => {
                args.remove(obj);
                if val == obj || branch.is_some() {
                    return None;
                }
                writeln!(body,"            if (!(_d{key} >= 0 && _d{key} < _size) || (uint32_t)_d{key} != _d{key}) break;
            {{ uint64_t bits = f64_to_u64(_d{val}); memcpy(_data + 8u*(size_t)_d{key}, &bits, 8); }}").ok()?;
                stored = true;
            }
            _ if numeric(inst).is_some() => {
                if global.is_some_and(|(r, _)| defs.contains(r))
                    || method.is_some_and(|(r, _, _)| defs.contains(r))
                {
                    return None;
                }
                emit_unboxed_body(
                    &mut body,
                    ctx.view,
                    std::slice::from_ref(inst),
                    None,
                    "            ",
                );
            }
            _ => return None,
        }
        if let Some((dst, atom, ic, a0, a1)) = call {
            let (_, gi) = global.take()?;
            method = None;
            args = RegSet::EMPTY;
            args.insert(a0);
            let (bid, op) = resolve_math_intrinsic(ctx.view, atom, 1 + u8::from(a1.is_some()))?;
            guards.push_str("        { Pic4 *_sites = ics;\n");
            math_guard(&mut guards, gi, ic, bid);
            guards.push_str(
                "        if (rd_u32(cage + (uint32_t)_method + OFF_NF_BOUND_CAP)) break; }\n",
            );
            if let Some(y) = a1 {
                args.insert(y);
                if !matches!(op, "js_min" | "js_max") {
                    return None;
                }
                emit_binary_math(&mut body, dst, a0, y, op, "            ");
            } else {
                emit_unary_math(&mut body, dst, a0, op, "            ");
            }
        }
        if !args.difference(nums).is_empty() {
            return None;
        }
        nums.union_with(defs);
        regs.union_with(defs);
        pos += 1;
    }
    if pos != back
        || global.is_some()
        || branch.is_some()
        || (!stored && arrays.len() == 1 && guards.is_empty())
        || !inputs.difference(nums).is_empty()
        || !writes.contains(index)
    {
        return None;
    }
    let prefix = ctx.prefix;
    let rw = u8::from(stored);
    for r in arrays.iter() {
        if r == obj {
            writeln!(guards, "        const uint8_t *_p{r} = _data; (void)_p{r};").ok()?;
        } else {
            writeln!(guards,"        uint8_t *_p{r}; uint32_t _n{r};
        if (!{prefix}_ta_hoist_resolve(vm,cage,r{r},0,&_p{r},&_n{r},&_kind) || _kind != 8u || _n{r} < _size) break;").ok()?;
        }
    }
    let mut out = format!(
        "    do {{ /* numeric output loop */
        uint8_t *_data; uint32_t _size; uint16_t _kind; uint64_t _length;
        if (budget <= 1u || vm->gc_stress || !rd_u32(cage + vm->global_obj + OFF_HDR_EXTRA) ||
            !{prefix}_ta_hoist_resolve(vm,cage,r{obj},{rw},&_data,&_size,&_kind) || _kind != 8u ||
            !ibex_aot_get_length(vm,cage,r{obj},&_length) || u64_to_f64(_length) != _size) break;
{guards}"
    );
    for r in inputs.iter() {
        writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;").ok()?;
    }
    declare(&mut out, regs, inputs);
    writeln!(
        out,
        "        while (budget > 1u && _d{index} < _size) {{
{body}            --budget;"
    )
    .ok()?;
    for r in inputs.intersect(writes).iter() {
        writeln!(out, "            r{r} = f64_to_u64(_d{r});").ok()?;
    }
    out.push_str("        }\n    } while (0);\n");
    Some(out)
}
