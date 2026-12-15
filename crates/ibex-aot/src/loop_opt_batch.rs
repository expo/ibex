//! Batch counted loops which add the result of a word kernel into a dense
//! array. The callee can change elements but cannot change property slots,
//! allocate, or invoke JS. All fallible work precedes the call.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact exits and fuel
use crate::analyze::{DecodedOp::*, Inst, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt_affine::emit_array_guard;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if !ctx.hints.word_calls.is_empty()
        && ctx.fa.handlers.is_empty()
        && !ctx.frame_backed
        && let Some(code) = generate(ctx, top)
    {
        out.push_str(&code);
    }
}

fn jump(i: &Inst) -> Option<usize> {
    match i.op {
        Jmp { target } | Jmp32 { target } => Some(target),
        _ => None,
    }
}

pub(crate) fn global(out: &mut String, name: &str, ic: u8) {
    global_value(out, name, ic, "ics");
    let _ = writeln!(out, "        if ({name} >= FIRST_TAG_BITS) break;");
}

pub(crate) fn global_value(out: &mut String, name: &str, ic: u8, table: &str) {
    let _ = writeln!(
        out,
        "        uint64_t {name}; {{
            const uint8_t *g = cage + vm->global_obj; uint64_t h; memcpy(&h,g,8);
            const PicEntry *e = {table}[{ic}].entries;
            if (!e->shape_id || e->shape_id != (uint32_t)(h >> 32)) break;
            uint32_t cap = (uint16_t)(h >> 16), slot = e->slot;
            if ((e->kind_epoch & 255u) == PIC_OWN_OVERFLOW) slot += cap;
            else if ((e->kind_epoch & 255u) != PIC_OWN_INLINE || slot >= cap) break;
            if (!inline_read_own_slot(cage,g,cap,slot,&{name})) break;
        }}"
    );
}

fn generate(ctx: &EmitCtx<'_>, top: usize) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts[top..];
    let test = code
        .iter()
        .take(5)
        .position(|i| !matches!(i.op, GetById { .. }))?;
    let JLess {
        a: index,
        b: limit,
        target,
    } = code[test].op
    else {
        return None;
    };
    if jump(code.get(test + 1)?).is_none() || code.get(test + 2)?.pc != target {
        return None;
    }
    let call = code
        .iter()
        .take(52)
        .position(|i| matches!(i.op, Call { .. }))?;
    if call <= test + 2 {
        return None;
    }
    let Call {
        dst: ret,
        base,
        argc,
    } = code[call].op
    else {
        return None;
    };
    let Add {
        dst: sum,
        a: old,
        b,
    } = code.get(call + 1)?.op
    else {
        return None;
    };
    let PutByVal { obj, key, val } = code.get(call + 2)?.op else {
        return None;
    };
    if b != ret
        || old == ret
        || val != sum
        || [ret, sum].contains(&key)
        || u16::from(base) + u16::from(argc) + 1 >= fa.meta.num_regs
    {
        return None;
    }

    // A forward jump can lead to the test of a secondary carry loop.
    // On a taken branch resume at its test, after the committed store.
    let mut next = call + 3;
    let mut check = None;
    let mut skipped = RegSet::EMPTY;
    if let Some(pc) = jump(code.get(next)?) {
        let start = fa.pc_to_idx.get(&pc)?.checked_sub(top)?;
        if start <= next {
            return None;
        }
        let GetByVal {
            obj: o,
            key: k,
            dst: v,
        } = code.get(start)?.op
        else {
            return None;
        };
        let GetGlobalById { ic, dst: g, .. } = code.get(start + 1)?.op else {
            return None;
        };
        let Ge { dst: flag, a, b } = code.get(start + 2)?.op else {
            return None;
        };
        let JTrue { cond, target } = code.get(start + 3)?.op else {
            return None;
        };
        if o != obj
            || v == g
            || a != v
            || b != g
            || flag != cond
            || target >= pc
            || [ret, sum].contains(&k)
        {
            return None;
        }
        check = Some((pc, k, ic, start));
        next = start + 4;
        for r in [v, g, flag] {
            skipped.insert(r);
        }
    }
    if !matches!(code.get(next)?.op,AddI8N{dst,src,imm:1} | IncDec{dst,old:src,delta:1} if dst==index && src==index)
        || jump(code.get(next + 1)?)? != code[0].pc
        || skipped.contains(index)
        || !skipped.intersect(fa.live_in[top]).is_empty()
    {
        return None;
    }
    let mut written = RegSet::EMPTY;
    for i in &code[..call + 3] {
        written.union_with(op_use_def(i.op, fa.meta.num_regs).1);
    }
    if written.contains(obj)
        || written.contains(index)
        || !written.intersect(fa.live_in[top]).is_empty()
    {
        return None;
    }
    let mut pre = String::from("    do { /* batched word calls */\n");
    emit_array_guard(&mut pre, obj, false);
    let mut body = String::from("        while (budget > 1u) {\n");
    let mut invariant = vec![None; fa.meta.num_regs as usize];
    for r in fa.live_in[top].iter() {
        if r != index {
            invariant[r as usize] = Some(format!("r{r}"));
        }
        writeln!(body, "            uint64_t _w{r} = r{r};").ok()?;
    }
    for r in written.iter() {
        writeln!(body, "            uint64_t _w{r};").ok()?;
    }
    for (pos, i) in code[..call].iter().enumerate() {
        let pc = i.pc;
        let mut fixed = None;
        let (dst, expr) = match i.op {
            JLess { .. } if pos == test => {
                writeln!(body,"            if (_w{index} >= FIRST_TAG_BITS || _w{limit} >= FIRST_TAG_BITS || !(u64_to_f64(_w{index}) < u64_to_f64(_w{limit}))) break;").ok()?;
                continue;
            }
            Jmp { .. } | Jmp32 { .. } if pos == test + 1 => continue,
            GetById {
                dst,
                obj: o,
                atom,
                ic,
            } => {
                let src = invariant[o as usize].as_ref()?;
                writeln!(
                    pre,
                    "        uint64_t _f{pc};
        if (({src} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t){src}] != CELL_OBJECT ||
            !ibex_aot_get_callee(vm,cage,{src},{atom}u,&ics[{ic}],&_f{pc})) break;"
                )
                .ok()?;
                fixed = Some(format!("_f{pc}"));
                (dst, format!("_f{pc}"))
            }
            GetGlobalById { dst, ic, .. } => {
                global(&mut pre, &format!("_f{pc}"), ic);
                (dst, format!("_f{pc}"))
            }
            GetByVal {
                obj: o,
                key: k,
                dst,
            } if o == obj => {
                writeln!(body,"            double _k{pc} = u64_to_f64(_w{k});
            if (_w{k} >= FIRST_TAG_BITS || !(_k{pc} >= 0 && _k{pc} < _len{obj} && trunc(_k{pc}) == _k{pc})) break;
            memcpy(&_w{dst},_data{obj} + (size_t)_k{pc} * 8u,8);").ok()?;
                invariant[dst as usize] = None;
                continue;
            }
            RequireObject { src } if src == obj => continue,
            CallBuiltin {
                dst,
                base,
                argc: 1,
                bid: 549,
            } => {
                writeln!(body, "            if (_w{base} >= FIRST_TAG_BITS) break;").ok()?;
                (dst, format!("_w{base}"))
            }
            Mov { dst, src } => {
                fixed = invariant[src as usize].clone();
                (dst, format!("_w{src}"))
            }
            LoadZero(dst) => (dst, "0ull".to_owned()),
            LoadI8 { dst, imm } => (dst, format!("f64_to_u64({imm}.0)")),
            Add { dst, a, b } | Mul { dst, a, b } | BitAnd { dst, a, b } => {
                writeln!(
                    body,
                    "            if (_w{a} >= FIRST_TAG_BITS || _w{b} >= FIRST_TAG_BITS) break;"
                )
                .ok()?;
                let x = format!("u64_to_f64(_w{a})");
                let y = format!("u64_to_f64(_w{b})");
                let value = match i.op {
                    Add { .. } => format!("{x}+{y}"),
                    Mul { .. } => format!("{x}*{y}"),
                    _ => format!("(double)(js_to_i32({x}) & js_to_i32({y}))"),
                };
                (dst, format!("f64_to_u64({value})"))
            }
            BitAndU16N { dst, src, .. } | ShrI8 { dst, src, .. } | ShlI8 { dst, src, .. } => {
                writeln!(body, "            if (_w{src} >= FIRST_TAG_BITS) break;").ok()?;
                let x = format!("js_to_i32(u64_to_f64(_w{src}))");
                let value = match i.op {
                    BitAndU16N { imm, .. } => format!("{x} & {imm}u"),
                    ShrI8 { imm, .. } if imm < 32 => format!("{x} >> {imm}u"),
                    ShlI8 { imm, .. } if imm < 32 => format!("(int32_t)((uint32_t){x} << {imm}u)"),
                    _ => return None,
                };
                (dst, format!("f64_to_u64((double)({value}))"))
            }
            _ => return None,
        };
        invariant[dst as usize] = fixed;
        writeln!(body, "            _w{dst} = {expr};").ok()?;
    }
    let cv = invariant[base as usize].as_ref()?;
    writeln!(pre,"        if (({cv} & PTAG_MASK) != PTAG_OBJECT || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || fp+1 >= vm->frames_end) break;
        const uint8_t *_cl = cage + (uint32_t){cv}; uint64_t _h; uint32_t _mod;
        memcpy(&_h,_cl,8); if ((uint8_t)_h != CELL_CLOSURE) break;
        memcpy(&_mod,_cl+20,4); if (_mod != vm->cur_module_id) break;
        uint32_t _id = (uint32_t)(_h >> 32);").ok()?;
    writeln!(body,"            double _pos = u64_to_f64(_w{key});
            if (_w{old} >= FIRST_TAG_BITS || _w{key} >= FIRST_TAG_BITS || !(_pos >= 0 && _pos < _len{obj} && trunc(_pos) == _pos)) break;
            uint32_t _left = budget - 1u;").ok()?;
    if let Some((_, k, ic, _)) = check {
        global(&mut pre, "_threshold", ic);
        writeln!(body, "            if (_w{k} != _w{key}) break;").ok()?;
    }
    let prefix = ctx.prefix;
    let mut any = false;
    for &id in &ctx.hints.word_calls {
        let f = ctx.hints.analyses[id as usize].as_ref()?;
        if f.meta.num_params != u16::from(argc) {
            continue;
        }
        any = true;
        let regs = f.meta.num_regs;
        write!(body,"            if (_id == {id}u && vm->funcs[{id}].aot_fn == {prefix}_fn_{id} && vm->reg_stack_end - (fp->regs + fp->num_regs) >= {regs}) {{
                if (!{prefix}_word_call_{id}(cage,vm->funcs[{id}].ics,&_left,&_w{ret}").ok()?;
        for n in 1..=argc + 1 {
            write!(body, ",_w{}", base + n).ok()?;
        }
        body.push_str(")) break;\n            } else ");
    }
    if !any {
        return None;
    }
    writeln!(
        body,
        "break;
            _w{sum} = f64_to_u64(u64_to_f64(_w{old}) + u64_to_f64(_w{ret}));
            memcpy(_data{obj} + (size_t)_pos * 8u,&_w{sum},8);"
    )
    .ok()?;
    if let Some((pc, _, _, start)) = check {
        writeln!(
            body,
            "            if (u64_to_f64(_w{sum}) >= u64_to_f64(_threshold)) {{
                budget = _left + 1u;"
        )
        .ok()?;
        for r in written.intersect(fa.live_in[top + start]).iter() {
            writeln!(body, "                r{r} = _w{r};").ok()?;
        }
        writeln!(
            body,
            "                goto L_pc_{pc};
            }}"
        )
        .ok()?;
    }
    writeln!(
        body,
        "            r{index} = f64_to_u64(u64_to_f64(r{index}) + 1.0);
            budget = _left;
        }}
    }} while (0);"
    )
    .ok()?;
    pre.push_str(&body);
    Some(pre)
}
