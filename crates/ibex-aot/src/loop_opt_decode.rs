//! Reverse string scans packing integer table entries into a fresh array.
//! @ref LLP 0004#settled-decisions-post-blind-panel — commit only after a complete guarded scan
use crate::analyze::{DecodedOp::*, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt::affine::packed::COMMIT_FUEL;
use crate::loop_opt_batch::global_value;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if !ctx.frame_backed
        && ctx.fa.handlers.is_empty()
        && let Some(s) = build(ctx, top)
    {
        out.push_str(&s);
    }
}

// Inline a pure table[string.charCodeAt(index)] decoder, including the
// non-null branch of its default-value diamond. Any missing entry bails.
fn lookup(ctx: &EmitCtx<'_>, atom: u16) -> Option<(u32, u8, u8)> {
    let name = ctx.view.string_entry(atom.into())?;
    if name.is_two_byte {
        return None;
    }
    let id = *ctx.hints.unique_fn_by_name.get(name.raw)?;
    let f = ctx.hints.analyses[id as usize].as_ref()?;
    if f.meta.num_params != 2
        || !f.handlers.is_empty()
        || f.insts.len() != 8
        || f.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
            != 0
    {
        return None;
    }
    let op = |n: usize| f.insts[n].op;
    let GetGlobalById {
        dst: g, ic: table, ..
    } = op(0)
    else {
        return None;
    };
    let CallProp1 {
        obj: 0,
        a0: 1,
        dst: c,
        ic,
        ..
    } = op(1)
    else {
        return None;
    };
    let GetByVal { obj, key, dst: v } = op(2) else {
        return None;
    };
    let JNotNullish { cond, target } = op(3) else {
        return None;
    };
    let Mov { dst: r, src } = op(6) else {
        return None;
    };
    if g < 2
        || g == c
        || obj != g
        || key != c
        || cond != v
        || target != f.insts[6].pc
        || src != v
        || !matches!(op(7),Ret(d) if d==r)
    {
        return None;
    }
    Some((id, table, ic))
}

fn build(ctx: &EmitCtx<'_>, top: usize) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts;
    let IncDec {
        dst: t,
        old: index,
        delta: -1,
    } = code[top].op
    else {
        return None;
    };
    let Mov { dst, src } = code.get(top + 1)?.op else {
        return None;
    };
    let LoadZero(z) = code.get(top + 2)?.op else {
        return None;
    };
    let Ge { dst: flag, a, b } = code.get(top + 3)?.op else {
        return None;
    };
    let JTrue { cond, target } = code.get(top + 4)?.op else {
        return None;
    };
    if dst != index
        || src != t
        || a != t
        || b != z
        || flag != cond
        || [t, z, flag].contains(&index)
        || z == t
    {
        return None;
    }
    let start = *fa.pc_to_idx.get(&target)?;
    let body = code.get(start..top)?;
    if !(10..=96).contains(&body.len())
        || [t, z, flag].iter().any(|&r| fa.live_in[start].contains(r))
    {
        return None;
    }
    let pos = body.iter().position(|i| matches!(i.op, Call2 { .. }))?;
    let Call2 {
        callee,
        a0: text,
        a1,
        ..
    } = body[pos].op
    else {
        return None;
    };
    let GetGlobalById {
        dst: cv,
        atom,
        ic: fun,
    } = body[pos.checked_sub(1)?].op
    else {
        return None;
    };
    if cv != callee
        || a1 != index
        || fa.label_pcs.contains(&body[pos].pc)
        || fa.live_in[start + pos + 1].contains(cv)
            && !matches!(body[pos].op,Call2{dst,..} if dst==cv)
    {
        return None;
    }
    let (id, table, method) = lookup(ctx, atom)?;
    let regs = ctx.hints.analyses[id as usize].as_ref()?.meta.num_regs;
    let (owner, field, put) = body.iter().find_map(|i| match i.op {
        PutById { obj, atom, ic, .. } => Some((obj, atom, ic)),
        _ => None,
    })?;
    let array = body.iter().find_map(|i| match i.op {
        PutByVal { obj, .. } => Some(obj),
        _ => None,
    })?;
    let mut defs = RegSet::EMPTY;
    let mut ignored = RegSet::EMPTY;
    for i in body {
        defs.union_with(op_use_def(i.op, fa.meta.num_regs).1);
        if let LoadFalse(r) = i.op {
            ignored.insert(r);
        }
    }
    let mut refs = RegSet::EMPTY;
    for r in [owner, array, text, index] {
        if defs.contains(r) || refs.contains(r) {
            return None;
        }
        refs.insert(r);
    }
    let prefix = ctx.prefix;
    let mut pre=format!("    do {{ /* integer table scan */
        if (budget<=1u || vm->gc_stress || r{index}==0 || r{index}>f64_to_u64(1024.0) ||
            trunc(u64_to_f64(r{index}))!=u64_to_f64(r{index}) || (r{text}&PTAG_MASK)!=PTAG_STRING ||
            (r{array}&PTAG_MASK)!=PTAG_OBJECT || (r{owner}&PTAG_MASK)!=PTAG_OBJECT ||
            (uint32_t)r{owner}==vm->global_obj || (uint32_t)r{owner}-vm->nursery_start>=vm->nursery_size ||
            (uint32_t)r{array}-vm->nursery_start>=vm->nursery_size || vm->array_push_clean_epoch!=vm->proto_epoch ||
            vm->aot_depth>=IBEX_AOT_MAX_DEPTH || fp+1>=vm->frames_end ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<{regs} || vm->funcs[{id}].aot_fn!={prefix}_fn_{id}) break;
        uint8_t *_ar=cage+(uint32_t)r{array}, *_obj=cage+(uint32_t)r{owner};
        uint64_t _ah,_oh,_sh; uint32_t _proto,_props;
        memcpy(&_ah,_ar,8); memcpy(&_proto,_ar+8,4); memcpy(&_props,_ar+16,4);
        if (_ah!=CELL_ARRAY || _proto!=vm->array_proto || _props) break;
        memcpy(&_oh,_obj,8);
        const PicEntry *_e=ics[{put}].entries;
        if (((uint32_t)_oh&(255u|FLAG_FROZEN|FLAG_OBJ_NON_CONFIG))!=CELL_OBJECT ||
            !_e->shape_id || (uint32_t)(_oh>>32)!=_e->shape_id || (_e->kind_epoch&255u)!=PIC_OWN_INLINE ||
            _e->slot>=(uint16_t)(_oh>>16)) break;
        uint8_t *_slot=_obj+OFF_OBJ_SLOTS+4u*_e->slot;
        uint32_t _sv; memcpy(&_sv,_slot,4); if (_sv!=STAG_SMI) break;
        const uint8_t *_sc=cage+(uint32_t)r{text}; memcpy(&_sh,_sc,8);
        int64_t d{index}=(int64_t)u64_to_f64(r{index});
        if ((_sh&(255u|FLAG_TWO_BYTE))!=CELL_STRING_INLINE || (_sh>>32)<(uint64_t)d{index}) break;
        const Pic4 *_ic=vm->funcs[{id}].ics;
        uint64_t _method;
        if (!inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_STRING,&_ic[{method}],&_method) ||
            (_method&PTAG_MASK)!=PTAG_OBJECT) break;
        uint64_t _mh; memcpy(&_mh,cage+(uint32_t)_method,8);
        if ((uint8_t)_mh!=CELL_NATIVE_FN || (uint32_t)(_mh>>32)!=BID_STRING_CHAR_CODE_AT) break;\n");
    global_value(&mut pre, "_decoder", fun, "ics");
    global_value(&mut pre, "_table", table, "_ic");
    let _ = writeln!(
        pre,
        "        if ((_decoder&PTAG_MASK)!=PTAG_OBJECT || (_table&PTAG_MASK)!=PTAG_OBJECT ||
            _table==r{array} || cage[(uint32_t)_table]!=CELL_ARRAY) break;
        uint64_t _cl; uint32_t _mod; memcpy(&_cl,cage+(uint32_t)_decoder,8);
        if ((uint8_t)_cl!=CELL_CLOSURE || (_cl>>32)!={id}u) break;
        memcpy(&_mod,cage+(uint32_t)_decoder+20,4); if (_mod!=vm->cur_module_id) break;
        const uint8_t *_tab=cage+(uint32_t)_table;
        uint32_t _tm,_tl,_ts,_td;
        memcpy(&_tm,_tab,4); memcpy(&_tl,_tab+4,4); memcpy(&_ts,_tab+12,4);
        if (!_ts || (_tm & FLAG_ARRAY_HAS_INDEX_PROPS) || (_tm>>16)>2) break;
        memcpy(&_td,cage+_ts+8,4); if (_td<_tl) break;
        const uint8_t *_raw=cage+_ts+16;
        uint32_t _digits[128], _size=0, _fuel=budget+4096u;
        int64_t _field=0;"
    );
    let fail = format!("D_{top}_miss");
    let label = |pc| format!("D_{top}_{pc}");
    let head = code[top].pc;
    let live = fa.live_in[top];
    for r in ignored.iter() {
        if !live.contains(r) {
            return None;
        }
        writeln!(pre, "        if (r{r}!=ETAG_FALSE) break;").ok()?;
    }
    for r in defs
        .union(fa.live_in[start])
        .difference(refs.union(ignored))
        .iter()
    {
        if live.contains(r) {
            writeln!(pre,"        if (r{r}>f64_to_u64(2147483647.0) || trunc(u64_to_f64(r{r}))!=u64_to_f64(r{r})) break;
        int64_t d{r}=(int64_t)u64_to_f64(r{r});").ok()?;
        } else {
            writeln!(pre, "        int64_t d{r}=0;").ok()?;
        }
    }
    let mut scan = format!(
        "        while (d{index}>0) {{
            if (--_fuel==0) goto {fail};
            --d{index};\n"
    );
    let mut boolean = None;
    for (p, i) in body.iter().enumerate() {
        let pc = i.pc;
        if fa.label_pcs.contains(&pc) && p != 0 {
            writeln!(scan, "{}: ;", label(pc)).ok()?;
        }
        let (mut uses, writes) = op_use_def(i.op, fa.meta.num_regs);
        if !writes.intersect(ignored).is_empty() && !matches!(i.op, LoadFalse(_) | LoadTrue(_)) {
            return None;
        }
        if p + 1 == pos {
            continue;
        }
        let branch = |to: usize| (to > pc && to <= head).then(|| label(to));
        let expr = match i.op {
            Call2 { .. } if p == pos => {
                uses.remove(text);
                writeln!(
                    scan,
                    "            uint32_t _ch=_sc[OFF_STR_INLINE_DATA+d{index}], _entry;
            if (--_fuel==0 || _ch>=_tl) goto {fail};
            if (_tm>>16) {{
                uint32_t v; memcpy(&v,_raw+4*_ch,4);
                if ((v&STAG_MASK)!=STAG_SMI || (int32_t)v<0) goto {fail};
                _entry=v>>3;
            }} else {{
                double x; memcpy(&x,_raw+8*_ch,8);
                if (!(x>=0.0 && x<=2147483647.0 && x==trunc(x))) goto {fail};
                _entry=(uint32_t)x;
            }}"
                )
                .ok()?;
                Some("_entry".to_owned())
            }
            GetById { obj, atom, .. } if obj == owner && atom == field => {
                uses.remove(owner);
                Some("_field".into())
            }
            PutById { obj, atom, val, .. } if obj == owner && atom == field && val != owner => {
                uses.remove(owner);
                writeln!(scan, "            _field=d{val};").ok()?;
                None
            }
            GetGlobalById { ic, .. } => {
                global_value(&mut pre, &format!("_g{pc}"), ic, "ics");
                writeln!(pre,"        if (_g{pc}>f64_to_u64(2147483647.0) || trunc(u64_to_f64(_g{pc}))!=u64_to_f64(_g{pc})) break;").ok()?;
                Some(format!("(int64_t)u64_to_f64(_g{pc})"))
            }
            GetByVal { obj, key, .. } if obj == array && key != array => {
                uses.remove(array);
                writeln!(
                    scan,
                    "            if ((uint64_t)d{key}>=_size) goto {fail};"
                )
                .ok()?;
                Some(format!("_digits[d{key}]"))
            }
            PutByVal { obj, key, val } if obj == array && key != array && val != array => {
                uses.remove(array);
                writeln!(
                    scan,
                    "            if ((uint64_t)d{key}>_size || d{key}>=128) goto {fail};
            _digits[d{key}]=(uint32_t)d{val}; if (d{key}==_size) ++_size;"
                )
                .ok()?;
                None
            }
            Mov { src, .. } => Some(format!("d{src}")),
            LoadFalse(_) => None,
            LoadZero(_) => Some("0".into()),
            LoadI8 { imm, .. } if imm >= 0 => Some(imm.to_string()),
            AddI8N { src, imm, .. }
            | IncDec {
                old: src,
                delta: imm,
                ..
            } => Some(format!("d{src}+({imm})")),
            BitAndU16N { src, imm, .. } => Some(format!("d{src}&{imm}")),
            Shl { a, b, .. } => Some(format!("(int32_t)((uint32_t)d{a}<<(d{b}&31))")),
            Shr { a, b, .. } => Some(format!("d{a}>>(d{b}&31)")),
            Add { a, b, .. }
            | Sub { a, b, .. }
            | BitOr { a, b, .. }
            | BitAnd { a, b, .. }
            | Eq { a, b, .. }
            | Gt { a, b, .. }
            | Ge { a, b, .. } => {
                let op = match i.op {
                    Add { .. } => "+",
                    Sub { .. } => "-",
                    BitOr { .. } => "|",
                    BitAnd { .. } => "&",
                    Eq { .. } => "==",
                    Gt { .. } => ">",
                    _ => ">=",
                };
                if matches!(i.op, Eq { .. } | Gt { .. } | Ge { .. }) {
                    let r = writes.iter().next()?;
                    if !matches!(body.get(p+1)?.op,JFalse{cond,..} if cond==r)
                        || fa.label_pcs.contains(&body[p + 1].pc)
                        || fa.live_in[start + p + 2].contains(r)
                    {
                        return None;
                    }
                    boolean = Some(r);
                }
                Some(format!("d{a}{op}d{b}"))
            }
            JFalse { cond, target }
                if boolean.take() == Some(cond) && !fa.live_in_at_pc(target).contains(cond) =>
            {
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
            GetByVal { obj, .. } if obj == text => {
                writeln!(scan, "            goto {fail};").ok()?;
                continue;
            }
            CallProp1 { .. } | LoadStr { .. } | LoadTrue(_) => {
                writeln!(scan, "            goto {fail};").ok()?;
                continue;
            }
            _ => return None,
        };
        if !uses.intersect(ignored).is_empty()
            || !uses
                .intersect(refs)
                .difference({
                    let mut s = RegSet::EMPTY;
                    s.insert(index);
                    s
                })
                .is_empty()
        {
            return None;
        }
        if let Some(e) = expr {
            let r = writes.iter().next()?;
            writeln!(
                scan,
                "            d{r}={e}; if ((uint64_t)d{r}>2147483647u) goto {fail};"
            )
            .ok()?;
        }
    }
    writeln!(
        scan,
        "{}: ;
        }}
        if (!_size || _field>268435455) break;
        uint32_t _bytes=16u+_size*8u, _off=vm->nursery_ptr;
        if (_off>vm->nursery_end || _bytes>vm->nursery_end-_off) break;
        {COMMIT_FUEL}
        vm->nursery_ptr=_off+_bytes;
        uint8_t *_store=cage+_off;
        uint64_t _header=CELL_DOUBLE_ARRAY|((uint64_t)_size<<32), _length=_size;
        memcpy(_store,&_header,8); memcpy(_store+8,&_length,8);
        for (uint32_t j=0;j<_size;++j) {{ double x=_digits[j]; memcpy(_store+16+8u*j,&x,8); }}
        memcpy(_ar+12,&_off,4); memcpy(_ar+4,&_size,4);
        _sv=((uint32_t)_field<<3)|STAG_SMI; memcpy(_slot,&_sv,4);
        r{index}=0;",
        label(head)
    )
    .ok()?;
    for r in defs.intersect(live).difference(ignored).iter() {
        writeln!(scan, "        r{r}=f64_to_u64((double)d{r});").ok()?;
    }
    writeln!(scan, "{fail}: ;\n    }} while (0);").ok()?;
    pre.push_str(&scan);
    Some(pre)
}
