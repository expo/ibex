//! @ref LLP 0037.000#189 — select a narrower indexed read by operand classes. The compiled
//! guard consumes both original values before the destination changes.
use crate::{emit::EmitCtx, pgo_feedback::ValueFeedback as V};

pub(crate) fn probe(ctx: &EmitCtx<'_>, i: usize) -> Option<&'static str> {
    let site = (ctx.fa.fn_id, ctx.fa.insts[i].pc as u32);
    let v = ctx.feedback?.values.get(&site)?;
    if v.hits < 10_000 {
        return None;
    }
    let mode = std::env::var("IBEX_AOT_IBEX4_KEYS").ok()?;
    if !matches!(mode.as_str(), "all" | "check") {
        return None;
    }
    match (v.first, v.second) {
        (V::PLAIN, V::STRING) => Some("ib4_key_name"),
        (V::PLAIN, V::SYMBOL) => Some("ib4_key_symbol"),
        (V::STRING, V::SMI) => Some("ib4_key_char"),
        (V::TYPED, V::SMI) => Some("ib4_key_typed"),
        _ => None,
    }
}

pub(super) fn emit(out: &mut String) {
    if let Ok(mode @ ("all" | "check")) = std::env::var("IBEX_AOT_IBEX4_KEYS").as_deref() {
        if mode == "check" {
            out.push_str("#define IB4_CHECK_KEY 1\n");
        }
        out.push_str(include_str!("indexed.c"));
    }
}
