//! @ref LLP 0004#indexed-array-loops — batch only a dead-scratch nullish path.
use crate::analyze::FuncAnalysis;
use crate::emit::EmitCtx;
use ibex_bc::nullish_walk::{Walk, recognize};
use std::fmt::Write;

pub(crate) fn plan(fa: &FuncAnalysis, top: usize) -> Option<Walk> {
    let walk = recognize(&fa.insts, top, |i| (i.pc, i.op))?;
    if walk.temps().any(|r| fa.live_in[top].contains(r)) {
        return None;
    }
    Some(walk)
}

pub(crate) fn emit(out: &mut String, helpers: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let Some(walk) = plan(ctx.fa, top) else {
        return;
    };
    let bound = walk.bound;
    let index = walk.index;
    let entries = walk.entries;
    let state = walk.state.map_or(entries, |[r, ..]| r);
    let guard = walk
        .check
        .map_or_else(|| "ETAG_TRUE".into(), |[r, ..]| format!("r{r}"));
    let has_state = u8::from(walk.state.is_some());
    let skip = occupied_skip(ctx, top, &walk, state).unwrap_or_else(|| "0, ETAG_UNDEFINED".into());
    helpers.push_str(include_str!("../../ibex-vm/src/dispatch_nullish.h"));
    let _ = writeln!(
        out,
        "    {{ uint32_t n = ibex_nullish_slots(cage, r{bound}, r{state}, r{entries}, {guard}, r{index}, budget, {has_state}, NULL, {skip});"
    );
    let _ = writeln!(
        out,
        "      if (n) {{ r{index} = f64_to_u64(u64_to_f64(r{index}) + n); budget -= n; }} }}"
    );
}

// @ref LLP 0037.000#67 — on the occupied arm, a repeated indexed
// read of the same own slot returns the same object. The compared
// register must still hold the value it had at the top of the loop.
fn occupied_skip(
    ctx: &EmitCtx<'_>,
    top: usize,
    walk: &Walk,
    states: u8,
) -> Option<String> {
    use crate::analyze::DecodedOp::*;
    let fa = ctx.fa;
    let i = walk.occupied?;
    if i == walk.latch {
        return Some("1, ETAG_UNDEFINED".into());
    }
    let GetByVal { dst, obj, key } = fa.insts.get(i)?.op else {
        return None;
    };
    let JStrictNeq { a, b, target } = fa.insts.get(i + 1)?.op else {
        return None;
    };
    if (obj, key) != (states, walk.index)
        || (a != dst && b != dst)
        || fa.insts[walk.latch].pc != target
        || fa.live_in[top].contains(dst)
    {
        return None;
    }
    let other = if a == dst { b } else { a };
    if other == walk.index || !fa.live_in[top].contains(other) || ctx.lazy.contains_key(&other) {
        return None;
    }
    Some(format!("1, r{other}"))
}
