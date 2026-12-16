//! Combine repeated immutable alphabet lookups and string appends in a
//! descending integer loop. No intermediate string or partially updated
//! register is visible outside the speculative block.
//! @ref LLP 0004#settled-decisions-post-blind-panel — preserve exact call and backedge costs
use crate::analyze::{DecodedOp::*, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt_guard::emit_array_guard;
use crate::loop_opt::affine::packed::COMMIT_FUEL;
use crate::loop_opt_guard::global_value;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if !ctx.frame_backed
        && ctx.fa.handlers.is_empty()
        && let Some(s) = build(ctx, top)
    {
        out.push_str(&s);
    }
}

fn build(ctx: &EmitCtx<'_>, top: usize) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts;
    let LoadZero(z) = code[top].op else {
        return None;
    };
    let Ge {
        dst: flag,
        a: index,
        b,
    } = code.get(top + 1)?.op
    else {
        return None;
    };
    let JTrue { cond, target } = code.get(top + 2)?.op else {
        return None;
    };
    let start = *fa.pc_to_idx.get(&target)?;
    let body = code.get(start..top)?;
    if !(5..=64).contains(&body.len())
        || b != z
        || cond != flag
        || [z, flag]
            .iter()
            .any(|&r| r == index || fa.live_in[start].contains(r))
    {
        return None;
    }
    let past = body.len() - 3;
    let GetGlobalById {
        dst: g,
        atom,
        ic: fun,
    } = body[past].op
    else {
        return None;
    };
    let Call1 {
        dst: c,
        callee,
        a0: digit,
    } = body[past + 1].op
    else {
        return None;
    };
    let Add { dst: text, a, b } = body[past + 2].op else {
        return None;
    };
    if a != text
        || b != c
        || callee != g
        || [text, index].contains(&g)
        || c == text
        || text == index
        || g == digit
        || [g, c].iter().any(|&r| fa.live_in[top].contains(r))
        || body[past + 1..]
            .iter()
            .any(|i| fa.label_pcs.contains(&i.pc))
    {
        return None;
    }
    let entry = ctx.view.string_entry(atom.into())?;
    if entry.is_two_byte {
        return None;
    }
    let id = *ctx.hints.unique_fn_by_name.get(entry.raw)?;
    let f = ctx.hints.analyses[id as usize].as_ref()?;
    if f.meta.num_params != 1
        || f.insts.len() != 3
        || !f.handlers.is_empty()
        || f.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
            != 0
    {
        return None;
    }
    let GetGlobalById {
        dst: t, ic: table, ..
    } = f.insts[0].op
    else {
        return None;
    };
    let CallProp1 {
        obj,
        a0: 0,
        dst,
        ic: method,
        ..
    } = f.insts[1].op
    else {
        return None;
    };
    if t == 0 || t != obj || !matches!(f.insts[2].op,Ret(r) if r==dst) {
        return None;
    }
    let array = body.iter().find_map(|i| match i.op {
        GetByVal { obj, .. } => Some(obj),
        _ => None,
    })?;
    let mut defs = RegSet::EMPTY;
    let mut bools = RegSet::EMPTY;
    for i in &body[..past] {
        let (uses, writes) = op_use_def(i.op, fa.meta.num_regs);
        if uses.contains(text) || writes.contains(text) || writes.contains(array) {
            return None;
        }
        if let LoadTrue(r) = i.op {
            bools.insert(r);
        }
        defs.union_with(writes);
    }
    if !defs.contains(index)
        || [text, array, index].iter().any(|&r| bools.contains(r))
        || [text, array].contains(&digit)
        || bools.contains(digit)
        || text == array
    {
        return None;
    }
    let prefix = ctx.prefix;
    let regs = f.meta.num_regs;
    let mut pre = format!(
        "    do {{ /* alphabet append scan */
        if (budget<=1u || vm->gc_stress || r{index}>f64_to_u64(1023.0) ||
            (r{text}&PTAG_MASK)!=PTAG_STRING || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
            fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{regs} ||
            vm->funcs[{id}].aot_fn!={prefix}_fn_{id}) break;
        const Pic4 *_ic=vm->funcs[{id}].ics;
        uint64_t _method;
        if (!inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_STRING,&_ic[{method}],&_method) ||
            (_method&PTAG_MASK)!=PTAG_OBJECT) break;
        uint64_t _mh; memcpy(&_mh,cage+(uint32_t)_method,8);
        if ((uint8_t)_mh!=CELL_NATIVE_FN || (_mh>>32)!=BID_STRING_CHAR_AT) break;\n"
    );
    emit_array_guard(&mut pre, array, false);
    global_value(&mut pre, "_cv", fun, "ics");
    global_value(&mut pre, "_table", table, "_ic");
    let _=writeln!(pre,"        if ((_cv&PTAG_MASK)!=PTAG_OBJECT || (_table&PTAG_MASK)!=PTAG_STRING) break;
        uint64_t _cl,_alphabet,_initial; uint32_t _mod;
        memcpy(&_cl,cage+(uint32_t)_cv,8);
        if ((uint8_t)_cl!=CELL_CLOSURE || (_cl>>32)!={id}u) break;
        memcpy(&_mod,cage+(uint32_t)_cv+20,4); if (_mod!=vm->cur_module_id) break;
        const uint8_t *_letters=cage+(uint32_t)_table, *_old=cage+(uint32_t)r{text};
        memcpy(&_alphabet,_letters,8); memcpy(&_initial,_old,8);
        if ((_alphabet&(255u|FLAG_TWO_BYTE))!=CELL_STRING_INLINE || (_initial&(255u|FLAG_TWO_BYTE))!=CELL_STRING_INLINE ||
            (_initial>>32)>1024u) break;
        uint8_t _buf[1024]; uint32_t _used=_initial>>32, _fuel=budget+4096u;
        memcpy(_buf,_old+OFF_STR_INLINE_DATA,_used);");
    let live = fa.live_in[top];
    for r in defs.union(fa.live_in[start]).iter() {
        if [text, array].contains(&r) {
            continue;
        }
        if bools.contains(r) {
            if !live.contains(r) {
                return None;
            }
            writeln!(
                pre,
                "        if (r{r}!=ETAG_TRUE && r{r}!=ETAG_FALSE) break;
        int64_t d{r}=r{r}==ETAG_TRUE;"
            )
            .ok()?;
        } else if live.contains(r) {
            writeln!(pre,"        if (r{r}>f64_to_u64(2147483647.0) || trunc(u64_to_f64(r{r}))!=u64_to_f64(r{r})) break;
        int64_t d{r}=(int64_t)u64_to_f64(r{r});").ok()?;
        } else {
            writeln!(pre, "        int64_t d{r}=0;").ok()?;
        }
    }
    let head = code[top].pc;
    let label = |pc| format!("E_{head}_{pc}");
    let fail = format!("E_{head}_miss");
    let mut scan = format!(
        "        while (d{index}>=0) {{
            if (--_fuel==0) goto {fail};\n"
    );
    let mut test = None;
    for (p, i) in body[..past].iter().enumerate() {
        let pc = i.pc;
        if p > 0 && fa.label_pcs.contains(&pc) {
            writeln!(scan, "{}: ;", label(pc)).ok()?;
        }
        let (mut uses, writes) = op_use_def(i.op, fa.meta.num_regs);
        if !writes.intersect(bools).is_empty() && !matches!(i.op, LoadTrue(_)) {
            return None;
        }
        let branch = |to| (to > pc && to <= head).then(|| label(to));
        let expr = match i.op {
            LoadTrue(_) => Some("1".to_string()),
            LoadZero(_) => Some("0".to_string()),
            LoadI8 { imm, .. } if imm >= 0 => Some(imm.to_string()),
            Mov { src, .. } => Some(format!("d{src}")),
            IncDec { old, delta, .. }
            | AddI8N {
                src: old,
                imm: delta,
                ..
            } => Some(format!("d{old}+({delta})")),
            GetGlobalById { atom, ic, .. } => {
                let selected = body[..past]
                    .iter()
                    .rev()
                    .find_map(|j| match j.op {
                        GetGlobalById { atom: k, ic, .. } if k == atom => Some(ic),
                        _ => None,
                    })
                    .unwrap_or(ic);
                global_value(&mut pre, &format!("_g{pc}"), selected, "ics");
                writeln!(pre,"        if (_g{pc}>f64_to_u64(2147483647.0) || trunc(u64_to_f64(_g{pc}))!=u64_to_f64(_g{pc})) break;").ok()?;
                Some(format!("(int64_t)u64_to_f64(_g{pc})"))
            }
            GetByVal { obj, key, .. } if obj == array && key != obj => {
                uses.remove(array);
                writeln!(scan,"            if ((uint64_t)d{key}>=_len{array}) goto {fail};
            uint64_t _x{pc}; memcpy(&_x{pc},_data{array}+8u*d{key},8);
            if (_x{pc}>f64_to_u64(2147483647.0) || trunc(u64_to_f64(_x{pc}))!=u64_to_f64(_x{pc})) goto {fail};").ok()?;
                Some(format!("(int64_t)u64_to_f64(_x{pc})"))
            }
            Shl { a, b, .. } => Some(format!("(int32_t)((uint32_t)d{a}<<(d{b}&31))")),
            Shr { a, b, .. } => Some(format!("d{a}>>(d{b}&31)")),
            Add { a, b, .. }
            | Sub { a, b, .. }
            | BitOr { a, b, .. }
            | BitAnd { a, b, .. }
            | Le { a, b, .. }
            | Gt { a, b, .. } => {
                let op = match i.op {
                    Add { .. } => "+",
                    Sub { .. } => "-",
                    BitOr { .. } => "|",
                    BitAnd { .. } => "&",
                    Le { .. } => "<=",
                    _ => ">",
                };
                if matches!(i.op, Le { .. } | Gt { .. }) {
                    let r = writes.iter().next()?;
                    if !matches!(body.get(p+1)?.op,JFalse{cond,..} if cond==r)
                        || fa.label_pcs.contains(&body[p + 1].pc)
                        || fa.live_in[start + p + 2].contains(r)
                    {
                        return None;
                    }
                    test = Some(r);
                }
                Some(format!("d{a}{op}d{b}"))
            }
            JFalse { cond, target }
                if bools.contains(cond)
                    || (test.take() == Some(cond) && !fa.live_in_at_pc(target).contains(cond)) =>
            {
                uses.remove(cond);
                writeln!(scan, "            if (!d{cond}) goto {};", branch(target)?).ok()?;
                None
            }
            JLess { a, b, target } => {
                writeln!(scan, "            if (d{a}<d{b}) goto {};", branch(target)?).ok()?;
                None
            }
            Jmp { target } | Jmp32 { target } => {
                writeln!(scan, "            goto {};", branch(target)?).ok()?;
                None
            }
            _ => return None,
        };
        if uses.contains(array) || !uses.intersect(bools).is_empty() {
            return None;
        }
        if let Some(e) = expr {
            let r = writes.iter().next()?;
            let min = if r == index { -1 } else { 0 };
            writeln!(
                scan,
                "            d{r}={e}; if (d{r}<{min} || d{r}>2147483647) goto {fail};"
            )
            .ok()?;
        }
    }
    writeln!(scan,"{}: ;
            if (--_fuel==0 || (uint64_t)d{digit}>=(_alphabet>>32) || _used==sizeof(_buf)) goto {fail};
            _buf[_used++]=_letters[OFF_STR_INLINE_DATA+d{digit}];
{}: ;
        }}
        uint32_t _sz=(_used+23u)&~7u, _off=vm->nursery_ptr;
        if (_off>vm->nursery_end || _sz>vm->nursery_end-_off) break;
        {COMMIT_FUEL}
        vm->nursery_ptr=_off+_sz;
        uint8_t *_s=cage+_off;
        uint64_t _len=(uint64_t)_used<<32, _h=_len|CELL_STRING_INLINE;
        memset(_s+_sz-8,0,8); memcpy(_s,&_h,8); memcpy(_s+8,&_len,8);
        memcpy(_s+OFF_STR_INLINE_DATA,_buf,_used);
        r{text}=PTAG_STRING|_off;",label(body[past].pc),label(head)).ok()?;
    for r in defs.intersect(live).iter() {
        if bools.contains(r) {
            writeln!(scan, "        r{r}=d{r}?ETAG_TRUE:ETAG_FALSE;").ok()?;
        } else {
            writeln!(scan, "        r{r}=f64_to_u64((double)d{r});").ok()?;
        }
    }
    writeln!(scan, "{fail}: ;\n    }} while (0);").ok()?;
    pre.push_str(&scan);
    Some(pre)
}
