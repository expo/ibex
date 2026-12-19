//! Calls of natives that a property or global name predicts.
use crate::analyze::DecodedOp;
use crate::emit::EmitCtx;

/// Use the preceding load as a code-size hint. The generated C checks the actual callee.
pub(crate) fn named_native_call(ctx: &EmitCtx<'_>, index: usize) -> Option<(&'static str, String)> {
    use DecodedOp::*;
    let name = |atom: u16| {
        ctx.view
            .string_entry(atom.into())
            .filter(|s| !s.is_two_byte)
            .map(|s| s.raw)
    };
    let origin = |reg| {
        for inst in ctx.fa.insts[index.saturating_sub(12)..index].iter().rev() {
            let defs = crate::analyze::op_use_def(inst.op, ctx.fa.meta.num_regs).1;
            if defs.contains(reg) {
                return Some(inst.op);
            }
            if ctx.fa.label_pcs.contains(&inst.pc) {
                break;
            }
        }
        None
    };
    let maximum = |atom, a0, a1| {
        if name(atom)? != b"max" {
            return None;
        }
        // For nonnegative IEEE doubles through positive infinity, unsigned bit
        // order is numeric order. Other values use the ordinary native call.
        Some((
            "BID_MATH_MAX",
            format!(
                "r{a0} <= UINT64_C(0x7ff0000000000000) && r{a1} <= UINT64_C(0x7ff0000000000000) && ((_nret = r{a0} > r{a1} ? r{a0} : r{a1}), 1)"
            ),
        ))
    };
    match ctx.fa.insts[index].op {
        CallProp1 { atom, a0, .. } => match name(atom)? {
            b"toFixed" => Some((
                "BID_NUMBER_TO_FIXED",
                format!("try_to_fixed_two(vm, cage, _tv, r{a0}, &_nret)"),
            )),
            b"isArray" => Some((
                "BID_ARRAY_IS_ARRAY",
                format!("inline_try_array_is_array(vm, cage, r{a0}, &_nret)"),
            )),
            _ => None,
        },
        Call1 { callee, a0, .. } => {
            let GetGlobalById { atom, .. } = origin(callee)? else {
                return None;
            };
            match name(atom)? {
                b"Number" => Some((
                    "BID_NUMBER_CTOR",
                    format!("try_short_decimal(vm, r{a0}, &_nret)"),
                )),
                b"String" => Some((
                    "BID_STRING_CTOR",
                    format!("(r{a0} & PTAG_MASK) == PTAG_STRING && ((_nret = r{a0}), 1)"),
                )),
                _ => None,
            }
        }
        CallProp2 { atom, a0, a1, .. } => maximum(atom, a0, a1),
        CallThis2 { callee, a0, a1, .. } => {
            let GetById { atom, .. } = origin(callee)? else {
                return None;
            };
            maximum(atom, a0, a1)
        }
        _ => None,
    }
}
