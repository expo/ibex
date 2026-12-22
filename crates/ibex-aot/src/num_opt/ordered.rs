//! @ref LLP 0037.000#99 — compare a string against a run of captured cases.
//! Read each live cell at its original turn. Equal lengths still require a
//! content comparison. All other discriminants keep the original branches.
use super::{DecodedOp::*, EmitCtx};
use std::fmt::Write;

pub(super) fn emit(ctx: &EmitCtx<'_>, first: usize) -> Option<String> {
    let f = ctx.fa;
    let code = &f.insts;
    if first == 0 || f.has_loops || ctx.lazy.is_empty() {
        return None;
    }
    let JStrictEq { a, b, .. } = code[first].op else {
        return None;
    };
    // Do not also emit each suffix. A forward exit leaves the last case
    // value in its real destination, even on the default branch.
    if a == b || (first >= 2 && matches!(code[first - 2].op, JStrictEq { .. })) {
        return None;
    }
    let mut out = format!(
        "    if ((r{a}&PTAG_MASK)==PTAG_STRING) {{ /* ordered cell comparisons */
        uint32_t units=rd_u32(cage+(uint32_t)r{a}+OFF_HDR_EXTRA);\n"
    );
    let before_cases = out.len();
    for n in 0..24 {
        let i = first - 1 + n * 2;
        let load = code.get(i)?;
        if let Jmp { target } | Jmp32 { target } = load.op {
            if n < 4 || target <= load.pc {
                return None;
            }
            writeln!(out, "        goto L_pc_{target};\n    }}").ok()?;
            return Some(out);
        }
        let LoadCell { dst, cell } = load.op else {
            return None;
        };
        let branch = code.get(i + 1)?;
        // @ref LLP 0037.000#222 — an initialization flag can interrupt a
        // string case chain. Hand the rest back to the original block.
        // A false flag retries from the first comparison with its operand
        // restored so the original throw and its source location survive.
        if let JTrue { cond, target } = branch.op {
            if n < 4 || target <= branch.pc || cond != dst || dst == a || cell == a || cell == b {
                return None;
            }
            let slot = ctx.lazy.get(&cell)?;
            out.insert_str(before_cases, &format!("        uint64_t first_case=r{b};\n"));
            writeln!(out, "        uint32_t flag_cell=rd_u32(cage+(uint32_t)fp->closure+OFF_CL_UPVALS+4u*{slot}u)&~STAG_MASK;
        uint64_t flag=unpack_sv(cage,rd_u32(cage+flag_cell+OFF_UPVAL_VALUE));
        if (inline_truthy(vm,cage,flag)) {{ r{dst}=flag; goto L_pc_{target}; }}
        r{b}=first_case;
    }}").ok()?;
            return Some(out);
        }
        let JStrictEq {
            a: key,
            b: cmp,
            target,
        } = branch.op
        else {
            return None;
        };
        if key != a || dst != b || cmp != b || target <= branch.pc || cell == a || cell == b {
            return None;
        }
        let slot = ctx.lazy.get(&cell)?;
        if n > 0 {
            writeln!(
                out,
                "        r{cell}=PTAG_CELL|(rd_u32(cage+(uint32_t)fp->closure+OFF_CL_UPVALS+4u*{slot}u)&~STAG_MASK);
        r{b}=unpack_sv(cage,rd_u32(cage+(uint32_t)r{cell}+OFF_UPVAL_VALUE));"
            ).ok()?;
        }
        writeln!(
            out,
            "        if (r{a}==r{b} || ((r{b}&PTAG_MASK)==PTAG_STRING &&
            rd_u32(cage+(uint32_t)r{b}+OFF_HDR_EXTRA)==units &&
            inline_str_strict_eq(vm,cage,r{a},r{b}))) goto L_pc_{target};"
        )
        .ok()?;
    }
    None
}
