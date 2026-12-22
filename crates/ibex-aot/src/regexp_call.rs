//! `re.exec(s)`, `re.test(s)` and `s.replace(re, t)` without a spill.
//!
//! @ref LLP 0024#20-direct-regular-expression-calls-2026-12-19 — direct calls and unread results

use crate::emit::EmitCtx;
use ibex_bc::DecodedOp::*;
use crate::analyze::RegSet;
use std::fmt::Write as _;

/// Emit a call of `args` registers. A site named after one of the built-in methods first tries the
/// direct entry. The name only picks the site, the runtime checks the callee.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_direct_call(
    out: &mut String, ctx: &EmitCtx<'_>, i: usize, pc: usize, len: usize, dst: u8, callee: &str, this: &str,
    args: &[u8], live_in: RegSet, live_after: RegSet, hint: Option<u32>,
) {
    let name = match ctx.fa.insts[i].op {
        CallProp1 { atom, .. } | CallProp2 { atom, .. } => {
            ctx.view.string_entry(atom.into()).filter(|s| !s.is_two_byte).map(|s| s.raw)
        }
        CallThis1 { callee, .. } | CallThis2 { callee, .. } => crate::closed_world::callee_name(ctx.view, ctx.fa, i, callee),
        _ => None,
    };
    // A call known to go to a program function skips the entry. A function found only by its name
    // is a guess, and the entry rejects it with its first check.
    let guess = name.and_then(|n| ctx.hints.unique_fn_by_name.get(n).copied());
    let site = (hint.is_none() || hint == guess)
        && matches!((name, args.len()), (Some(b"exec" | b"test"), 1) | (Some(b"replace"), 2));
    if site {
        // `live_after` leaves out the own result, so ask the instruction that follows. Without one, read.
        let unused = u32::from(ctx.fa.live_in.get(i + 1).is_some_and(|live| !live.contains(dst)));
        let list: Vec<String> = args.iter().map(|r| format!("r{r}")).collect();
        let _ = writeln!(out, "    {{ uint64_t _rx = ETAG_UNDEFINED; if (__builtin_expect(ibex_aot_call_regexp(vm, cage, {callee}, {this}, (const uint64_t[]){{ {} }}, {}u, {unused}u, &_rx), 1)) r{dst} = _rx; else {{", list.join(", "), args.len());
    }
    crate::emit::emit_ordinary_call(out, ctx, i, pc, len, dst, callee, this, args, live_in, live_after, hint);
    if site {
        out.push_str("    } }\n");
    }
}
