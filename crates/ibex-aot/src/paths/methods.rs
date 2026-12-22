//! @ref LLP 0037.000#166 — predict which guard to try. Only the live
//! receiver and cache entry can prove a data property.
use super::EmitCtx;

fn enabled() -> bool {
    std::env::var("IBEX_AOT_IBEX4_METHODS").as_deref() == Ok("family")
}

pub(crate) fn emit(out: &mut String) {
    if enabled() {
        out.push_str(include_str!("methods.c"));
    }
}

pub(crate) fn predicted(ctx: &EmitCtx<'_>, last: usize) -> Option<&'static str> {
    let sample = ctx.feedback?.values.get(&(ctx.fa.fn_id, last as u32))?;
    if sample.hits < 10_000 || !crate::emit::loop_fast::distinct_sites(ctx.fa) {
        return None;
    }
    family(sample.native)
}

pub(super) fn family(id: u32) -> Option<&'static str> {
    if !enabled() {
        return None;
    }
    Some(match id {
        11..=19 | 31 | 32 | 61 | 81..=83 | 453 => "ib4_constructor_method",
        33..=50 | 276..=286 => "ib4_array_method",
        62..=75 | 174..=176 | 290..=295 => "ib4_text_method",
        131 | 132 => "ib4_function_method",
        171..=173 => "ib4_regexp_method",
        211..=219 => "ib4_map_method",
        221..=227 => "ib4_set_method",
        _ => return None,
    })
}
