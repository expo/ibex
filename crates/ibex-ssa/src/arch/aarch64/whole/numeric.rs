//! @ref LLP 0037.000.000#3 — use d0..d7 for numeric inputs and d0 for
//! the result. Caller checks all live parameters before charging entry.
//! No references, helpers or safepoints in the private leaf.
use super::*;

pub(super) fn eligible(flow: &Flow<'_>, argc: usize) -> bool {
    use Op::*;
    let f = flow.body();
    f.meta.num_regs <= 23
        && flow.blocks().len() == 1
        && f.live_in[0].iter().all(|r| (r as usize) < argc)
        && matches!(f.insts.last().map(|i| i.op), Some(Ret(_)))
        && f.insts[..f.insts.len() - 1].iter().all(|i| {
            matches!(
                i.op,
                Mov { .. }
                    | LoadZero(_)
                    | LoadI8 { .. }
                    | LoadI32 { .. }
                    | LoadConstF64 { .. }
                    | Add { .. }
                    | AddN { .. }
                    | AddI8N { .. }
                    | Sub { .. }
                    | SubN { .. }
                    | Mul { .. }
                    | MulN { .. }
                    | Div { .. }
                    | DivN { .. }
            )
        })
}

// Avoid the callee-save bank. d31 is immediate scratch.
fn d(r: u8) -> u32 {
    if r < 8 { r.into() } else { u32::from(r) + 8 }
}

fn constant(a: &mut Arm64Asm<'_>, dst: u32, value: f64) {
    a.mov_imm64(
        9,
        if value.is_nan() {
            VAL_CANONICAL_NAN
        } else {
            value.to_bits()
        },
    );
    a.fmov_d_x(dst, 9);
}

pub(super) fn body(asm: &mut Arm64Asm<'_>, view: &ModuleView<'_>, flow: &Flow<'_>) -> Result<()> {
    use Op::*;
    for &Inst { op, pc, .. } in &flow.body().insts {
        match op {
            Mov { dst, src } => asm.fmov_d(d(dst), d(src)),
            LoadZero(dst) => asm.fmov_d_x(d(dst), X_ZR),
            LoadI8 { dst, imm } => constant(asm, d(dst), imm.into()),
            LoadI32 { dst, imm } => constant(asm, d(dst), imm.into()),
            LoadConstF64 { dst, idx } => constant(
                asm,
                d(dst),
                view.const_f64(idx).ok_or(reject(pc, "number constant"))?,
            ),
            AddI8N { dst, src, imm } => {
                constant(asm, 31, imm.into());
                asm.fadd_d(d(dst), d(src), 31);
            }
            Add { dst, a, b } | AddN { dst, a, b } => asm.fadd_d(d(dst), d(a), d(b)),
            Sub { dst, a, b } | SubN { dst, a, b } => asm.fsub_d(d(dst), d(a), d(b)),
            Mul { dst, a, b } | MulN { dst, a, b } => asm.fmul_d(d(dst), d(a), d(b)),
            Div { dst, a, b } | DivN { dst, a, b } => asm.fdiv_d(d(dst), d(a), d(b)),
            Ret(r) => {
                if r != 0 {
                    asm.fmov_d(0, d(r));
                }
                asm.ret();
            }
            _ => return Err(reject(pc, "non-numeric leaf")),
        }
    }
    Ok(())
}
