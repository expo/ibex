//! @ref LLP 0037.000#110 — inline a complete multi-string append before spilling.
use crate::analyze::DecodedOp::{Call, GetById};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(crate) fn emit_call_head(out: &mut String, ctx: &EmitCtx<'_>, index: usize, base: u8) {
    let _ = writeln!(out, "    {{ int _called = 0; uint64_t _cv = r{base};");
    let Call {
        argc: argc @ 4..=8,
        dst,
        ..
    } = ctx.fa.insts[index].op
    else {
        return;
    };
    // Smaller calls have a native bridge already. The name is only a code
    // size filter. Argument evaluation may call JS and mutate the receiver.
    for inst in ctx.fa.insts[index.saturating_sub(12)..index].iter().rev() {
        if let GetById {
            dst: callee, atom, ..
        } = inst.op
            && callee == base
            && ctx
                .view
                .string_entry(atom.into())
                .is_some_and(|s| !s.is_two_byte && s.raw == b"push")
        {
            let receiver = base + 1;
            let args = (0..argc)
                .map(|i| format!("r{}", usize::from(base) + 2 + usize::from(i)))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(
                out,
                "      if (ibex_aot_push_strings(vm, cage, _cv, r{receiver}, (uint64_t[]){{{args}}}, {argc}u, &r{dst})) _called = 1; else "
            );
            return;
        }
        if ctx.fa.label_pcs.contains(&inst.pc)
            || crate::analyze::op_use_def(inst.op, ctx.fa.meta.num_regs)
                .1
                .contains(base)
        {
            return;
        }
    }
}
