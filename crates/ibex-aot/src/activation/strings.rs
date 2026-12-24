//! @ref LLP 0037.000#101 — combine a captured index, a checked string call and its consumer.
use super::Plan;
use crate::analyze::{DecodedOp::*, Start};
use crate::emit::EmitCtx;
use std::fmt::Write;

mod array;

pub(super) fn plan(helpers: &mut String, ctx: &EmitCtx<'_>) -> Plan {
    let f = ctx.fa;
    let mut plan = Plan::default();
    // Mixed storage still has a register window and no deferred
    // cell stores. The destinations name either C locals or slots.
    let policy = std::env::var("IBEX_AOT_IBEX4_CHAR_BRANCHES");
    let enable = matches!(policy.as_deref(), Ok("read" | "switch" | "both"));
    let arrays = ctx.frame_backed || policy.as_deref() == Ok("both");
    if !ctx.has_frame_slots
        || (!ctx.frame_backed && !enable)
        || f.start != Start::Entry
        || !f.has_loops
        || !f.handlers.is_empty()
        || f.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return plan;
    }
    for i in 0..f.insts.len() {
        let Some((end, body)) =
            character(ctx, i).or_else(|| if arrays { array::build(ctx, i) } else { None })
        else {
            continue;
        };
        if f.insts[i + 1..end]
            .iter()
            .any(|x| f.label_pcs.contains(&x.pc))
        {
            continue;
        }
        if plan.branches.is_empty() {
            helpers.push_str(include_str!("strings.c"));
        }
        let mut code = crate::lazy_captures::decode(ctx.fa, ctx.lazy, &f.insts[i..end]);
        writeln!(code, "    do {{\n{body}").unwrap();
        ctx.reset_after_region(&mut code);
        if matches!(policy.as_deref(), Ok("switch" | "both"))
            && let Some(dispatch) = dispatch(ctx, i, end)
        {
            code.push_str(&dispatch);
        } else {
            writeln!(code, "        goto after_act_{end};").unwrap();
            plan.resumes.insert(end);
        }
        code.push_str("    } while (0);\n");
        plan.branches.insert(i, code);
    }
    plan
}

fn named(ctx: &EmitCtx<'_>, atom: u16, name: &[u8]) -> bool {
    ctx.view
        .string_entry(atom.into())
        .is_some_and(|s| !s.is_two_byte && s.raw == name)
}

fn character(ctx: &EmitCtx<'_>, i: usize) -> Option<(usize, String)> {
    let f = ctx.fa;
    let end = i + 4;
    let GetById {
        dst: lookup,
        obj,
        atom,
        ic,
    } = f.insts[i].op
    else {
        return None;
    };
    let LoadCell { dst: arg, cell } = f.insts.get(i + 1)?.op else {
        return None;
    };
    let CallThis1 {
        dst,
        callee,
        this_r,
        a0,
    } = f.insts.get(i + 2)?.op
    else {
        return None;
    };
    let StoreCell { cell: target, val } = f.insts.get(i + 3)?.op else {
        return None;
    };
    if end >= f.insts.len()
        || callee != lookup
        || this_r != obj
        || a0 != arg
        || val != dst
        || [obj, cell, target, arg].contains(&lookup)
        || [obj, target].contains(&arg)
        || dst == target
        || f.live_after[end - 1].contains(lookup)
        || f.live_after[end - 1].contains(arg)
        || !named(ctx, atom, b"charCodeAt")
    {
        return None;
    }
    Some((
        end,
        format!(
            "        uint64_t unit;
        if (!sr_char(vm, ics+{ic}, r{obj}, r{cell}, r{target}, &unit)) break;
        r{dst}=unit;"
        ),
    ))
}

// @ref LLP 0037.000#101 — a successful sr_char has already published
// a nonnegative integral code unit. In a tree of signed byte comparisons
// every code unit above 127 follows the same path as 128.
fn dispatch(ctx: &EmitCtx<'_>, start: usize, end: usize) -> Option<String> {
    let f = ctx.fa;
    if end != start + 4 || !matches!(f.insts[start].op, GetById { .. }) {
        return None;
    }
    let StoreCell { val: key, .. } = f.insts[end - 1].op else {
        return None;
    };
    let default = destination(f, end, key, 128)?;
    let mut cases = String::new();
    let mut n = 0;
    for ch in 0..128 {
        let target = destination(f, end, key, ch)?;
        if target != default {
            writeln!(cases, "            case {ch}: goto L_pc_{target};").ok()?;
            n += 1;
        }
    }
    if !(4..=48).contains(&n) {
        return None;
    }
    Some(format!(
        "        switch ((uint32_t)u64_to_f64(unit)) {{\n{cases}            default: goto L_pc_{default};\n        }}\n"
    ))
}

fn destination(f: &crate::analyze::FuncAnalysis, mut at: usize, key: u8, ch: i16) -> Option<usize> {
    use ibex_bc::spec::{TYPEOF_TAG_NEGATE, TYPEOF_TAG_NUMBER};
    let mut scratch = None;
    let mut literal = 0;
    for _ in 0..32 {
        let inst = f.insts.get(at)?;
        let (take, target) = match inst.op {
            JTypeOf { src, tag, target }
                if src == key && tag == (TYPEOF_TAG_NUMBER | TYPEOF_TAG_NEGATE) =>
            {
                (false, target)
            }
            JStrictNeq { a, b, target } if a == key && b == key => (false, target),
            LoadI8 { dst, imm } if dst != key && scratch.is_none_or(|r| r == dst) => {
                scratch = Some(dst);
                literal = i16::from(imm);
                at += 1;
                continue;
            }
            JStrictEq { a, b, target } if a == key && Some(b) == scratch => (ch == literal, target),
            JLessN { a, b, target } if a == key && Some(b) == scratch => (ch < literal, target),
            JStrictEqI8 { a, imm, target } if a == key => (ch == i16::from(imm), target),
            Jmp { target } | Jmp32 { target } => (true, target),
            _ => {
                if scratch.is_some_and(|r| f.live_in[at].contains(r)) {
                    return None;
                }
                return f.label_pcs.contains(&inst.pc).then_some(inst.pc);
            }
        };
        if target <= inst.pc {
            return None;
        }
        at = if take {
            *f.pc_to_idx.get(&target)?
        } else {
            at + 1
        };
    }
    None
}
