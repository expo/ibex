//! Hoist captured dimensions and bounds checks out of strided dense-array loops.
//! @ref LLP 0004#settled-decisions-post-blind-panel — guard before the first store, preserve backedge fuel

use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt::emit_unboxed_body;
use std::fmt::Write;

pub(crate) struct StridedLoop<'a> {
    body: &'a [Inst],
    index_ops: u64,
    counter: u8,
    bound: u8,
    arrays: RegSet,
    cells: RegSet,
    inputs: RegSet,
    written: RegSet,
}

pub(crate) fn detect(fa: &FuncAnalysis, top: usize) -> Option<StridedLoop<'_>> {
    let code = &fa.insts[top..];
    // Load the bound, branch into the body on success, otherwise exit.
    let [
        Inst {
            op: LoadCell {
                dst: limit,
                cell: bound,
            },
            pc,
            ..
        },
        Inst {
            op:
                Le {
                    dst: flag,
                    a: counter,
                    b,
                },
            ..
        },
        Inst {
            op: JTrue { cond, target },
            ..
        },
        Inst {
            op: Jmp { target: exit } | Jmp32 { target: exit },
            ..
        },
        rest @ ..,
    ] = code
    else {
        return None;
    };
    if limit != b || cond != flag || rest.first()?.pc != *target {
        return None;
    }
    let end = rest
        .iter()
        .take(66)
        .position(|inst| matches!(inst.op, Jmp { target } | Jmp32 { target } if target == *pc))?;
    let (step, body) = rest[..end].split_last()?;
    if *exit <= rest[end].pc {
        return None;
    }
    if !matches!(step.op,
        IncDec { dst, old: src, delta: 1 } | AddI8N { dst, src, imm: 1 }
        if dst == *counter && src == *counter)
    {
        return None;
    }
    let mut temps = RegSet::EMPTY;
    temps.insert(*limit);
    temps.insert(*flag);
    if temps.contains(*counter) || !temps.intersect(fa.live_in[top + 4]).is_empty() {
        return None;
    }

    let mut arrays = RegSet::EMPTY;
    let mut cells = RegSet::EMPTY;
    let mut inputs = RegSet::EMPTY;
    let mut written = RegSet::EMPTY;
    let mut index_ops = 0;
    let mut data = RegSet::EMPTY;
    inputs.insert(*counter);
    for (i, inst) in body.iter().enumerate() {
        let (mut uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        // Index expressions may only combine nonnegative integer inputs via
        // monotone arithmetic. Negated and loaded array data are values only.
        let index = match inst.op {
            LoadCell { cell, .. } => {
                cells.insert(cell);
                uses.remove(cell);
                true
            }
            LoadZero(_) | LoadI8 { imm: 0.., .. } | LoadI32 { imm: 0.., .. } => true,
            Mov { .. }
            | Add { .. }
            | AddN { .. }
            | Mul { .. }
            | MulN { .. }
            | AddI8N { imm: 0.., .. } => data.intersect(uses).is_empty(),
            Neg { .. } => false,
            GetByVal { obj, key, .. } | PutByVal { obj, key, .. } => {
                if obj == key
                    || data.contains(key)
                    || matches!(inst.op, PutByVal { val, .. } if val == obj)
                {
                    return None;
                }
                arrays.insert(obj);
                uses.remove(obj);
                false
            }
            _ => return None,
        };
        if index {
            index_ops |= 1u64 << i;
            data = data.difference(defs);
        } else {
            data.union_with(defs);
        }
        inputs.union_with(uses.difference(written));
        written.union_with(defs);
    }
    // A captured dimension in the body distinguishes this from unit-stride
    // loops. No loop-carried register dependence other than the final step.
    if arrays.is_empty() || cells.is_empty() {
        return None;
    }
    cells.insert(*bound);
    if !cells.intersect(arrays.union(temps)).is_empty()
        || !arrays
            .union(cells)
            .intersect(inputs.union(written))
            .is_empty()
        || !inputs.intersect(written).is_empty()
    {
        return None;
    }
    Some(StridedLoop {
        body,
        index_ops,
        counter: *counter,
        bound: *bound,
        arrays,
        cells,
        inputs,
        written,
    })
}

pub(crate) fn emit_strided_loop(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let Some(plan) = detect(ctx.fa, top) else {
        return;
    };
    let n = plan.counter;
    let bound = plan.bound;
    out.push_str("    do { /* strided dense array loop */\n        if (budget <= 1u) break;\n");
    for r in plan.inputs.iter() {
        let _ = writeln!(
            out,
            "        if (r{r} >= FIRST_TAG_BITS) break; double _d{r} = u64_to_f64(r{r});"
        );
        let _ = writeln!(
            out,
            "        if (!(_d{r} >= 0 && _d{r} <= 2147483647 && trunc(_d{r}) == _d{r})) break;"
        );
    }
    for r in plan.cells.iter() {
        let _ = writeln!(
            out,
            "        if ((r{r} & PTAG_MASK) != PTAG_CELL) break; double _cell{r}; {{ uint32_t sv; memcpy(&sv, cage + (uint32_t)r{r} + OFF_UPVAL_VALUE, 4); uint64_t v = unpack_sv(cage, sv); if (v >= FIRST_TAG_BITS) break; _cell{r} = u64_to_f64(v); }}"
        );
        let _ = writeln!(
            out,
            "        if (!(_cell{r} >= 0 && _cell{r} <= 2147483647 && trunc(_cell{r}) == _cell{r})) break;"
        );
    }
    // Leave the final fuel unit to the ordinary loop and its pause machinery.
    let _ = writeln!(
        out,
        "        if (_d{n} > _cell{bound}) break; uint32_t _count = (uint32_t)_cell{bound} - (uint32_t)_d{n} + 1u;"
    );
    out.push_str("        if (_count >= budget) _count = budget - 1u;\n");
    for r in plan.arrays.iter() {
        crate::loop_opt_affine::emit_array_guard(out, r, false);
    }
    for r in plan.written.iter() {
        let _ = writeln!(out, "        double _d{r};");
    }
    // The last iteration bounds every key, even with repeated multiplications.
    // Overflow to infinity or NaN fails the test. No array data is read here.
    let _ = writeln!(out, "        _d{n} = _d{n} + (_count - 1u);");
    for check in [true, false] {
        if !check {
            let _ = writeln!(
                out,
                "        _d{n} = u64_to_f64(r{n}); for (uint32_t _i = 0; _i < _count; ++_i, ++_d{n}) {{"
            );
        }
        for (i, inst) in plan.body.iter().enumerate() {
            match inst.op {
                GetByVal { obj, key, .. } | PutByVal { obj, key, .. } if check => {
                    let _ = writeln!(out, "            if (!(_d{key} < _len{obj})) break;");
                }
                _ if check && plan.index_ops & (1u64 << i) == 0 => continue,
                LoadCell { dst, cell } => {
                    let _ = writeln!(out, "            _d{dst} = _cell{cell};");
                }
                GetByVal { obj, key, dst } => {
                    let _ = writeln!(
                        out,
                        "            memcpy(&_d{dst}, _data{obj} + (size_t)_d{key} * 8u, 8);"
                    );
                }
                PutByVal { obj, key, val } => {
                    let _ = writeln!(
                        out,
                        "            {{ uint64_t bits = f64_to_u64(_d{val}); memcpy(_data{obj} + (size_t)_d{key} * 8u, &bits, 8); }}"
                    );
                }
                _ => emit_unboxed_body(
                    out,
                    ctx.view,
                    std::slice::from_ref(inst),
                    None,
                    "            ",
                ),
            }
        }
    }
    out.push_str("        }\n        budget -= _count;\n");
    let _ = writeln!(out, "        r{n} = f64_to_u64(_d{n});");
    for r in plan.written.intersect(ctx.fa.live_in[top]).iter() {
        let _ = writeln!(out, "        r{r} = f64_to_u64(_d{r});");
    }
    out.push_str("    } while (0);\n");
}
