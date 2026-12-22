//! @ref LLP 0037.000#101 — combine a captured index, a checked string call and its consumer.
use super::Plan;
use crate::analyze::{DecodedOp::*, Start};
use crate::emit::EmitCtx;
use std::fmt::Write;

mod array;

pub(super) fn plan(helpers: &mut String, ctx: &EmitCtx<'_>) -> Plan {
    let f = ctx.fa;
    let mut plan = Plan::default();
    // Frame-backed functions have no deferred cell stores. Keep recovery
    // in that same register window and leave resumable entries alone.
    if !ctx.frame_backed
        || f.start != Start::Entry
        || !f.has_loops
        || !f.handlers.is_empty()
        || f.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return plan;
    }
    for i in 0..f.insts.len() {
        let Some((end, body)) = character(ctx, i).or_else(|| array::build(ctx, i)) else {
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
        let mut code = crate::lazy_captures::decode(ctx.lazy, &f.insts[i..end], f.meta.num_regs);
        writeln!(code, "    do {{\n{body}").unwrap();
        ctx.reset_after_region(&mut code);
        writeln!(code, "        goto after_act_{end};\n    }} while (0);").unwrap();
        plan.branches.insert(i, code);
        plan.resumes.insert(end);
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
