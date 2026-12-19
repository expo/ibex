//! @ref LLP 0004#property-loops-2026-12-12 — move all observable lookups
//! before a pure record calculation. A failed proof leaves the caller intact.
use super::*;
use crate::analyze::{Inst, RegSet, op_use_def};

fn arithmetic(op: crate::analyze::DecodedOp) -> Option<(u8, u8, u8, char)> {
    match op {
        Add { dst, a, b } | AddN { dst, a, b } => Some((dst, a, b, '+')),
        Sub { dst, a, b } | SubN { dst, a, b } => Some((dst, a, b, '-')),
        Mul { dst, a, b } | MulN { dst, a, b } => Some((dst, a, b, '*')),
        Div { dst, a, b } | DivN { dst, a, b } => Some((dst, a, b, '/')),
        _ => None,
    }
}

// One object path ending at a factory method. Each result feeds only
// the following load. The caller never observes the intermediate values.
fn path(code: &[Inst]) -> Option<(Vec<u16>, u8, u8, u8)> {
    let GetGlobalById { atom, ic, dst } = code.first()?.op else {
        return None;
    };
    let mut keys = vec![atom];
    let mut last = dst;
    let mut prior = dst;
    for op in &code[1..] {
        let GetById {
            atom,
            obj,
            dst,
            ic: slot,
        } = op.op
        else {
            return None;
        };
        if obj != last || usize::from(slot) != usize::from(ic) + keys.len() {
            return None;
        }
        keys.push(atom);
        prior = obj;
        last = dst;
    }
    Some((keys, ic, prior, last))
}

struct Layout {
    id: u32,
    slots: BTreeMap<u16, u8>,
}

// Match a numeric factory over two records and a scalar reader. Layout
// selection is a guess. The live initializer and all three shapes must agree.
fn calculation(
    prod: &FuncAnalysis,
    read: &FuncAnalysis,
    layout: &Layout,
    keys: &[u16],
    width: u8,
) -> Option<String> {
    let mut code = &prod.insts[..];
    if let [a, b, ..] = code
        && let JFalse {
            cond: x,
            target: fail,
        } = a.op
        && let JTrue {
            cond: y,
            target: ok,
        } = b.op
        && x < 2
        && y < 2
        && code.get(2)?.pc == fail
    {
        code = code.get(*prod.pc_to_idx.get(&ok)?..)?;
    }
    let [ops @ .., ctor, ret] = code else {
        return None;
    };
    let Construct { base, argc, dst } = ctor.op else {
        return None;
    };
    let (path_keys, _, _, last) = path(ops.get(..keys.len())?)?;
    if argc != width
        || !matches!(ret.op,Ret(r) if r==dst)
        || path_keys != keys
        || last != base
        || ops[..keys.len()].iter().any(|op| {
            op_use_def(op.op, prod.meta.num_regs)
                .1
                .iter()
                .any(|r| r < 2)
        })
    {
        return None;
    }
    let mut out = String::new();
    let mut values = RegSet::EMPTY;
    for op in &ops[keys.len()..] {
        let dst = match op.op {
            LoadUndef(r) if r > 1 && r != base && !values.contains(r) => continue,
            GetById { dst, obj, atom, .. } if obj < 2 => {
                let k = layout.slots.get(&atom)?;
                writeln!(out, "            t[{dst}]=in{obj}[{k}];").ok()?;
                dst
            }
            _ => {
                let (d, a, b, sign) = arithmetic(op.op)?;
                if !values.contains(a) || !values.contains(b) {
                    return None;
                }
                writeln!(out, "            t[{d}]=t[{a}]{sign}t[{b}];").ok()?;
                d
            }
        };
        if dst < 2 || dst == base {
            return None;
        }
        values.insert(dst);
    }
    for i in 0..width {
        let j = base.checked_add(2 + i)?;
        if !values.contains(j) {
            return None;
        }
        writeln!(
            out,
            "            fields[{i}]=(t[{j}]!=0.0 && !__builtin_isnan(t[{j}]))?t[{j}]:0.0;"
        )
        .ok()?;
    }
    let mut regs = [Source::Unknown; 24];
    regs[0] = Source::Argument;
    for op in &read.insts {
        match op.op {
            LoadThis(r) => regs[r as usize] = Source::Receiver,
            GetById { dst, obj, atom, .. } => {
                let k = layout.slots.get(&atom)?;
                let from = match regs[obj as usize] {
                    Source::Argument => "in2",
                    Source::Receiver => "fields",
                    _ => return None,
                };
                writeln!(
                    out,
                    "            x[{dst}]={from}[{k}]; y[{dst}]=fields[{k}];"
                )
                .ok()?;
                regs[dst as usize] = Source::Number;
            }
            Ret(r) if regs[r as usize] == Source::Number => {
                writeln!(out, "            first=x[{r}]; second=y[{r}];").ok()?;
                return Some(out);
            }
            _ => {
                let (d, a, b, sign) = arithmetic(op.op)?;
                if [a, b].iter().any(|&r| regs[r as usize] != Source::Number) {
                    return None;
                }
                writeln!(
                    out,
                    "            x[{d}]=x[{a}]{sign}x[{b}]; y[{d}]=y[{a}]{sign}y[{b}];"
                )
                .ok()?;
                regs[d as usize] = Source::Number;
            }
        }
    }
    None
}

pub(super) fn at(ctx: &EmitCtx<'_>, start: usize) -> Option<(String, usize)> {
    let f = ctx.fa;
    if ctx.frame_backed || f.meta.num_regs > 48 {
        return None;
    }
    let code = &f.insts[start..];
    let looping = matches!(code.first()?.op, GetById { .. });
    let begin = code
        .iter()
        .take(9)
        .position(|i| matches!(i.op, GetGlobalById { .. }))?;
    let site = code
        .iter()
        .take(begin + 10)
        .position(|i| matches!(i.op, CallThis2 { .. }))?;
    if site < begin + 5 {
        return None;
    }
    let (keys, ic, prev, last) = path(&code[begin..site - 2])?;
    let n = keys.len();
    let key = keys[n - 1];
    let CallThis2 {
        callee,
        this_r,
        a0,
        a1,
        dst: v,
    } = code[site].op
    else {
        return None;
    };
    if callee != last || this_r != prev {
        return None;
    }
    let group = code.get(site..site + 5)?;
    let GetById {
        obj,
        atom,
        dst: m,
        ic: method_ic,
    } = group[1].op
    else {
        return None;
    };
    let CallThis1 {
        dst: d1,
        callee: method,
        this_r: recv,
        a0: arg,
    } = group[3].op
    else {
        return None;
    };
    let CallProp1 {
        obj: recv2,
        atom: atom2,
        a0: other,
        dst: d2,
        ..
    } = group[4].op
    else {
        return None;
    };
    if [obj, recv, recv2, other] != [v; 4]
        || m != method
        || atom != atom2
        || d1 == v
        || m == v
        || d1 == d2
    {
        return None;
    }
    let mut external = Vec::new();
    for (pos, want) in [(site - 2, a0), (site - 1, a1), (site + 2, arg)] {
        let GetById { obj, dst, ic, atom } = code[pos].op else {
            return None;
        };
        if dst != want
            || (pos == site + 2 && [m, v].contains(&dst))
            || (pos < site && [callee, this_r].contains(&dst))
            || a0 == a1
        {
            return None;
        }
        external.push((obj, ic, atom));
    }
    let mut defs = RegSet::EMPTY;
    for inst in &code[..site + 5] {
        defs.union_with(op_use_def(inst.op, f.meta.num_regs).1);
    }
    if external.iter().any(|&(r, _, _)| defs.contains(r))
        || code[1..site + 5]
            .iter()
            .any(|i| f.label_pcs.contains(&i.pc))
    {
        return None;
    }
    let live = f.live_after[start + site + 4];
    if defs.iter().any(|r| r != d1 && r != d2 && live.contains(r)) {
        return None;
    }
    let all = ctx.hints.analyses;
    let (prod, width) = ctx
        .hints
        .factories
        .get(&u32::from(key))?
        .iter()
        .find_map(|&id| {
            let p = all[id as usize].as_ref()?;
            if p.insts.iter().any(|i| matches!(i.op, PutById { .. })) {
                return None;
            }
            producer(p, false).map(|(_, n)| (p, n))
        })?;
    let read = all
        .iter()
        .flatten()
        .find(|f| f.meta.name_str == u32::from(atom) && simple(f, 1))?;
    let (layout, math) = all
        .iter()
        .flatten()
        .filter(|f| f.meta.num_params == u16::from(width) && crate::forward_ctor::default_fields(f))
        .find_map(|init| {
            let slots = init
                .insts
                .iter()
                .filter_map(|i| {
                    if let PutById { atom, ic, .. } = i.op {
                        Some((atom, ic))
                    } else {
                        None
                    }
                })
                .collect();
            let layout = Layout {
                id: init.fn_id,
                slots,
            };
            let math = calculation(prod, read, &layout, &keys[..n - 2], width)?;
            Some((layout, math))
        })?;
    let prefix = ctx.prefix;
    let mut out = String::new();
    writeln!(
        out,
        "    do {{ /* bound numeric record region */
        if (vm->gc_stress || budget<=7u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;
        uint64_t chain[{n}],fn,shape,args[4]={{0}}; uint32_t holder;
        if(!{prefix}_factory_path(vm,cage,&ics[{ic}],{n},chain)) break;"
    )
    .ok()?;
    guard_closure(&mut out, &format!("chain[{}]", n - 1), prefix, prod.fn_id);
    writeln!(out,"        if ({prefix}_forward(vm,cage,chain[{}],args,{width},-1,&shape)!=2 ||
            (shape>>32)!={}u || !aot_loop_method(vm,cage,&ics[{method_ic}],(uint32_t)shape,&fn,&holder)) break;",n-3,layout.id).ok()?;
    guard_closure(&mut out, "fn", prefix, read.fn_id);
    for (i, &(r, slot, _)) in external.iter().enumerate() {
        writeln!(out,"        uint64_t rec{i},h{i},val{i}; double in{i}[{width}];
        if(!aot_scalar_object(cage,r{r},&ics[{slot}],&rec{i})) break;
        uint8_t *o{i}=cage+(uint32_t)rec{i};
        memcpy(&h{i},o{i},8);
        if((uint8_t)h{i}!=CELL_OBJECT || (h{i}>>32)!=(uint32_t)shape || (uint16_t)(h{i}>>16)<{width}u) break;").ok()?;
        for j in 0..width {
            writeln!(out,"        if(!aot_scalar_value(cage,rd_u32(o{i}+OFF_OBJ_SLOTS+4u*{j}),&val{i},1)) break;
        in{i}[{j}]=u64_to_f64(val{i});").ok()?;
        }
    }
    writeln!(
        out,
        "        double t[24],fields[{width}],x[24],y[24],first,second;"
    )
    .ok()?;
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    if looping {
        counted(
            ctx,
            start,
            begin,
            site + 5,
            &external,
            &layout,
            &math,
            d1,
            d2,
            &mut out,
        )?;
        return Some((out, 0));
    }
    out.push_str(&math);
    writeln!(out,"        r{d1}=f64_to_u64(first);r{d2}=f64_to_u64(second);budget-=5u;goto scalar_done_{start};
    }} while(0);").ok()?;
    Some((out, site + 4))
}

// The final iteration runs through ordinary code so every exit register
// is materialized. Each fast iteration necessarily takes its backedge.
#[allow(clippy::too_many_arguments)]
fn counted(
    ctx: &EmitCtx<'_>,
    start: usize,
    begin: usize,
    after: usize,
    external: &[(u8, u8, u16)],
    layout: &Layout,
    math: &str,
    d1: u8,
    d2: u8,
    out: &mut String,
) -> Option<()> {
    let f = ctx.fa;
    let code = &f.insts[start..];
    let pc = code.first()?.pc;
    let end = code
        .iter()
        .take(48)
        .position(|i| matches!(i.op,IncAndJLessN{target,..} if target==pc))?;
    let IncAndJLessN { ra, rb, .. } = code[end].op else {
        return None;
    };
    if end <= after
        || begin < 3
        || code[after..=end]
            .iter()
            .any(|i| f.label_pcs.contains(&i.pc))
    {
        return None;
    }
    let mut defs = RegSet::EMPTY;
    for op in &code[..end] {
        defs.union_with(op_use_def(op.op, f.meta.num_regs).1);
    }
    if ra == rb
        || defs.contains(ra)
        || defs.contains(rb)
        || external
            .iter()
            .any(|&(r, _, _)| r == ra || defs.contains(r))
    {
        return None;
    }
    let GetById { obj, atom, dst, .. } = code[0].op else {
        return None;
    };
    let PutById {
        obj: receiver,
        atom: field,
        val,
        ic,
    } = code[begin - 1].op
    else {
        return None;
    };
    if (obj, atom) != (external[0].0, external[0].2) || receiver != dst {
        return None;
    }
    let k = layout.slots.get(&field)?;
    let mut body = String::new();
    let mut known = RegSet::EMPTY;
    known.insert(ra);
    writeln!(body, "            z[{ra}]=(double)iter;").ok()?;
    for i in &code[1..begin - 1] {
        let d = match i.op {
            BitAndU16N { dst, src, imm } if src == ra => {
                writeln!(body, "            z[{dst}]=(double)(iter&{imm}u);").ok()?;
                dst
            }
            BitAndI8N { dst, src, imm } if src == ra => {
                writeln!(
                    body,
                    "            z[{dst}]=(double)(iter&(uint32_t)({imm}));"
                )
                .ok()?;
                dst
            }
            Mov { dst, src } if known.contains(src) => {
                writeln!(body, "            z[{dst}]=z[{src}];").ok()?;
                dst
            }
            LoadConstF64 { dst, idx } => {
                let bits = ctx.view.const_f64(idx)?.to_bits();
                writeln!(
                    body,
                    "            z[{dst}]=u64_to_f64(UINT64_C(0x{bits:x}));"
                )
                .ok()?;
                dst
            }
            _ => {
                let (d, a, b, sign) = arithmetic(i.op)?;
                if !known.contains(a) || !known.contains(b) {
                    return None;
                }
                writeln!(body, "            z[{d}]=z[{a}]{sign}z[{b}];").ok()?;
                d
            }
        };
        if d == receiver {
            return None;
        }
        known.insert(d);
    }
    if !known.contains(val) {
        return None;
    }
    writeln!(body, "            in0[{k}]=z[{val}];").ok()?;
    body.push_str(math);
    writeln!(body, "            z[{d1}]=first;z[{d2}]=second;").ok()?;
    known = RegSet::EMPTY;
    known.insert(d1);
    known.insert(d2);
    let mut carry = RegSet::EMPTY;
    for (j, op) in code[after..end].iter().enumerate() {
        match op.op {
            GetById { dst, obj, ic, .. } if !defs.contains(obj) && obj != ra => {
                writeln!(out,"        uint64_t ext{j}; if(r{obj}==rec0 || !aot_scalar_read(cage,r{obj},&ics[{ic}],&ext{j},1))break;").ok()?;
                writeln!(body, "            z[{dst}]=u64_to_f64(ext{j});").ok()?;
                known.insert(dst);
            }
            _ => {
                let (d, a, b, sign) = arithmetic(op.op)?;
                for r in [a, b] {
                    if !known.contains(r) {
                        if !f.live_in[start].contains(r) || r == ra {
                            return None;
                        }
                        carry.insert(r);
                        known.insert(r);
                    }
                }
                writeln!(body, "            z[{d}]=z[{a}]{sign}z[{b}];").ok()?;
                known.insert(d);
            }
        }
    }
    if defs
        .iter()
        .any(|r| f.live_in[start].contains(r) && !carry.contains(r))
    {
        return None;
    }
    writeln!(out,"        if(vm->nursery_end-vm->nursery_ptr<SIZE_BOXED_DOUBLE_CELL || rec0==rec1 || rec0==rec2 || (h0&(0xffffu & ~FLAG_REMEMBERED))!=CELL_OBJECT ||
           aot_scalar_slot(&ics[{ic}],(uint32_t)shape)!={k}u || r{ra}>=FIRST_TAG_BITS || r{rb}>=FIRST_TAG_BITS)break;
        double lo=u64_to_f64(r{ra}),hi=u64_to_f64(r{rb}),z[48];
        if(!(lo>=0.0 && hi<=2147483647.0 && lo+1.0<hi) || (uint32_t)lo!=lo || (uint32_t)hi!=hi) break;
        uint32_t iter=(uint32_t)lo,steps=(uint32_t)hi-iter-1u;
        if(steps>(budget-1u)/6u) steps=(budget-1u)/6u;
        uint32_t stop=iter+steps;").ok()?;
    for r in carry.iter() {
        writeln!(
            out,
            "        if(r{r}>=FIRST_TAG_BITS) break; z[{r}]=u64_to_f64(r{r});"
        )
        .ok()?;
    }
    writeln!(
        out,
        "        for(;iter<stop;++iter){{
{body}
        }}
        uint32_t packed;
        if (!try_pack_sv_fast(vm,cage,f64_to_u64(in0[{k}]),&packed)) break;
        memcpy(o0+OFF_OBJ_SLOTS+4u*{k},&packed,4);
        check_write_barrier(vm,cage,(uint32_t)rec0,packed);
        budget-=steps*6u;r{ra}=f64_to_u64((double)iter);"
    )
    .ok()?;
    for r in carry.iter() {
        writeln!(out, "        r{r}=f64_to_u64(z[{r}]);").ok()?;
    }
    writeln!(
        out,
        "        goto L_pc_{pc};
    }} while(0);"
    )
    .ok()?;
    Some(())
}
