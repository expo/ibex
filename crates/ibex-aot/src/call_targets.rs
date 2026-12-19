//! Guesses about what a call site reaches. Emitted code checks each one before use.

use super::*;

/// Resolve a PGO or static monomorphic constructor `fn_id` for guarded `Construct` devirtualization.
pub(super) fn resolve_ctor_hint_with_pgo(
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    mut reg: u8,
) -> Option<u32> {
    const CTOR_HINT_DISQUALIFY: u16 = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR
        | ibex_bc::FUNC_FLAG_ASYNC
        | ibex_bc::FUNC_FLAG_GENERATOR
        | ibex_bc::FUNC_FLAG_DERIVED_CTOR;
    let is_valid_ctor = |id: u32| {
        ctx.hints.compiled_fns.contains(&id)
            && ctx
                .view
                .function_meta(id)
                .is_some_and(|m| (m.flags & CTOR_HINT_DISQUALIFY) == 0)
    };
    if let Some(cid) = ctx
        .feedback
        .and_then(|fb| fb.mono_callee(ctx.fa.fn_id, pc, len))
        .filter(|&cid| is_valid_ctor(cid))
    {
        return Some(cid);
    }
    let mut use_i = inst_idx;
    // A closure call can be separated from its definition by one store
    // per capture, or by the moves preparing a wide argument list.
    let window = if ctx.fa.meta.num_upvalues != 0 { 32 } else { 16 };
    let start = inst_idx.saturating_sub(window);
    for i in (start..inst_idx).rev() {
        let prev = &ctx.fa.insts[i];
        match prev.op {
            DecodedOp::GetById { dst, atom, .. } | DecodedOp::GetGlobalById { dst, atom, .. } if dst == reg => {
                return ctx
                    .view
                    .string_entry(u32::from(atom))
                    .filter(|se| !se.is_two_byte)
                    .and_then(|se| ctx.hints.unique_ctor_by_name.get(se.raw).copied())
                    .filter(|&id| is_valid_ctor(id));
            }
            DecodedOp::NewClosure { dst, fn_id, .. } | DecodedOp::NewClosure1 { dst, fn_id, .. } if dst == reg => {
                let id = fn_id as u32;
                return is_valid_ctor(id).then_some(id);
            }
            DecodedOp::GetUpval { dst, idx } if dst == reg => {
                return ctx
                    .hints
                    .upval_fn_hints
                    .get(&(ctx.fa.fn_id, idx))
                    .copied()
                    .filter(|&id| is_valid_ctor(id));
            }
            DecodedOp::GetUpvals { dst, start, count }
                if reg >= dst && (reg as usize) < (dst as usize) + (count as usize) =>
            {
                return ctx
                    .hints
                    .upval_fn_hints
                    .get(&(ctx.fa.fn_id, start.wrapping_add(reg - dst)))
                    .copied()
                    .filter(|&id| is_valid_ctor(id));
            }
            DecodedOp::LoadCell { dst, cell } if dst == reg => (reg, use_i) = (cell, i),
            DecodedOp::GetByIdx { dst, obj, idx: 0 } if dst == reg => (reg, use_i) = (obj, i),
            DecodedOp::GetByVal { dst, obj, key } if dst == reg => {
                if i > 0 && matches!(ctx.fa.insts[i - 1].op, DecodedOp::LoadZero(z) if z == key) {
                    (reg, use_i) = (obj, i);
                    continue;
                }
                return None;
            }
            DecodedOp::Mov { dst, src } if dst == reg => (reg, use_i) = (src, i),
            op => {
                if op_may_def(op, ctx.fa.meta.num_regs).contains(reg) {
                    return None;
                }
            }
        }
        if ctx.fa.label_pcs.contains(&prev.pc) {
            break;
        }
    }
    ctx.entry_upval_regs
        .as_ref()
        .and_then(|m| m[reg as usize])
        .filter(|&(_, def_i)| use_i > def_i as usize)
        .and_then(|(idx, _)| ctx.hints.upval_fn_hints.get(&(ctx.fa.fn_id, idx)).copied())
        .filter(|&id| is_valid_ctor(id))
}

// @ref LLP 0004#closure-and-argument-groups-2026-12-12 — keep small recursive
// builders on direct calls and inline global loads even in a large script.
pub(crate) fn recursive_builder(ctx: &EmitCtx<'_>) -> bool {
    ctx.large_unselected
        && !ctx.frame_backed
        && ctx.fa.insts.len() <= 40
        && ctx
            .fa
            .insts
            .iter()
            .any(|i| matches!(i.op, DecodedOp::Construct { .. }))
        && ctx.fa.insts.iter().enumerate().any(|(i, inst)| {
            let callee = match inst.op {
                DecodedOp::Call1 { callee, .. } | DecodedOp::Call2 { callee, .. } => callee,
                _ => return false,
            };
            resolve_call_hint(ctx, i, callee) == Some(ctx.fa.fn_id)
        })
}

// A call on a list terminator need not spill the caller or initialize a
// callee frame. Only forward jumps after the null test may precede return.
// @ref LLP 0004#closure-and-argument-groups-2026-12-12 — guard the function
// identity and retain normal frame construction at a fuel boundary.
pub(super) fn null_base_case(ctx: &EmitCtx<'_>, id: u32, args: &[u8], dst: u8) -> Option<String> {
    use DecodedOp::*;
    let f = ctx.hints.analyses.get(id as usize)?.as_ref()?;
    if f.meta.flags != 0 || !f.handlers.is_empty() || f.meta.num_params as usize != args.len() {
        return None;
    }
    let LoadNull(z) = f.insts.first()?.op else { return None };
    let JStrictNeq { a, b, target } = f.insts.get(1)?.op else { return None };
    if z != b || z == a || target <= f.insts[1].pc {
        return None;
    }
    let input = args.get(a as usize)?;
    let mut i = 2;
    let mut result = a;
    if let LoadNull(r) = f.insts.get(i)?.op {
        result = r;
        i += 1;
    }
    if let Jmp { target } = f.insts.get(i)?.op {
        if target <= f.insts[i].pc {
            return None;
        }
        i = *f.pc_to_idx.get(&target)?;
    }
    if !matches!(f.insts.get(i)?.op, Ret(r) if r == result) {
        return None;
    }
    let prefix = ctx.prefix;
    Some(format!("              if (r{input} == ETAG_NULL && _cfid == {id}u && _cfm->aot_fn == {prefix}_fn_{id} && budget > 1u && !vm->gc_stress) {{ /* inline null base case */
                  --budget; r{dst} = ETAG_NULL; _called = 1;
              }} else {{\n"))
}
