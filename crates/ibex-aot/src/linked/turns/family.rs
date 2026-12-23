//! @ref LLP 0037.000.000#3 — admit a family of leaf callbacks by verifying
//! their bodies. The actual closure selects the inline caches at run time.
use super::{FuncAnalysis, ModuleView, Op, analyze};

/// Only the atom of an ordinary read may vary. Each member has a distinct,
/// verified cache at the same index. There are no captured values, calls,
/// implicit reads of this, jumps, or operations that can write through an alias.
pub(crate) fn signature(f: &FuncAnalysis) -> Option<Vec<Op>> {
    use Op::*;
    if f.meta.num_upvalues != 0 || f.meta.num_ics == 0 || f.insts.len() > 32 {
        return None;
    }
    let mut signature = vec![];
    for inst in &f.insts {
        let mut op = inst.op;
        match &mut op {
            GetById { atom, .. } => *atom = 0,
            Mov { .. }
            | LoadZero(_)
            | LoadI8 { .. }
            | Add { .. }
            | AddN { .. }
            | Sub { .. }
            | SubN { .. }
            | Mul { .. }
            | MulN { .. }
            | Div { .. }
            | DivN { .. }
            | AddI8N { .. }
            | Mod { .. }
            | Lt { .. }
            | Le { .. }
            | Gt { .. }
            | Ge { .. }
            | Ret(_) => {}
            _ => return None,
        }
        signature.push(op);
    }
    Some(signature)
}

pub(super) fn members(view: &ModuleView<'_>, f: &FuncAnalysis) -> Option<Vec<u32>> {
    let base = signature(f)?;
    let mut ids = vec![f.fn_id];
    for id in 0..view.header.num_functions {
        let m = view.function_meta(id)?;
        if id == f.fn_id
            || m.flags != f.meta.flags
            || m.num_regs != f.meta.num_regs
            || m.num_params != f.meta.num_params
            || m.num_ics != f.meta.num_ics
            || m.code_len > 256
            || m.num_upvalues != 0
        {
            continue;
        }
        if let Ok(other) = analyze(view, id)
            && signature(&other).as_ref() == Some(&base)
        {
            ids.push(id);
            if ids.len() == 8 {
                break;
            }
        }
    }
    (ids.len() > 1).then_some(ids)
}
