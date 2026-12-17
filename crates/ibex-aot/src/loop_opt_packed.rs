//! Speculate on a bounded integer loop in private storage. A failed
//! arithmetic, layout or fuel check discards all work, including subcalls.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact stores and budget at commit
use super::words::{generate, product};
use super::{Bound, detect};
use crate::loop_opt_guard::{emit_array_guard, emit_array_guard_for};
use crate::analyze::{DecodedOp::*, FuncAnalysis, RegSet, op_use_def};
use crate::emit::EmitCtx;
use std::fmt::Write;

struct Kernel {
    source: u8,
    dest: u8,
    mask: u16,
    shift: u8,
    low: u8,
    high: u8,
    read: usize,
    update: usize,
    value: u8,
    joined: product::Fusion,
}

// The six arguments describe input offset, factor, destination object,
// destination offset, incoming carry and length. Prove the actual arithmetic
// through the same range and polynomial passes as a standalone word call.
fn kernel(f: &FuncAnalysis) -> Option<Kernel> {
    let top = f.insts.len().checked_sub(6)?;
    let plan = detect(f, top)?;
    if f.meta.num_params != 6
        || !matches!(plan.bound, Bound::Countdown)
        || plan.counter != 5
        || !matches!(f.insts.last()?.op, Ret(4))
        || top != plan.body.len() + 6
    {
        return None;
    }
    let ops = |i: usize| f.insts[i].op;
    let LoadThis(t) = ops(0) else { return None };
    let GetById {
        obj,
        dst: x,
        ic: source,
        ..
    } = ops(1)
    else {
        return None;
    };
    let GetById {
        obj: 2,
        dst: y,
        ic: dest,
        ..
    } = ops(2)
    else {
        return None;
    };
    let BitAndU16N {
        dst: low,
        src: 1,
        imm: mask,
    } = ops(3)
    else {
        return None;
    };
    let ShrI8 {
        dst: high,
        src: 1,
        imm: shift,
    } = ops(4)
    else {
        return None;
    };
    let mut temps = RegSet::EMPTY;
    for r in [x, y, low, high] {
        if r < 6 || temps.contains(r) {
            return None;
        }
        temps.insert(r);
    }
    if t < 6 || obj != t || shift >= 32 || mask > 32767 {
        return None;
    }
    let mut inputs = RegSet::EMPTY;
    let mut saved = RegSet::EMPTY;
    saved.insert(4);
    for r in [4, low, high] {
        inputs.insert(r);
    }
    let mut allowed = inputs;
    for r in [0, 3, 5] {
        allowed.insert(r);
    }
    if !plan.inputs.difference(allowed).is_empty()
        || !plan
            .written
            .intersect(f.live_in[top])
            .difference(saved)
            .iter()
            .all(|r| r == 0 || r == 3)
        || plan.written.contains(low)
        || plan.written.contains(high)
    {
        return None;
    }
    let last = plan.body.last()?;
    let PutByVal { val: value, .. } = last.op else {
        return None;
    };
    if plan.accesses[&last.pc] != (y, 3, 0)
        || [4, low, high].contains(&value)
        || !plan.written.contains(value)
    {
        return None;
    }
    let mut read = None;
    let mut update = None;
    for (&pc, &addr) in &plan.accesses {
        if pc == last.pc {
            continue;
        }
        if addr == (x, 0, 0) {
            read.get_or_insert(pc);
        } else if addr == (y, 3, 0) {
            update.get_or_insert(pc);
        } else {
            return None;
        }
    }
    generate(&plan, inputs, saved, 32767)?;
    // As in `generate`, repeated reads share the value of the first.
    let mut loads = std::collections::BTreeMap::new();
    for (&pc, &addr) in plan.accesses.iter().filter(|a| *a.0 != last.pc) {
        loads.entry(addr).or_insert(pc);
    }
    let joined = product::fuse(&plan, inputs, saved, &loads)?;
    Some(Kernel {
        source,
        dest,
        mask,
        shift,
        low,
        high,
        read: read?,
        update: update?,
        value,
        joined,
    })
}

// Allow at most one bounded speculative extension. Only charge it once
// the transaction cannot fail, immediately before its first visible write.
pub(crate) const COMMIT_FUEL: &str = "if (_fuel > 4096u) budget = _fuel - 4096u;
        else {
            uint32_t left = ibex_aot_cross_slice(vm,4096u-_fuel);
            if (!left) break;
            budget = left;
        }";

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if ctx.frame_backed || !ctx.fa.handlers.is_empty() || ctx.hints.word_calls.is_empty() {
        return;
    }
    let mut count = 0;
    for &(id, ..) in ctx.hints.word_calls {
        let Some(f) = ctx.hints.analyses[id as usize].as_ref() else {
            continue;
        };
        if let Some(code) = build(ctx, top, f) {
            out.push_str(&code);
            count += 1;
            if count == 2 {
                break;
            }
        }
    }
}

fn build(ctx: &EmitCtx<'_>, top: usize, f: &FuncAnalysis) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts[top..];
    let test = code
        .iter()
        .take(5)
        .position(|i| matches!(i.op, JLess { .. }))?;
    let JLess {
        a: index,
        b: limit,
        target,
    } = code[test].op
    else {
        return None;
    };
    let (Jmp { target: exit } | Jmp32 { target: exit }) = code.get(test + 1)?.op else {
        return None;
    };
    if code.get(test + 2)?.pc != target {
        return None;
    }
    let end = fa.pc_to_idx.get(&exit)?.checked_sub(top)?;
    if !(8..=96).contains(&end) || test + 2 >= end {
        return None;
    }
    let code = &code[..end];
    let start = code[0].pc;
    if !matches!(code.last()?.op,Jmp{target}|Jmp32{target} if target==start) {
        return None;
    }
    let mut defs = RegSet::EMPTY;
    let mut dest = None;
    let mut calls = 0;
    for inst in code {
        defs.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
        match inst.op {
            PutByVal { obj, .. } => {
                if *dest.get_or_insert(obj) != obj {
                    return None;
                }
            }
            Call { argc: 6, .. } => calls += 1,
            _ => {}
        }
    }
    let dst = dest?;
    if !(1..=3).contains(&calls) || defs.contains(dst) || !defs.contains(index) {
        return None;
    }
    let mut changed = defs.intersect(fa.live_in[top].union(fa.live_in[top + end]));
    changed.remove(index);
    if !changed.is_empty() {
        return None;
    }
    let k = kernel(f)?;
    let id = f.fn_id;
    let prefix = ctx.prefix;
    let regs = f.meta.num_regs;
    let mut pre=format!("    do {{ /* packed word transaction */
        if (budget <= 1u || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || fp+1 >= vm->frames_end ||
            vm->reg_stack_end - (fp->regs + fp->num_regs) < {regs} || vm->funcs[{id}].aot_fn != {prefix}_fn_{id}) break;
        if (r{index} != 0u) break;
        uint32_t _fuel = budget + 4096u;
        int64_t n{index} = (int64_t)u64_to_f64(r{index});\n");
    emit_array_guard(&mut pre, dst, true);
    let mut fixed = vec![None; fa.meta.num_regs as usize];
    for r in fa.live_in[top].difference(defs).iter() {
        fixed[r as usize] = Some(format!("r{r}"));
    }
    for r in defs.iter().filter(|&r| r != index) {
        writeln!(pre, "        int64_t n{r} = 0;").ok()?;
    }
    let mut body = String::new();
    // While guards are being evaluated only private storage can change.
    // Repeated paths may share the same data lookup, including its value.
    let mut fields = std::collections::BTreeMap::new();
    let mut globals = std::collections::BTreeMap::new();
    let mut arrays = RegSet::EMPTY;
    arrays.insert(dst);
    let mut boolean = RegSet::EMPTY;
    let mut first = true;
    let label = |pc| format!("P_{start}_{id}_{pc}");
    let bail = label(exit);
    let mut numbers = RegSet::EMPTY;
    let mut scalars = std::collections::BTreeSet::new();
    let resume = format!("packed_done_{start}_{id}");
    for (pos, i) in code.iter().enumerate() {
        let pc = i.pc;
        if fa.label_pcs.contains(&pc) {
            for r in defs.intersect(fa.live_in[top + pos]).iter() {
                if fixed[r as usize].is_some() || boolean.contains(r) {
                    return None;
                }
            }
            writeln!(body, "{}: ;", label(pc)).ok()?;
        }
        let (uses, writes) = op_use_def(i.op, fa.meta.num_regs);
        let get = |r: u8| fixed[r as usize].clone();
        let mut known = None;
        let mut is_bool = false;
        let mut numeric = uses;
        let op_start = body.len();
        let expr = match i.op {
            GetById { obj, atom, ic, .. } => {
                let src = get(obj)?;
                let field = fields.entry((src.clone(), atom)).or_insert_with(|| {
                    let _ = writeln!(
                        pre,
                        "        uint64_t _f{pc};
        if (({src} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t){src}] != CELL_OBJECT ||
            !ibex_aot_get_callee(vm,cage,{src},{atom}u,&ics[{ic}],&_f{pc})) break;"
                    );
                    format!("_f{pc}")
                });
                known = Some(field.clone());
                numeric.remove(obj);
                None
            }
            GetGlobalById { atom, ic, .. } => {
                let field = globals.entry(atom).or_insert_with(|| {
                    crate::loop_opt_guard::global(&mut pre, &format!("_f{pc}"), ic);
                    format!("_f{pc}")
                });
                known = Some(field.clone());
                None
            }
            Mov { src, .. } if get(src).is_some() => {
                numeric.remove(src);
                known = get(src);
                None
            }
            Mov { src, .. }
            | CallBuiltin {
                base: src,
                bid: 549,
                argc: 1,
                ..
            } => Some(format!("n{src}")),
            LoadZero(_) => Some("0".into()),
            LoadI8 { imm, .. } if imm >= 0 => Some(imm.to_string()),
            AddI8N { src, imm, .. }
            | IncDec {
                old: src,
                delta: imm,
                ..
            } => Some(format!("n{src}+({imm})")),
            Add { a, b, .. }
            | Sub { a, b, .. }
            | Mul { a, b, .. }
            | BitAnd { a, b, .. }
            | Ge { a, b, .. } => {
                let op = match i.op {
                    Add { .. } => "+",
                    Sub { .. } => "-",
                    Mul { .. } => "*",
                    BitAnd { .. } => "&",
                    _ => {
                        is_bool = true;
                        ">="
                    }
                };
                if op == "*" {
                    writeln!(
                        body,
                        "        if (n{a} > 2147483647 || n{b} > 2147483647) goto {bail};"
                    )
                    .ok()?;
                }
                Some(format!("n{a} {op} n{b}"))
            }
            BitAndU16N { src, imm, .. } => Some(format!("n{src} & {imm}")),
            ShrI8 { src, imm, .. } if imm < 32 => {
                Some(format!("(int32_t)(uint32_t)n{src} >> {imm}"))
            }
            ShlI8 { src, imm, .. } if imm < 32 => {
                Some(format!("(int32_t)((uint32_t)n{src} << {imm})"))
            }
            RequireObject { src } if src == dst => {
                numeric.remove(src);
                None
            }
            GetByVal { obj, key, .. } | PutByVal { obj, key, .. } => {
                if defs.contains(obj) || obj == key || matches!(i.op,PutByVal{val,..} if val==obj) {
                    return None;
                }
                numeric.remove(obj);
                if !arrays.contains(obj) {
                    emit_array_guard(&mut pre, obj, true);
                    writeln!(pre, "        if (_data{obj} == _data{dst}) break;").ok()?;
                    arrays.insert(obj);
                }
                writeln!(
                    body,
                    "        if ((uint64_t)n{key} >= _len{obj}) goto {bail};"
                )
                .ok()?;
                match i.op {
                    PutByVal { val, .. } => {
                        writeln!(body,"        if (n{val} > 1073741823) goto {bail}; _out[n{key}] = (uint32_t)n{val};").ok()?;
                        None
                    }
                    _ if obj == dst => Some(format!("_out[n{key}]")),
                    _ => {
                        writeln!(
                            body,
                            "        double _v{pc};
        if (_kind{obj}) {{
            uint32_t sv=rd_u32(_data{obj}+4u*n{key});
            if ((sv&0x80000007u)!=STAG_SMI) goto {bail};
            _v{pc}=(double)(sv>>3);
        }} else {{
            memcpy(&_v{pc},_data{obj}+8u*n{key},8);
            if (!(f64_to_u64(_v{pc})<=f64_to_u64(268435455.) && trunc(_v{pc})==_v{pc})) goto {bail};
        }}"
                        )
                        .ok()?;
                        Some(format!("(int64_t)_v{pc}"))
                    }
                }
            }
            Call {
                base: b,
                argc: 6,
                dst: ret,
            } if b <= 248 => {
                let cv = get(b)?;
                let receiver = get(b + 1)?;
                let output = get(b + 4)?;
                for r in [b, b + 1, b + 4] {
                    numeric.remove(r);
                }
                let src = k.source;
                let dest = k.dest;
                writeln!(
                    pre,
                    "        uint64_t _x{pc},_y{pc}; {{
            if (({cv} & PTAG_MASK)!=PTAG_OBJECT) break;
            const uint8_t *cl=cage+(uint32_t){cv}; uint64_t h; uint32_t m;
            memcpy(&h,cl,8); if ((uint8_t)h!=CELL_CLOSURE || (uint32_t)(h>>32)!={id}u) break;
            memcpy(&m,cl+20,4); if (m!=vm->cur_module_id) break;
            const Pic4 *p=vm->funcs[{id}].ics;
            if (({receiver}&PTAG_MASK)!=PTAG_OBJECT || ({output}&PTAG_MASK)!=PTAG_OBJECT ||
                cage[(uint32_t){receiver}]!=CELL_OBJECT || cage[(uint32_t){output}]!=CELL_OBJECT ||
                !inline_pic_get_obj(vm,cage,{receiver},&p[{src}],&_x{pc}) ||
                !inline_pic_get_obj(vm,cage,{output},&p[{dest}],&_y{pc}) || _y{pc}!=r{dst}) break;
        }}"
                )
                .ok()?;
                if first {
                    if fa.meta.num_regs > 255 {
                        return None;
                    }
                    writeln!(pre, "        uint64_t _source=_x{pc};").ok()?;
                    emit_array_guard_for(&mut pre, 255, true, "_source");
                    pre.push_str("        if (_data255 == _data");
                    writeln!(pre, "{dst}) break;").ok()?;
                    first = false;
                } else {
                    writeln!(pre, "        if (_x{pc} != _source) break;").ok()?;
                }
                let Kernel {
                    low,
                    high,
                    mask,
                    shift,
                    read,
                    update,
                    value,
                    ref joined,
                    ..
                } = k;
                let (a, x, j, c, n) = (b + 2, b + 3, b + 5, b + 6, b + 7);
                let (init, step, finish) = if let Some((expr, bits)) = &joined.independent {
                    // @ref LLP 0004#transactional-word-operations-and-string-scans-2026-12-12
                    // AArch64 can add a shifted register. Keep the product off
                    // the dependency chain even when Clang reassociates sums.
                    (
                        format!("uint64_t wide=(uint64_t)_u4<<{bits};"),
                        format!(
                            "                uint64_t term={expr};
#if defined(__aarch64__) && defined(__GNUC__)
                __asm__(\"\" : \"+r\"(term));
#endif
                wide=term+(wide>>{bits});
                _u{value}=(uint32_t)(wide & {}u);",
                            (1u64 << bits) - 1
                        ),
                        format!("_u4=(uint32_t)(wide>>{bits});"),
                    )
                } else {
                    (String::new(), joined.scalar.clone(), String::new())
                };
                writeln!(body,"        {{
            if (n{n}<1 || n{n}+n{a}>_len255 || n{n}+n{j}>_len{dst} || n{n}+1>=_fuel ||
                n{c}>1073741823 || n{x}>2147483647 || (n{x}>>{shift})>32767) goto {bail};
            uint32_t _u{low}=(uint32_t)n{x}&{mask}u, _u{high}=(uint32_t)n{x}>>{shift}, _u4=(uint32_t)n{c}, _u{value};
            _fuel -= (uint32_t)n{n}+1u;
            uint32_t _bad=0; {init}
#ifdef __clang__
            #pragma clang loop unroll_count(4)
#endif
            for (uint32_t z=0;z<(uint32_t)n{n};z++) {{
                uint32_t _v{read}=_in[n{a}+z], _v{update}=_out[n{j}+z];
                _bad |= _v{update};
{step}
                _out[n{j}+z]=_u{value};
            }}
            {finish} if (_bad>268435455u) goto {bail};
            n{ret}=_u4;
        }}").ok()?;
                None
            }
            JLess { .. } if pos == test => {
                writeln!(
                    body,
                    "        if (n{index} < n{limit}) goto {};",
                    label(target)
                )
                .ok()?;
                None
            }
            Jmp { .. } | Jmp32 { .. } if pos == test + 1 => {
                writeln!(
                    body,
                    "#ifdef IBEX_WORD_HISTORY
{resume}: ;
        uint32_t spent=budget+4096u-_fuel;
#endif
        if (_kind{dst}) {{
            uint32_t high=0;
            for (uint32_t z=0;z<_len{dst};++z) high|=_out[z];
            if (high>268435455u) goto {bail};
        }}
        {COMMIT_FUEL}
#ifdef IBEX_WORD_HISTORY
        if (miss.size) wp_save(&miss,_out,_len{dst},spent,n{index});
#endif
        if (_kind{dst}) {{
            for (uint32_t z=0;z<_len{dst};++z) {{
                uint32_t sv=(_out[z]<<3)|STAG_SMI; memcpy(_data{dst}+4u*z,&sv,4);
            }}
        }} else for (uint32_t z=0;z<_len{dst};++z) {{
            double value=(double)_out[z]; memcpy(_data{dst}+8u*z,&value,8);
        }}
        r{index}=f64_to_u64((double)n{index}); goto L_pc_{exit};"
                )
                .ok()?;
                None
            }
            JTrue { target, .. } | JFalse { target, .. } | Jmp { target } | Jmp32 { target }
                if target >= start && target < exit && target != code[test + 1].pc =>
            {
                let cond = match i.op {
                    JTrue { cond, .. } | JFalse { cond, .. } if boolean.contains(cond) => {
                        numeric.remove(cond);
                        format!(
                            "n{cond} {} 0",
                            if matches!(i.op, JTrue { .. }) {
                                "!="
                            } else {
                                "=="
                            }
                        )
                    }
                    Jmp { .. } | Jmp32 { .. } => "1".into(),
                    _ => return None,
                };
                for r in defs.intersect(fa.live_in_at_pc(target)).iter() {
                    if get(r).is_some() || boolean.contains(r) {
                        return None;
                    }
                }
                let debit = if target <= pc {
                    format!("if (--_fuel==0) goto {bail};")
                } else {
                    String::new()
                };
                writeln!(
                    body,
                    "        if ({cond}) {{ {debit} goto {}; }}",
                    label(target)
                )
                .ok()?;
                None
            }
            _ => return None,
        };
        // Computed numbers have a single representation on every edge.
        // Object aliases may only be forwarded within a basic block.
        for r in numeric.iter() {
            if boolean.contains(r) {
                return None;
            }
            if let Some(raw) = get(r) {
                if !numbers.contains(r) {
                    numbers.insert(r);
                    if !defs.contains(r) {
                        writeln!(pre, "        int64_t n{r};").ok()?;
                    }
                }
                scalars.insert(raw.clone());
                let check = format!(
                    "if ({raw}>f64_to_u64(2147483647.0) || trunc(u64_to_f64({raw}))!=u64_to_f64({raw})) break;"
                );
                writeln!(pre, "        {check}").ok()?;
                // Insert immediately before the operation, after all guards
                // have been hoisted, by using a constant local per field.
                let name = format!("_num{pc}_{r}");
                writeln!(pre, "        int64_t {name}=(int64_t)u64_to_f64({raw});").ok()?;
                body.insert_str(op_start, &format!("        n{r}={name};\n"));
            }
        }
        for r in writes.iter() {
            fixed[r as usize] = known.clone();
            boolean.remove(r);
            if is_bool {
                boolean.insert(r);
            }
            if let Some(ref e) = expr {
                writeln!(
                    body,
                    "        n{r}={e}; if ((uint64_t)n{r}>4503599627370495ull) goto {bail};"
                )
                .ok()?;
            }
        }
    }
    if first {
        return None;
    }
    writeln!(pre, "        uint32_t _in[128], _out[128];").ok()?;
    // Adding 2^52 puts exact small integers in the low mantissa bits.
    // Require a bitwise round trip and the unsigned bound before use.
    for (r, buf) in [(255, "_in"), (dst, "_out")] {
        writeln!(pre,"        if (_len{r}>128) break;
        if (_kind{r}) {{
            uint32_t bad=0;
            for (uint32_t z=0;z<_len{r};++z) {{
                uint32_t sv=rd_u32(_data{r}+4u*z);
                bad|=sv^STAG_SMI; {buf}[z]=sv>>3;
            }}
            if (bad&0x80000007u) goto {bail};
        }} else {{
            uint32_t z=0;
#ifdef IBEX_WORD_NEON
            uint64x2_t bad=vdupq_n_u64(0);
            const float64x2_t bias=vdupq_n_f64(4503599627370496.0);
            for (;z+4<=_len{r};z+=4) {{
                uint64x2_t bits[2];
                float64x2_t encoded[2];
                memcpy(bits,_data{r}+8u*z,sizeof bits);
                for (unsigned j=0;j<2;j++) {{
                    encoded[j]=vaddq_f64(vreinterpretq_f64_u64(bits[j]),bias);
                    uint64x2_t back=vreinterpretq_u64_f64(vsubq_f64(encoded[j],bias));
                    bad=vorrq_u64(bad,veorq_u64(bits[j],back));
                    bad=vorrq_u64(bad,vcgtq_u64(bits[j],vdupq_n_u64(f64_to_u64(268435455.0))));
                }}
                vst1q_u32({buf}+z,vuzp1q_u32(vreinterpretq_u32_f64(encoded[0]),vreinterpretq_u32_f64(encoded[1])));
            }}
            if (vmaxvq_u32(vreinterpretq_u32_u64(bad))) goto {bail};
#endif
            for (;z<_len{r};++z) {{
                uint64_t bits; memcpy(&bits,_data{r}+8u*z,8);
                if (bits>f64_to_u64(268435455.0) || trunc(u64_to_f64(bits))!=u64_to_f64(bits)) goto {bail};
                {buf}[z]=(uint32_t)u64_to_f64(bits);
            }}
        }}").ok()?;
    }
    // Only the two packed streams may feed a reused result. Any other
    // external read must be an alias of the already validated source.
    let mut guard = String::from("1");
    for r in arrays.iter().filter(|&r| r != dst) {
        write!(guard, " && _data{r}==_data255 && _len{r}==_len255").ok()?;
    }
    let mut key = format!("{}u,{start}u,{id}u,_len255,_len{dst}", fa.fn_id);
    for raw in scalars {
        write!(key, ",(uint32_t)u64_to_f64({raw})").ok()?;
    }
    writeln!(pre, "#ifdef IBEX_WORD_HISTORY
        WordMiss miss; miss.size=0;
        if ({guard}) {{
            const uint32_t inputs[]={{{key}}};
            if (wp_lookup(&miss,inputs,sizeof inputs/4,_in,_len255,_out,_len{dst},&_fuel,&n{index})) goto {resume};
        }}
#endif").ok()?;
    writeln!(pre, "{body}\n{bail}: ;\n    }} while (0);").ok()?;
    Some(pre)
}
