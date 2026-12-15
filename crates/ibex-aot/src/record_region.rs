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
    region(ctx, ctx.fa, start, None)
}

fn region(
    ctx: &EmitCtx<'_>,
    f: &FuncAnalysis,
    start: usize,
    filter: Option<Filter>,
) -> Option<(String, usize)> {
    if ctx.frame_backed || f.meta.num_regs > 48 {
        return None;
    }
    let code = &f.insts[start..];
    let looping = matches!(code.first()?.op, GetById { .. });
    let begin = code
        .iter()
        .take(9)
        .position(|i| matches!(i.op, GetGlobalById { .. }))?;
    // A caller-side filter starts immediately after the validated store.
    // Only the counted loop validates instructions before the global load.
    if filter.is_some() && begin != 0 {
        return None;
    }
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
    if let Some(plan) = &filter
        && (defs.contains(plan.result)
            || defs.contains(plan.this)
            || defs.contains(0)
            || external.iter().any(|&(r, _, _)| r != 0 && r != plan.this))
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
    let mut out = if let Some(ref plan) = filter {
        plan.header(ctx, f)?
    } else {
        String::new()
    };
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
    let scan_this = filter
        .as_ref()
        .and_then(|p| p.scan.as_ref().map(|_| p.this));
    for varying in [false, true] {
        if varying {
            if scan_this.is_none() {
                break;
            }
            out.push_str("        for(;;) {\n");
        }
        for (i, &(r, slot, _)) in external.iter().enumerate() {
            if (Some(r) == scan_this) != varying {
                continue;
            }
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
    }
    writeln!(
        out,
        "        double t[24],fields[{width}],x[24],y[24],first,second;"
    )
    .ok()?;
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    if let Some(plan) = filter {
        out.push_str(&math);
        plan.finish(&mut out, f, site + 5 + start, d1, d2)?;
        return Some((out, 0));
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

// @ref LLP 0004#property-loops-2026-12-12 — a filter can discard a private
// result on its negative edge if both the producer and consumer agree on
// the flag, and the result is dead there. The positive path remains intact.
struct Filter {
    recv: u8,
    arg: u8,
    ic: u8,
    flag: u16,
    exit: usize,
    this: u8,
    result: u8,
    ctor_slots: usize,
    first_put: u8,
    scan: Option<Scan>,
}

// @ref LLP 0004#property-loops-2026-12-12 — a contiguous run of discarded
// results has no effects. A positive result or a guard miss ends the run
// before the candidate. Ordinary bytecode performs the final increment.
struct Scan {
    index: u8,
    owner: u8,
    list_ic: u8,
    exclude: u8,
}

fn scan(f: &FuncAnalysis, idx: usize, recv: u8, arg: u8, exit: usize) -> Option<Scan> {
    let code = f.insts.get(idx.checked_sub(8)?..idx)?;
    let GetById {
        obj: owner,
        dst: list,
        atom,
        ic: list_ic,
    } = code[0].op
    else {
        return None;
    };
    let GetLength { dst: len, obj } = code[1].op else {
        return None;
    };
    let JLess {
        a: index,
        b,
        target,
    } = code[2].op
    else {
        return None;
    };
    let GetById {
        dst: array,
        obj: base,
        atom: key,
        ..
    } = code[4].op
    else {
        return None;
    };
    let Neq {
        dst: check,
        a,
        b: exclude,
    } = code[6].op
    else {
        return None;
    };
    let tail = *f.pc_to_idx.get(&exit)?;
    if !f.handlers.is_empty()
        || obj != list
        || b != len
        || target != code[4].pc
        || !matches!(code[3].op, Jmp { .. } | Jmp32 { .. })
        || owner != base
        || atom != key
        || !matches!(code[5].op,GetByVal{dst,obj,key} if dst==recv && obj==array && key==index)
        || a != recv
        || !matches!(code[7].op,JFalse{cond,target} if cond==check && target==exit)
        || !matches!(f.insts[tail].op,AddI8N{dst,src,imm:1} if dst==index && src==index)
        || !matches!(f.insts.get(tail+1)?.op,Jmp{target}|Jmp32{target} if target==code[0].pc)
        || [arg, owner, exclude].contains(&index)
        || [list, len, array, recv, check]
            .iter()
            .any(|&r| [arg, owner, exclude, index].contains(&r) || f.live_in[tail].contains(r))
        || check == recv
    {
        return None;
    }
    Some(Scan {
        index,
        owner,
        list_ic,
        exclude,
    })
}

pub(super) fn filter(ctx: &EmitCtx<'_>, idx: usize) -> Option<(String, usize)> {
    let caller = ctx.fa;
    let [call, get, branch] = caller.insts.get(idx..idx + 3)? else {
        return None;
    };
    let CallProp1 {
        obj: recv,
        a0: arg,
        atom,
        ic,
        dst: result,
    } = call.op
    else {
        return None;
    };
    let GetById {
        obj,
        dst,
        atom: flag,
        ..
    } = get.op
    else {
        return None;
    };
    let JFalse { cond, target: exit } = branch.op else {
        return None;
    };
    let live = caller.live_in[*caller.pc_to_idx.get(&exit)?];
    if obj != result
        || dst != cond
        || exit <= branch.pc
        || live.contains(result)
        || live.contains(dst)
        || caller.label_pcs.contains(&get.pc)
        || caller.label_pcs.contains(&branch.pc)
    {
        return None;
    }
    ctx.hints
        .analyses
        .iter()
        .flatten()
        .filter(|f| {
            ctx.hints.compiled_fns.contains(&f.fn_id)
                && f.meta.name_str == u32::from(atom)
                && f.meta.flags == 0
                && f.handlers.is_empty()
                && f.meta.num_params == 1
                && f.meta.num_regs <= 24
        })
        .find_map(|f| {
            let LoadThis(this) = f.insts.first()?.op else {
                return None;
            };
            let j = f
                .insts
                .iter()
                .take(11)
                .position(|op| matches!(op.op, Construct { argc: 0, .. }))?;
            let Construct {
                base, dst: record, ..
            } = f.insts[j].op
            else {
                return None;
            };
            let LoadUndef(tmp) = f.insts.get(j.checked_sub(1)?)?.op else {
                return None;
            };
            let (keys, first, _, last) = path(f.insts.get(1..j - 1)?)?;
            let PutById {
                obj,
                val,
                ic: first_put,
                ..
            } = f.insts.get(j + 1)?.op
            else {
                return None;
            };
            if first != 0
                || last != base
                || tmp == base
                || obj != record
                || val != this
                || record == this
                || record == 0
                || this == 0
                || f.insts[1..j].iter().any(|op| {
                    let d = op_use_def(op.op, f.meta.num_regs).1;
                    d.contains(0) || d.contains(this)
                })
            {
                return None;
            }
            region(
                ctx,
                f,
                j + 2,
                Some(Filter {
                    recv,
                    arg,
                    ic,
                    flag,
                    exit,
                    this,
                    result: record,
                    ctor_slots: keys.len(),
                    first_put,
                    scan: scan(caller, idx, recv, arg, exit),
                }),
            )
        })
}

impl Filter {
    fn header(&self, ctx: &EmitCtx<'_>, f: &FuncAnalysis) -> Option<String> {
        let Self {
            recv,
            arg,
            ic,
            this,
            ctor_slots: n,
            first_put,
            ..
        } = *self;
        let id = f.fn_id;
        let prefix = ctx.prefix;
        let mut out=format!("    do {{ /* inline record filter */
        uint32_t cv;
        if(vm->gc_stress || budget<=10u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=59u || vm->frames_end-fp<=5 ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<120 ||
            (r{recv}&PTAG_MASK)!=PTAG_OBJECT || !aot_proto_method(vm,cage,(uint32_t)r{recv},&ics[{ic}],&cv))break;
        uint64_t method=PTAG_OBJECT|cv, receiver=r{recv}, argument=r{arg};
");
        guard_closure(&mut out, "method", prefix, id);
        if let Some(Scan {
            index,
            owner,
            list_ic,
            exclude,
        }) = &self.scan
        {
            writeln!(
                out,
                "        /* versioned record scan */
        uint64_t rejected=0,omit=r{exclude},source=r{owner};
        double cursor=u64_to_f64(r{index});
        const Pic4 *list_cache=&ics[{list_ic}];
        const uint8_t *items=NULL;
        uint32_t limit=0;"
            )
            .ok()?;
        }
        writeln!(out,"        {{
        const Pic4 *ics=vm->funcs[{id}].ics;
        uint64_t r0=argument,r{this}=receiver,ctor[{n}],record;
        if(!ics || !{prefix}_factory_path(vm,cage,ics,{n},ctor) ||
            {prefix}_forward(vm,cage,ctor[{n}-1],NULL,0,-2,&record)!=4)break;
        const PicEntry *put=ics[{first_put}].entries;
        if(put->shape_id!=(uint32_t)record || !put->aux_u32 ||
            put->kind_epoch!=(PIC_ADD_INLINE|(vm->proto_epoch<<8)) || put->slot>=(record>>32))break;").ok()?;
        Some(out)
    }
    fn finish(
        &self,
        out: &mut String,
        f: &FuncAnalysis,
        start: usize,
        d1: u8,
        d2: u8,
    ) -> Option<()> {
        let this = self.this;
        let mut vars = RegSet::EMPTY;
        vars.insert(d1);
        vars.insert(d2);
        writeln!(out, "        double z[24]; z[{d1}]=first;z[{d2}]=second;").ok()?;
        for (i, inst) in f.insts.iter().enumerate().skip(start).take(16) {
            let dst = match inst.op {
                GetById { dst, obj, ic, .. } if obj == this || obj == 0 => {
                    writeln!(out,"        uint64_t num{i};if(!aot_scalar_read(cage,r{obj},&ics[{ic}],&num{i},1))break; z[{dst}]=u64_to_f64(num{i});").ok()?;
                    dst
                }
                LoadZero(dst) => {
                    writeln!(out, "        z[{dst}]=0;").ok()?;
                    dst
                }
                Gt { dst, a, b } if vars.contains(a) && vars.contains(b) => {
                    let JFalse { cond, target } = f.insts.get(i + 1)?.op else {
                        return None;
                    };
                    let j = *f.pc_to_idx.get(&target)?;
                    let LoadFalse(v) = f.insts.get(j)?.op else {
                        return None;
                    };
                    let PutById { obj, val, atom, ic } = f.insts.get(j + 1)?.op else {
                        return None;
                    };
                    if dst == self.result
                        || cond != dst
                        || obj != self.result
                        || obj == v
                        || val != v
                        || atom != self.flag
                        || !matches!(f.insts.get(j+2)?.op,Ret(r) if r==obj)
                    {
                        return None;
                    }
                    writeln!(out,"        if(z[{a}]>z[{b}])break;
        const PicEntry *flag=ics[{ic}].entries;
        if(flag->shape_id!=put->aux_u32 || !flag->aux_u32 || flag->kind_epoch!=(PIC_ADD_INLINE|(vm->proto_epoch<<8)) || flag->slot>=(record>>32))break;
").ok()?;
                    if let Some(Scan { index, .. }) = &self.scan {
                        writeln!(
                            out,
                            "        budget-=rejected?11u:10u;
        if(!rejected) {{
            rejected=1;
            uint64_t list;
            if(!(cursor>=0 && cursor<2147483647.0) || (uint32_t)cursor!=cursor ||
               !aot_scalar_object(cage,source,list_cache,&list))break;
            const uint8_t *arr=cage+(uint32_t)list;
            uint32_t meta=rd_u32(arr);
            if((meta&(255u|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY || !(meta>>16))break;
            limit=rd_u32(arr+4);
            uint32_t storage=rd_u32(arr+OFF_ARR_STORAGE);
            if(!storage)break;
            uint32_t count=rd_u32(cage+storage+OFF_SVA_LEN);
            if(count<limit)limit=count;
            items=cage+storage+OFF_SVA_SLOTS;
        }}else ++rejected;
        cursor+=1;
        if(budget<=11u || cursor>=limit || cursor>2147483647.0)break;
        uint32_t sv=rd_u32(items+(size_t)cursor*4u);
        if((sv&STAG_MASK)!=STAG_OBJECT || omit==(PTAG_OBJECT|sv) ||
            ((omit&PTAG_MASK)!=PTAG_OBJECT && omit!=ETAG_NULL && omit!=ETAG_UNDEFINED))break;
        const uint8_t *next=cage+sv;
        if(*next!=CELL_OBJECT || rd_u32(next+4)!=rd_u32(cage+(uint32_t)receiver+4))break;
        r{this}=PTAG_OBJECT|sv;
        }}
    }} while(0);
    }}
    if(rejected){{
        if(rejected>1)r{index}=f64_to_u64(u64_to_f64(r{index})+(double)(rejected-1));
        goto L_pc_{};
    }}
    }} while(0);",
                            self.exit
                        )
                        .ok()?;
                    } else {
                        writeln!(
                            out,
                            "        budget-=10u;goto L_pc_{};
    }} while(0);
    }}
    }} while(0);",
                            self.exit
                        )
                        .ok()?;
                    }
                    return Some(());
                }
                _ => {
                    let (d, a, b, sign) = arithmetic(inst.op)?;
                    if !vars.contains(a) || !vars.contains(b) {
                        return None;
                    }
                    writeln!(out, "        z[{d}]=z[{a}]{sign}z[{b}];").ok()?;
                    d
                }
            };
            if [0, this, self.result].contains(&dst) {
                return None;
            }
            vars.insert(dst);
        }
        None
    }
}
