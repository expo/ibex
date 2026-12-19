//! Speculate through the read-only paths of a short branching method.
//! @ref LLP 0004#settled-decisions-post-blind-panel — abandon at calls, coercions or budget exhaustion
use super::{EmitCtx, FuncAnalysis, guard_closure};
use crate::analyze::DecodedOp::*;
use std::fmt::Write;

pub(super) fn emit(
    ctx: &EmitCtx<'_>,
    f: &FuncAnalysis,
    site: usize,
    dst: u8,
    args: &[u8],
) -> Option<String> {
    if f.meta.num_params as usize != args.len()
        || args.len() > 2
        || f.insts.len() > 36
        || f.meta.num_regs > 12
        || !f.handlers.is_empty()
        || f.is_fast_leaf
        || f.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
            != 0
        || !f
            .insts
            .iter()
            .any(|i| matches!(i.op, JLess { .. } | JTrue { .. } | JFalse { .. }))
        || !f.insts.iter().any(|i| matches!(i.op, Ret(_)))
    {
        return None;
    }
    let id = f.fn_id;
    let regs = f.meta.num_regs;
    let mut out = format!(
        "      do {{ /* speculative method reader */
        if (budget<=1u || vm->gc_stress || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
            fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{regs} ||
            (_cp_ov&PTAG_MASK)!=PTAG_OBJECT) break;\n"
    );
    guard_closure(&mut out, "_cp_cv", ctx.prefix, id);
    writeln!(
        out,
        "        const Pic4 *_ic=vm->funcs[{id}].ics;
        uint32_t _left=budget-1;"
    )
    .ok()?;
    for r in 0..regs {
        let v = args
            .get(r as usize)
            .map_or_else(|| "ETAG_UNDEFINED".into(), |x| format!("r{x}"));
        writeln!(out, "        uint64_t _q{r}={v};").ok()?;
    }
    let label = |pc| format!("Q_{site}_{pc}");
    for i in &f.insts {
        if f.label_pcs.contains(&i.pc) {
            writeln!(out, "{}: ;", label(i.pc)).ok()?;
        }
        let jump = |target| {
            let debit = if target <= i.pc {
                "if (--_left==0) break;"
            } else {
                ""
            };
            format!("{{ {debit} goto {}; }}", label(target))
        };
        let check = |a, b| format!("if (_q{a}>=FIRST_TAG_BITS || _q{b}>=FIRST_TAG_BITS) break;");
        let s = match i.op {
            LoadThis(r) => format!("_q{r}=_cp_ov;"),
            LoadZero(r) => format!("_q{r}=0;"),
            Mov { src, dst } => format!("_q{dst}=_q{src};"),
            GetById { obj, dst, ic, .. } => format!(
                "if ((_q{obj}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)_q{obj}]!=CELL_OBJECT || !inline_pic_get_own_props(cage,(uint32_t)_q{obj},&_ic[{ic}],&_q{dst})) break;"
            ),
            GetByVal { obj, key, dst } => format!(
                "if ((_q{obj}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)_q{obj}]!=CELL_ARRAY || (cage[(uint32_t)_q{obj}+1] & (FLAG_ARRAY_HAS_INDEX_PROPS>>8)) || !ibex_aot_compact_get_by_val(vm,cage,_q{obj},_q{key},&_q{dst})) break;"
            ),
            IncDec { old, delta, dst } => format!(
                "if (_q{old}>=FIRST_TAG_BITS) break; _q{dst}=f64_to_u64(u64_to_f64(_q{old})+({delta}));"
            ),
            Sub { dst, a, b } => format!(
                "{} _q{dst}=f64_to_u64(u64_to_f64(_q{a})-u64_to_f64(_q{b}));",
                check(a, b)
            ),
            Neq { dst, a, b } | Ge { dst, a, b } => {
                let cmp = if matches!(i.op, Ge { .. }) {
                    ">="
                } else {
                    "!="
                };
                format!(
                    "{} _q{dst}=ETAG_BOOL|(uint64_t)(u64_to_f64(_q{a}){cmp}u64_to_f64(_q{b}));",
                    check(a, b)
                )
            }
            JTrue { cond, target } | JFalse { cond, target } => {
                let test = if matches!(i.op, JTrue { .. }) {
                    "ETAG_TRUE"
                } else {
                    "ETAG_FALSE"
                };
                format!(
                    "if ((_q{cond}&~1ull)!=ETAG_BOOL) break; if (_q{cond}=={test}) {}",
                    jump(target)
                )
            }
            JLess { a, b, target } => format!(
                "{} if (u64_to_f64(_q{a})<u64_to_f64(_q{b})) {}",
                check(a, b),
                jump(target)
            ),
            Jmp { target } | Jmp32 { target } => jump(target),
            CallProp0 { .. } => "break;".into(),
            Ret(r) => format!("r{dst}=_q{r}; budget=_left; _wrapped=1; break;"),
            _ => return None,
        };
        writeln!(out, "        {s}").ok()?;
    }
    out.push_str("      } while (0);\n");
    Some(out)
}
