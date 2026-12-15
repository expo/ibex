//! @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — lower
//! read-only integer predicates into native integers and boolean exits.
use super::{DecodedOp::*, FuncAnalysis};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Unknown,
    Receiver,
    Integer,
    Boolean,
}

// Every branch exits through the final return. On the fallthrough path
// all earlier loads dominate, and no store, call or getter can intervene.
pub(super) fn lower(f: &FuncAnalysis) -> Option<String> {
    use Kind::*;
    if f.meta.num_params != 0
        || f.meta.num_regs > 8
        || f.insts.len() > 24
        || !f
            .insts
            .iter()
            .any(|i| matches!(i.op, BitAnd { .. } | BitOr { .. } | BitXor { .. }))
    {
        return None;
    }
    let (end, ops) = f.insts.split_last()?;
    let Ret(result) = end.op else { return None };
    let mut kinds = [Unknown; 256];
    let mut fields = BTreeMap::new();
    let mut body = String::from("    /* native integer predicate */\n");
    for r in 0..f.meta.num_regs {
        writeln!(body, "    int32_t p{r} = 0; (void)p{r};").ok()?;
    }
    for i in ops {
        let (dst, kind, expr) = match i.op {
            LoadThis(d) => {
                kinds[d as usize] = Receiver;
                continue;
            }
            LoadZero(d) => (d, Integer, "0".into()),
            LoadI8 { dst, imm } => (dst, Integer, imm.to_string()),
            GetById { obj, dst, atom, ic } if kinds[obj as usize] == Receiver => {
                if let Some(prev) = fields.get(&atom) {
                    (dst, Integer, format!("field_{prev}"))
                } else {
                    fields.insert(atom, i.pc);
                    let pc = i.pc;
                    writeln!(
                        body,
                        "    if ((this_v & PTAG_MASK)!=PTAG_OBJECT) return 0;
    int32_t field_{pc};
    if (!aot_read_smi(cage,(uint32_t)this_v,&ics[{ic}],&field_{pc})) return 0;"
                    )
                    .ok()?;
                    (dst, Integer, format!("field_{pc}"))
                }
            }
            GetGlobalById { dst, ic, .. } => {
                writeln!(
                    body,
                    "    if (!aot_read_smi(cage,vm->global_obj,&ics[{ic}],&p{dst})) return 0;"
                )
                .ok()?;
                kinds[dst as usize] = Integer;
                continue;
            }
            BitAnd { dst, a, b }
            | BitOr { dst, a, b }
            | BitXor { dst, a, b }
            | Neq { dst, a, b }
            | Eq { dst, a, b }
            | Gt { dst, a, b }
            | Lt { dst, a, b }
                if kinds[a as usize] == Integer && kinds[b as usize] == Integer =>
            {
                let (kind, op) = match i.op {
                    BitAnd { .. } => (Integer, "&"),
                    BitOr { .. } => (Integer, "|"),
                    BitXor { .. } => (Integer, "^"),
                    Neq { .. } => (Boolean, "!="),
                    Eq { .. } => (Boolean, "=="),
                    Gt { .. } => (Boolean, ">"),
                    _ => (Boolean, "<"),
                };
                (dst, kind, format!("p{a} {op} p{b}"))
            }
            JTrue { cond, target } | JFalse { cond, target }
                if target == end.pc && cond == result && kinds[cond as usize] == Boolean =>
            {
                let neg = if matches!(i.op, JFalse { .. }) {
                    "!"
                } else {
                    ""
                };
                writeln!(
                    body,
                    "    if ({neg}p{cond}) {{ *out_ret=ETAG_BOOL | (uint32_t)p{cond}; return 1; }}"
                )
                .ok()?;
                continue;
            }
            _ => return None,
        };
        kinds[dst as usize] = kind;
        writeln!(body, "    p{dst}={expr};").ok()?;
    }
    if fields.is_empty() || kinds[result as usize] != Boolean {
        return None;
    }
    writeln!(
        body,
        "    *out_ret=ETAG_BOOL | (uint32_t)p{result}; return 1;"
    )
    .ok()?;
    Some(body)
}
