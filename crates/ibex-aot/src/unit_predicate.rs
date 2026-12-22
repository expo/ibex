//! @ref LLP 0004#string-code-units — eliminate a one-unit string used only by a predicate.
use super::{DecodedOp, EmitCtx, FuncAnalysis, Start, emit_call};
use crate::analyze::{analyze_function, op_normal_succs};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Unknown,
    Number,
    Bool,
}

// Carry actual values in mutable C registers. Distinct reaching definitions
// may join only if they agree on the representation of every live input.
fn comparisons(p: &FuncAnalysis, site: usize, code: u8, dst: u8) -> Option<String> {
    use DecodedOp::*;
    use Kind::*;
    let n = p.insts.len();
    let mut incoming = vec![None; n];
    let mut initial = vec![Unknown; p.meta.num_regs as usize];
    initial[code as usize] = Number;
    *incoming.get_mut(2)? = Some(initial);
    let mut body = String::new();
    for (i, inst) in p.insts.iter().enumerate().skip(2) {
        let mut state = incoming[i].take()?;
        if p.cfg_label_pcs.contains(&inst.pc) {
            writeln!(body, "unit_{site}_{}: ;", inst.pc).unwrap();
        }
        match inst.op {
            LoadI8 { dst, imm } => {
                state[dst as usize] = Number;
                writeln!(body, "    pred[{dst}] = {imm};").unwrap();
            }
            Ge { dst, a, b }
            | Le { dst, a, b }
            | Gt { dst, a, b }
            | Lt { dst, a, b }
            | StrictEq { dst, a, b }
                if state[a as usize] == Number && state[b as usize] == Number =>
            {
                let op = match inst.op {
                    Ge { .. } => ">=",
                    Le { .. } => "<=",
                    Gt { .. } => ">",
                    Lt { .. } => "<",
                    _ => "==",
                };
                state[dst as usize] = Bool;
                writeln!(body, "    pred[{dst}] = pred[{a}] {op} pred[{b}];").unwrap();
            }
            JTrue { cond, target } | JFalse { cond, target }
                if state[cond as usize] == Bool && p.pc_to_idx.contains_key(&target) =>
            {
                let neg = if matches!(inst.op, JTrue { .. }) {
                    ""
                } else {
                    "!"
                };
                writeln!(
                    body,
                    "    if ({neg}pred[{cond}]) goto unit_{site}_{target};"
                )
                .unwrap();
            }
            Ret(r) if state[r as usize] == Bool => {
                writeln!(
                    body,
                    "    r{dst} = ETAG_BOOL | (uint64_t)pred[{r}]; --budget; goto pair_done_{};",
                    site + 1
                )
                .unwrap();
                continue;
            }
            _ => return None,
        }
        if i + 1 == n {
            return None;
        }
        for j in op_normal_succs(inst.op, i, n, &p.pc_to_idx)
            .into_iter()
            .flatten()
        {
            if j <= i {
                return None;
            }
            let prior = incoming[j].get_or_insert_with(|| state.clone());
            if p.live_in[j]
                .iter()
                .any(|r| prior[r as usize] != state[r as usize])
            {
                return None;
            }
        }
    }
    Some(body)
}

pub(super) fn emit(out: &mut String, ctx: &EmitCtx<'_>, i: usize) -> bool {
    if let Some(code) = plan(ctx, i) {
        out.push_str(&code);
        return true;
    }
    false
}

fn plan(ctx: &EmitCtx<'_>, i: usize) -> Option<String> {
    use DecodedOp::*;
    let f = ctx.fa;
    let GetByVal { obj, key, dst: tmp } = f.insts[i].op else {
        return None;
    };
    let next = f.insts.get(i + 1)?;
    let Call1 { dst, callee, a0 } = next.op else {
        return None;
    };
    if tmp != a0
        || callee == tmp
        || f.cfg_label_pcs.contains(&next.pc)
        || f.live_after[i + 1].contains(tmp)
        || !f.needs_budget
        || f.start != Start::Entry
        || !f.handlers.is_empty()
    {
        return None;
    }
    let id = emit_call::resolve_call_hint_with_pgo(ctx, i + 1, next.pc, next.len, callee)?;
    if !ctx.hints.dispatch_leaf_set.contains(&id) {
        return None;
    }
    let p = analyze_function(ctx.view, id).ok()?;
    if p.meta.num_params != 1 || p.insts.len() > 48 || !p.handlers.is_empty() || p.has_loops {
        return None;
    }
    let LoadZero(z) = p.insts.first()?.op else {
        return None;
    };
    let CallProp1 {
        dst: code,
        obj: 0,
        a0: arg,
        ic,
        atom,
    } = p.insts.get(1)?.op
    else {
        return None;
    };
    let name = ctx.view.string_entry(atom as u32)?;
    if z == 0 || z != arg || name.is_two_byte || name.raw != b"charCodeAt" {
        return None;
    }
    let body = comparisons(&p, i, code, dst)?;
    let regs = p.meta.num_regs;
    let prefix = ctx.prefix;
    // charCodeAt truncates fractions, indexed property access does not.
    Some(format!(
        "    {{ uint64_t unit;
    if (budget > 1u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end &&
        (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= vm->funcs[{id}].num_regs &&
        (r{callee} & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)r{callee}] == CELL_CLOSURE &&
        rd_u32(cage + (uint32_t)r{callee} + 4) == {id}u &&
        rd_u32(cage + (uint32_t)r{callee} + 20) == vm->cur_module_id &&
        vm->funcs[{id}].aot_fn == {prefix}_fn_{id} &&
        ibex_aot_char_code_at(vm, cage, &vm->funcs[{id}].ics[{ic}], r{obj}, r{key}, &unit) &&
        (double)(uint32_t)u64_to_f64(r{key}) == u64_to_f64(r{key})) {{
    int pred[{regs}]; pred[{code}] = (int)u64_to_f64(unit);
{body}    }} }}
"
    ))
}
