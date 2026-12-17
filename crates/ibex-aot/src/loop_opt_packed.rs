//! Speculate on a bounded integer loop in private storage. A failed
//! arithmetic, layout or fuel check discards all work, including subcalls.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact stores and budget at commit
use super::words::{generate, product};
use super::{Bound, detect};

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
    if !crate::emit::loop_fast::distinct_sites(f)
        || f.meta.num_params != 6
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
    let joined = generate(&plan, inputs, saved, 32767)?.1?;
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

pub(crate) fn emit(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    at: usize,
    module: &crate::PreparedModule<'_>,
) {
    if ctx.frame_backed || !ctx.fa.handlers.is_empty() || ctx.hints.word_calls.is_empty() {
        return;
    }
    let fa = ctx.fa;
    let Some(top) = (at.saturating_sub(4)..=at)
        .rev()
        .find(|&i| fa.cfg_label_pcs.contains(&fa.insts[i].pc))
    else {
        return;
    };
    if fa.counted_loops.contains_key(&fa.insts[top].pc)
        || !crate::emit::loop_fast::distinct_sites(fa)
    {
        return;
    }
    let mut count = 0;
    for &(id, arity, _) in ctx.hints.word_calls {
        if arity != 6 || !ctx.hints.compiled_fns.contains(&id) {
            continue;
        }
        let Some(f) = &module.analyses[id as usize] else {
            continue;
        };
        if let Some(code) = build(ctx, top, at - top, f) {
            out.push_str(&code);
            count += 1;
            if count == 2 {
                break;
            }
        }
    }
}

fn build(ctx: &EmitCtx<'_>, top: usize, test: usize, f: &FuncAnalysis) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts[top..];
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
    let code = code.get(..end)?;
    let start = code[0].pc;
    if !matches!(code.last()?.op,Jmp{target}|Jmp32{target} if target==start) {
        return None;
    }
    // The ordinary header has already evaluated the first bound. A miss
    // resumes at JLess, so even a getter or conversion runs exactly once.
    // Later tests may use only unchanged data properties and integer offsets.
    let mut header = RegSet::EMPTY;
    for inst in &code[..test] {
        match inst.op {
            GetById { dst, .. } | AddI8N { dst, .. } | IncDec { dst, .. } if dst != index => {
                header.insert(dst)
            }
            _ => return None,
        }
    }
    // There is only one entry attempt per traversal. Every return to the
    // comparison must pass through the sole unit increment immediately
    // before the backedge, even when an inner branch skips a store.
    let advance = &code[end - 2];
    let backedge = code.last()?.pc;
    if !matches!(advance.op,
        IncDec { dst, old, delta: 1 } | AddI8N { dst, src: old, imm: 1 }
        if dst == index && old == index)
        || fa.cfg_label_pcs.contains(&backedge)
    {
        return None;
    }
    let mut defs = RegSet::EMPTY;
    let mut uses = RegSet::EMPTY;
    let mut dest = None;
    let mut calls = 0;
    for inst in code {
        let (reads, writes) = op_use_def(inst.op, fa.meta.num_regs);
        if writes.contains(index) && inst.pc != advance.pc {
            return None;
        }
        uses.union_with(reads);
        defs.union_with(writes);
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
    // Linear emission also visits unreachable blocks. Never hoist a guard
    // for a dead register, which may contain a stale object after a GC.
    // The first header may itself collect. A receiver needed only at its
    // start can already be stale at JLess if the backedge is unreachable.
    let stable = fa.live_in[top].intersect(fa.live_in[top + test]);
    if !(1..=3).contains(&calls)
        || defs.contains(dst)
        || !uses.difference(defs.union(stable)).is_empty()
    {
        return None;
    }
    let mut changed = defs.intersect(fa.live_in[top].union(fa.live_in[top + end]));
    changed.remove(index);
    if !changed.is_empty() {
        return None;
    }
    let k = &kernel(f)?;
    let id = f.fn_id;
    let regs = f.meta.num_regs;
    let prefix = ctx.prefix;
    let mut pre = format!(
        "    do {{ /* packed word transaction */
        if (r{index} != 0u || r{limit}<f64_to_u64(4.0) || r{limit}>f64_to_u64(2147483647.0)) break;
        uint32_t _fuel = budget;
        int64_t n{index} = (int64_t)u64_to_f64(r{index});\n"
    );
    emit_array_guard_for(&mut pre, dst, &format!("r{dst}"));
    // A small output cannot amortize staging. Check it before looking
    // up the callee or chasing any of its inputs.
    writeln!(
        pre,
        "        if (_len{dst} < 4u || _len{dst} > 128u) break;"
    )
    .ok()?;
    writeln!(pre, "        if (budget <= 1u || !vm->funcs[{id}].code || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || fp+1 >= vm->frames_end ||
            vm->reg_stack_end - (fp->regs + fp->num_regs) < {regs} || vm->funcs[{id}].aot_fn != {prefix}_fn_{id}) break;").ok()?;
    let mut fixed = vec![None; fa.meta.num_regs as usize];
    for r in stable.difference(defs).iter() {
        fixed[r as usize] = Some(format!("r{r}"));
    }
    for r in defs.iter().filter(|&r| r != index) {
        writeln!(pre, "        int64_t n{r} = 0;").ok()?;
    }
    let mut body = String::new();
    let mut fields = std::collections::BTreeMap::new();
    let mut globals = std::collections::BTreeMap::new();
    let mut arrays = RegSet::EMPTY;
    arrays.insert(dst);
    let mut boolean = RegSet::EMPTY;
    let mut first = true;
    let label = |pc| format!("P_{start}_{id}_{pc}");
    let bail = label(exit);
    let mut numbers = RegSet::EMPTY;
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
            !aot_get_callee(vm,cage,{src},{atom}u,&ics[{ic}],&_f{pc})) break;"
                    );
                    format!("_f{pc}")
                });
                known = Some(field.clone());
                numeric.remove(obj);
                None
            }
            GetGlobalById { atom, ic, .. } => {
                let field = globals.entry(atom).or_insert_with(|| {
                    global(&mut pre, &format!("_f{pc}"), ic);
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
            Add { a, b, .. } | Sub { a, b, .. } | Mul { a, b, .. } | Ge { a, b, .. } => {
                let op = match i.op {
                    Add { .. } => "+",
                    Sub { .. } => "-",
                    Mul { .. } => "*",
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
            BitAnd { a, b, .. } => Some(format!("(int32_t)((uint32_t)n{a} & (uint32_t)n{b})")),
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
                    emit_array_guard_for(&mut pre, obj, &format!("r{obj}"));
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
                        writeln!(body,"        if (n{val} > (_kind{dst} ? 268435455 : 1073741823)) goto {bail}; _out[n{key}] = (uint32_t)n{val};").ok()?;
                        None
                    }
                    _ if obj == dst => Some(format!("_out[n{key}]")),
                    _ => {
                        writeln!(
                            body,
                            "        uint32_t _v{pc};
        if (_kind{obj}) {{
            uint32_t sv; memcpy(&sv,_data{obj}+4u*n{key},4);
            _v{pc}=sv>>3;
        }} else {{
            uint64_t bits; memcpy(&bits,_data{obj}+8u*n{key},8);
            _v{pc}=(uint32_t)u64_to_f64(bits);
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
                    emit_array_guard_for(&mut pre, 255, "_source");
                    pre.push_str("        if (_data255 == _data");
                    writeln!(pre, "{dst}) break;").ok()?;
                    first = false;
                } else {
                    writeln!(pre, "        if (_x{pc} != _source) break;").ok()?;
                }
                k.emit_step(&mut body, b, ret, dst, &bail)?;
                None
            }
            JLess { .. } if pos == test => {
                // A getter can change the receiver shape before returning.
                // Match every live header result against the guarded reread.
                for r in header.intersect(fa.live_in[top + test]).iter() {
                    if let Some(raw) = get(r) {
                        writeln!(pre, "        if ({raw} != r{r}) break;").ok()?;
                    } else {
                        writeln!(
                            body,
                            "        if (f64_to_u64((double)n{r}) != r{r}) goto {bail};"
                        )
                        .ok()?;
                    }
                }
                writeln!(
                    body,
                    "        if (n{index} < n{limit}) goto {};",
                    label(target)
                )
                .ok()?;
                None
            }
            Jmp { .. } | Jmp32 { .. } if pos == test + 1 => {
                ctx.reset_loop_caches(&mut body);
                writeln!(
                    body,
                    "        budget = _fuel;
        if (_kind{dst}) {{
            for (uint32_t z=0;z<_len{dst};++z) {{
                uint32_t sv=(_out[z]<<3)|STAG_SMI;
                memcpy(_data{dst}+4u*z,&sv,4);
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
                let debit = if target == start {
                    if pc != backedge {
                        return None;
                    }
                    format!("if (--_fuel==0) goto {bail};")
                } else if target <= pc {
                    // Bound speculation even when the caller supplied a large slice.
                    format!("if (--_fuel==0 || budget-_fuel>16384u) goto {bail};")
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
    // Reject shared storage first. Remaining read-only arrays are stable
    // throughout the transaction. Check them before computing any words.
    for r in arrays.iter().filter(|&r| r != dst) {
        validate_words(&mut pre, r, None, &bail)?;
    }
    writeln!(pre, "        uint32_t _in[128], _out[128];").ok()?;
    // Validate every slot before speculation, including unchanged slots
    // written back at commit. A hole must replay in ordinary code.
    // @ref LLP 0031.000#review-refinements — existing SMI slots only
    for (r, buf) in [(255, "_in"), (dst, "_out")] {
        validate_words(&mut pre, r, Some(buf), &bail)?;
    }
    writeln!(pre, "{body}\n{bail}: ;\n    }} while (0);").ok()?;
    Some(pre)
}

fn validate_words(out: &mut String, r: u8, buffer: Option<&str>, bail: &str) -> Option<()> {
    let smi_copy = buffer.map(|b| format!("{b}[z]=sv>>3;")).unwrap_or_default();
    // A 2^52 bias leaves small integers in the low mantissa bits.
    // Verify a bitwise round trip, including the sign of zero.
    let double_copy = buffer
        .map(|b| format!("{b}[z]=(uint32_t)f64_to_u64(encoded);"))
        .unwrap_or_default();
    writeln!(
        out,
        "        if (_len{r}>128) break;
        if (_kind{r}) {{
            uint32_t invalid=0;
            for (uint32_t z=0;z<_len{r};++z) {{
                uint32_t sv; memcpy(&sv,_data{r}+4u*z,4);
                invalid |= (sv ^ STAG_SMI) & (STAG_MASK | 0x80000000u);
                {smi_copy}
            }}
            if (invalid) goto {bail};
        }} else {{
            uint64_t bad=0;
            for (uint32_t z=0;z<_len{r};++z) {{
                uint64_t bits; memcpy(&bits,_data{r}+8u*z,8);
                double encoded=u64_to_f64(bits)+0x1p52;
                bad |= bits ^ f64_to_u64(encoded-0x1p52);
                bad |= (bits>f64_to_u64(268435455.0));
                {double_copy}
            }}
            if (bad) goto {bail};
        }}"
    )
    .ok()
}

fn emit_array_guard_for(out: &mut String, r: u8, value: &str) {
    let _ = writeln!(
        out,
        "        if (({value} & PTAG_MASK) != PTAG_OBJECT) break;"
    );
    let _ = writeln!(
        out,
        "        uint8_t *_data{r}; uint32_t _len{r}, _kind{r}; {{"
    );
    let _ = writeln!(
        out,
        "            uint8_t *_a = cage + (uint32_t){value}; uint32_t _m, _s, _p, _dl;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_m, _a, 4); _kind{r} = _m >> 16; if ((_m & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || _kind{r} > 2u) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_len{r}, _a + OFF_HDR_EXTRA, 4); memcpy(&_s, _a + OFF_ARR_STORAGE, 4); memcpy(&_p, _a + OFF_ARR_PROPS, 4); if (_p || !_s) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_dl, cage + _s + OFF_DA_LEN, 4); if (_dl != _len{r}) break; _data{r} = cage + _s + OFF_DA_ELEMS; }}"
    );
}

fn global(out: &mut String, name: &str, ic: u8) {
    let _ = writeln!(
        out,
        "        uint64_t {name}; {{
            const uint8_t *g = cage + vm->global_obj; uint64_t h; memcpy(&h,g,8);
            const PicEntry *e = ics[{ic}].entries;
            if (!e->shape_id || e->shape_id != (uint32_t)(h >> 32)) break;
            uint32_t cap = (uint16_t)(h >> 16), slot = e->slot;
            if ((e->kind_epoch & 255u) == PIC_OWN_OVERFLOW && e->aux_u32 == cap) slot += cap;
            else if ((e->kind_epoch & 255u) != PIC_OWN_INLINE || slot >= cap) break;
            if (!inline_read_own_slot(cage,g,cap,slot,&{name})) break;
        }}"
    );
}

impl Kernel {
    fn emit_step(&self, body: &mut String, b: u8, ret: u8, dst: u8, bail: &str) -> Option<()> {
        let Kernel {
            low,
            high,
            mask,
            shift,
            read,
            update,
            value,
            joined,
            ..
        } = self;
        let (a, x, j, c, n) = (b + 2, b + 3, b + 5, b + 6, b + 7);
        let (init, step, finish) = if let Some((expr, bits)) = &joined.independent {
            // @ref LLP 0004#settled-decisions-post-blind-panel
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
                    (1u64 << *bits) - 1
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
                _bad |= _u{value};
                _out[n{j}+z]=_u{value};
            }}
            {finish} if (_bad>268435455u) goto {bail};
            n{ret}=_u4;
        }}").ok()?;
        Some(())
    }
}
