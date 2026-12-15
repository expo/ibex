//! Single-block numeric loops with several unit-stride array cursors.
//! @ref LLP 0004#settled-decisions-post-blind-panel — guard a whole chunk before its first store

use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt::emit_unboxed_body;
use std::collections::BTreeMap;
use std::fmt::Write;

#[path = "loop_opt_word_call.rs"]
pub(crate) mod word_call;
#[path = "loop_opt_words.rs"]
mod words;
#[path = "loop_opt_packed.rs"]
pub(crate) mod packed;

enum Bound {
    Register(u8),
    Cell(u8),
    Countdown,
}

pub(crate) struct Loop<'a> {
    body: &'a [Inst],
    counter: u8,
    bound: Bound,
    inclusive: bool,
    inputs: RegSet,
    written: RegSet,
    arrays: RegSet,
    // At iteration i the access at pc uses entry[base] + offset + i.
    accesses: BTreeMap<usize, (u8, u8, i32)>,
}

pub(crate) fn detect(fa: &FuncAnalysis, top: usize) -> Option<Loop<'_>> {
    let code = &fa.insts[top..];
    let pc = code[0].pc;
    // The test can be laid out before or after the body. In both cases each
    // successful test and body together consume exactly one backward jump.
    let (start, end, counter, bound, inclusive, header_len) = if let [
        Inst {
            op:
                IncDec {
                    dst: t,
                    old: n,
                    delta: -1,
                },
            ..
        },
        Inst {
            op: Mov { dst, src },
            ..
        },
        Inst {
            op: LoadZero(z), ..
        },
        Inst {
            op: Ge { dst: flag, a, b },
            ..
        },
        Inst {
            op: JTrue { cond, target },
            ..
        },
        ..,
    ] = code
    {
        if dst != n
            || src != t
            || a != t
            || b != z
            || flag != cond
            || t == z
            || n == z
            || n == flag
            || *target >= pc
        {
            return None;
        }
        (
            *fa.pc_to_idx.get(target)?,
            top,
            *n,
            Bound::Countdown,
            false,
            5,
        )
    } else {
        let cell = match code[0].op {
            LoadCell { dst, cell } => Some((dst, cell)),
            _ => None,
        };
        let skip = usize::from(cell.is_some());
        let (counter, limit, target, inclusive, test_len) = match code[skip..].first()?.op {
            JLess { a, b, target } | JLessN { a, b, target } => (a, b, target, false, 1),
            Le { dst, a, b } => {
                let JTrue { cond, target } = code.get(skip + 1)?.op else {
                    return None;
                };
                if cond != dst {
                    return None;
                }
                (a, b, target, true, 2)
            }
            _ => return None,
        };
        let bound = if let Some((dst, cell)) = cell {
            if dst != limit || cell == dst || dst == counter {
                return None;
            }
            Bound::Cell(cell)
        } else {
            Bound::Register(limit)
        };
        let len = skip + test_len + 1;
        if code.get(len)?.pc != target {
            return None;
        }
        let start = top + len;
        let end = start
            + fa.insts[start..].iter().take(65).position(
                |inst| matches!(inst.op, Jmp { target } | Jmp32 { target } if target == pc),
            )?;
        if !matches!(code[len-1].op, Jmp { target } | Jmp32 { target } if target > fa.insts[end].pc)
        {
            return None;
        }
        (start, end, counter, bound, inclusive, len)
    };
    if end <= start || end - start > 64 {
        return None;
    }
    let body = &fa.insts[start..end];
    let mut temps = RegSet::EMPTY;
    for inst in &code[..header_len] {
        temps.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
    }
    if matches!(bound, Bound::Countdown) {
        temps.remove(counter);
    }
    // The ordinary test runs again after the chunk. Its intermediate results
    // must not be inputs to the body, even through the next iteration.
    if !temps.intersect(fa.live_in[start]).is_empty() || temps.contains(counter) {
        return None;
    }

    let mut arrays = RegSet::EMPTY;
    let mut required_objects = RegSet::EMPTY;
    let mut inputs = RegSet::EMPTY;
    let mut written = RegSet::EMPTY;
    let mut accesses = BTreeMap::new();
    let mut origins = BTreeMap::new();
    for inst in body {
        let (mut uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        let origin = |r: u8| origins.get(&r).copied().unwrap_or(Some((r, 0)));
        let derived = match inst.op {
            // Compound indexed assignments check the receiver and coerce
            // the key before reading it. Only elide the former for a guarded
            // array. ToPropertyKey (549) returns numeric inputs unchanged in
            // the VM, so it preserves the cursor, including signed zero.
            RequireObject { src } => {
                required_objects.insert(src);
                uses.remove(src);
                None
            }
            Mov { src, .. }
            | CallBuiltin {
                bid: 549,
                base: src,
                argc: 1,
                ..
            } => origin(src),
            IncDec {
                old: src,
                delta: imm,
                ..
            }
            | AddI8N { src, imm, .. } => origin(src).map(|(r, off)| (r, off + i32::from(imm))),
            GetByVal { obj, key, .. } | PutByVal { obj, key, .. } => {
                if obj == key || matches!(inst.op, PutByVal { val, .. } if val == obj) {
                    return None;
                }
                arrays.insert(obj);
                uses.remove(obj);
                let (base, offset) = origin(key)?;
                accesses.insert(inst.pc, (obj, base, offset));
                None
            }
            LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | LoadConstF64 { .. }
            | Add { .. }
            | AddN { .. }
            | Sub { .. }
            | SubN { .. }
            | Mul { .. }
            | MulN { .. }
            | Div { .. }
            | DivN { .. }
            | Neg { .. }
            | BitAnd { .. }
            | BitOr { .. }
            | BitXor { .. }
            | BitNot { .. }
            | BitAndI8N { .. }
            | BitAndU16N { .. }
            | ShlI8 { .. }
            | ShrI8 { .. }
            | UShrI8 { .. } => None,
            _ => return None,
        };
        for r in defs.iter() {
            origins.insert(r, derived);
        }
        inputs.union_with(uses.difference(written));
        written.union_with(defs);
    }
    if arrays.is_empty()
        || !required_objects.difference(arrays).is_empty()
        || !arrays.intersect(inputs.union(written)).is_empty()
        || accesses
            .values()
            .any(|&(_, r, _)| origins.get(&r) != Some(&Some((r, 1))))
    {
        return None;
    }
    let changed = written.union(temps);
    match bound {
        Bound::Countdown
            if inputs.contains(counter)
                || written.contains(counter)
                || arrays.contains(counter) =>
        {
            return None;
        }
        Bound::Register(r) | Bound::Cell(r) if changed.contains(r) => return None,
        _ => {}
    }
    if !matches!(bound, Bound::Countdown) && origins.get(&counter) != Some(&Some((counter, 1))) {
        return None;
    }
    inputs.insert(counter);
    Some(Loop {
        body,
        counter,
        bound,
        inclusive,
        inputs,
        written,
        arrays,
        accesses,
    })
}

/// Inside a speculative block, bind a dense array's data, length and
/// representation. Only checked accesses can handle SmallValue elements.
/// Captured bounds, and arithmetic whose split products this pass joins (Crypto runs 3% faster).
/// `loop_opt::affine` covers the other loops.
pub(crate) fn applies(fa: &FuncAnalysis, top: usize) -> bool {
    detect(fa, top).is_some_and(|lp| {
        matches!(lp.bound, Bound::Cell(_))
            || (!fa.counted_loops.contains_key(&fa.insts[top].pc)
                && lp.body.iter().any(|i| matches!(i.op, Mul { .. } | MulN { .. })))
    })
}

pub(crate) fn emit_array_guard(out: &mut String, r: u8, checked: bool) {
    emit_array_guard_for(out, r, checked, &format!("r{r}"));
}

pub(crate) fn emit_array_guard_for(out: &mut String, r: u8, checked: bool, value: &str) {
    let _ = writeln!(out, "        if (({value} & PTAG_MASK) != PTAG_OBJECT) break;");
    let _ = writeln!(
        out,
        "        uint8_t *_data{r}; uint32_t _len{r}, _kind{r}; {{"
    );
    let _ = writeln!(
        out,
        "            uint8_t *_a = cage + (uint32_t){value}; uint32_t _m, _s, _p, _dl;"
    );
    let max_kind = if checked { 2 } else { 0 };
    let _ = writeln!(
        out,
        "            memcpy(&_m, _a, 4); _kind{r} = _m >> 16; if ((_m & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || _kind{r} > {max_kind}u) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_len{r}, _a + 4, 4); memcpy(&_s, _a + 12, 4); memcpy(&_p, _a + 16, 4); if (_p || !_s) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_dl, cage + _s + 8, 4); if (_dl != _len{r}) break; _data{r} = cage + _s + 16; }}"
    );
}

pub(crate) fn emit_affine_loop(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let Some(plan) = detect(ctx.fa, top) else {
        return;
    };
    let n = plan.counter;
    // A SmallValue access can fail inside a chunk. Only allow it if every
    // possible bailout precedes the iteration's first observable write.
    let mut stored = false;
    let checked = plan.body.iter().all(|inst| match inst.op {
        GetByVal { .. } => !stored,
        PutByVal { .. } => !std::mem::replace(&mut stored, true),
        _ => true,
    });
    let carried = plan.written.intersect(ctx.fa.live_in[top]);
    let _ = writeln!(out, "    do {{ /* unit-stride array loop */");
    for r in plan.inputs.iter() {
        let _ = writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;");
    }
    for r in plan.inputs.union(plan.written).iter() {
        if plan.inputs.contains(r) {
            let _ = writeln!(out, "        double _d{r} = u64_to_f64(r{r});");
        } else {
            let _ = writeln!(out, "        double _d{r};");
        }
    }
    // Leave the last fuel unit to the generic backedge so a pause always
    // observes the exact registers and PC, including condition temporaries.
    let _ = writeln!(
        out,
        "        if (budget <= 1u || !(_d{n} >= 0 && _d{n} <= 2147483647.0 && trunc(_d{n}) == _d{n})) break;"
    );
    if matches!(plan.bound, Bound::Countdown) {
        let _ = writeln!(out, "        uint32_t _count = (uint32_t)_d{n};");
    } else {
        match plan.bound {
            Bound::Cell(cell) => {
                let _ = writeln!(
                    out,
                    "        if ((r{cell} & PTAG_MASK) != PTAG_CELL) break; uint32_t _sv; memcpy(&_sv, cage + (uint32_t)r{cell} + OFF_UPVAL_VALUE, 4); uint64_t _lim = unpack_sv(cage, _sv);"
                );
            }
            Bound::Register(r) => {
                let _ = writeln!(out, "        uint64_t _lim = r{r};");
            }
            Bound::Countdown => unreachable!(),
        }
        let eq = u8::from(plan.inclusive);
        let _ = writeln!(
            out,
            "        double _end = u64_to_f64(_lim); if (_lim >= FIRST_TAG_BITS || !(_end >= _d{n} && _end <= 2147483647.0 && trunc(_end) == _end)) break;"
        );
        let _ = writeln!(
            out,
            "        uint32_t _count = (uint32_t)_end - (uint32_t)_d{n} + {eq}u;"
        );
    }
    out.push_str("        if (_count >= budget) _count = budget - 1u; if (!_count) break;\n");
    for r in plan.arrays.iter() {
        emit_array_guard(out, r, checked);
    }
    let mut cursors = RegSet::EMPTY;
    if !matches!(plan.bound, Bound::Countdown) {
        cursors.insert(n);
    }
    for (&at, &(obj, base, offset)) in &plan.accesses {
        cursors.insert(base);
        let _ = writeln!(out, "        double _key{at} = _d{base} + ({offset});");
        let _ = writeln!(
            out,
            "        if (!(_key{at} >= 0 && _key{at} + _count <= _len{obj} && trunc(_d{base}) == _d{base})) break;"
        );
    }
    // The guards bound every cursor to exact integers, and detect() proved
    // a net step of one. Reconstruct them from the completed count rather
    // than carrying floating-point recurrences through the vectorizable loop.
    let saved = carried.difference(cursors);
    for r in saved.iter() {
        let _ = writeln!(out, "        double _last{r};");
    }
    out.push_str("        uint32_t _i = 0;\n");
    if checked {
        // Keep early exits out of the dense double loop. The C compiler can
        // still check for aliasing and retain scalar order when necessary.
        out.push_str("        if (1");
        for r in plan.arrays.iter() {
            let _ = write!(out, " && !_kind{r}");
        }
        out.push_str(") {\n");
        if words::emit(out, &plan, cursors, saved) {
            // A partial integer chunk has already committed its prefix.
            // Resume via the original test with the last completed carry.
            out.push_str("        if (!_i)\n");
        }
        emit_chunk(out, ctx.view, &plan, saved, false);
        out.push_str("        } else\n");
    }
    emit_chunk(out, ctx.view, &plan, saved, checked);
    // Fall through to the original test with only completed iterations
    // committed. A hole, non-number or unboxable store restarts that iteration.
    out.push_str("        if (!_i) break; budget -= _i;\n");
    if matches!(plan.bound, Bound::Countdown) {
        let _ = writeln!(out, "        r{n} = f64_to_u64(_d{n} - _i);");
    }
    for r in carried.intersect(cursors).iter() {
        let _ = writeln!(out, "        r{r} = f64_to_u64(u64_to_f64(r{r}) + _i);");
    }
    for r in saved.iter() {
        let _ = writeln!(out, "        r{r} = f64_to_u64(_last{r});");
    }
    out.push_str("    } while (0);\n");
}

fn emit_chunk(
    out: &mut String,
    view: &ibex_bc::ModuleView<'_>,
    plan: &Loop<'_>,
    saved: RegSet,
    checked: bool,
) {
    // Use fixed-size builtin copies for the bounds-proven double accesses.
    // Darwin's fortified memcpy leaves calls that prevent vectorization.
    out.push_str("        for (; _i < _count; ++_i) {\n");
    for inst in plan.body {
        let at = inst.pc;
        match inst.op {
            GetByVal { obj, dst, .. } => {
                if checked {
                    let _ = writeln!(
                        out,
                        "            if (_kind{obj}) {{ uint32_t sv; memcpy(&sv, _data{obj} + ((size_t)_key{at} + _i) * 4u, 4);"
                    );
                    let _ = writeln!(
                        out,
                        "                if ((sv & STAG_MASK) != STAG_SMI) break; _d{dst} = (double)((int32_t)sv >> 3); }} else"
                    );
                }
                let _ = writeln!(
                    out,
                    "            __builtin_memcpy(&_d{dst}, _data{obj} + ((size_t)_key{at} + _i) * 8u, 8);"
                );
            }
            PutByVal { obj, val, .. } => {
                if checked {
                    let _ = writeln!(
                        out,
                        "            if (_kind{obj}) {{ uint32_t old, sv; uint8_t *slot = _data{obj} + ((size_t)_key{at} + _i) * 4u;"
                    );
                    let _ = writeln!(
                        out,
                        "                memcpy(&old, slot, 4); if (old == SV_EMPTY || !pack_sv_noalloc(f64_to_u64(_d{val}), &sv)) break; memcpy(slot, &sv, 4); }} else"
                    );
                }
                let _ = writeln!(
                    out,
                    "            {{ uint64_t bits = f64_to_u64(_d{val}); __builtin_memcpy(_data{obj} + ((size_t)_key{at} + _i) * 8u, &bits, 8); }}"
                );
            }
            RequireObject { .. } => {}
            CallBuiltin {
                dst,
                base: old,
                bid: 549,
                argc: 1,
            }
            | IncDec { dst, old, delta: 0 } => {
                if dst != old {
                    let _ = writeln!(out, "            _d{dst} = _d{old};");
                }
            }
            IncDec { dst, old, delta } => {
                let _ = writeln!(out, "            _d{dst} = _d{old} + ({delta});");
            }
            _ => emit_unboxed_body(out, view, std::slice::from_ref(inst), None, "            "),
        }
    }
    for r in saved.iter() {
        let _ = writeln!(out, "            _last{r} = _d{r};");
    }
    out.push_str("        }\n");
}
