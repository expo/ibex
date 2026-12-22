//! @ref LLP 0037.000#83 — enter a predicted guest through its register ABI.

use super::{DecodedOp, EmitCtx, RegSet};
use std::fmt::Write;

/// The caller has checked CELL_CLOSURE and the module, then tried its
/// frame-free alternatives. Emit the fast arm and open the ordinary arm.
#[allow(clippy::too_many_arguments)]
pub(super) fn begin(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    index: usize,
    dst: u8,
    receiver: &str,
    args: &[u8],
    live: RegSet,
    hint: Option<u32>,
) -> bool {
    let Some(kid) = hint else { return false };
    let inst = &ctx.fa.insts[index];
    let pc = inst.pc;
    let len = inst.len;
    let post = pc + len;
    let Some(profile) = ctx.feedback else {
        return false;
    };
    let Some(&(id, hits)) = profile.mono_calls.get(&(ctx.fa.fn_id, (post - 1) as u32)) else {
        return false;
    };
    if id != kid
        || args.len() > 4
        || ctx.regions.is_none_or(|plan| hits < plan.min_site_hits)
        || !ctx.hints.compiled_fns.contains(&kid)
    {
        return false;
    }
    let Some(meta) = ctx.view.function_meta(kid) else {
        return false;
    };
    // The register entry copies four arguments. Keep the exact
    // original stack limit and avoid duplicating large frame fills.
    let slots = usize::from(meta.num_regs);
    if !(4..=super::SCALAR_PROMOTE_MAX_REGS).contains(&slots)
        || meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR != 0
    {
        return false;
    }
    let prefix = ctx.prefix;
    let argc = args.len();
    let mut values = [const { String::new() }; 4];
    for (i, value) in values.iter_mut().enumerate() {
        if let Some(r) = args.get(i) {
            write!(value, "r{r}").unwrap();
        } else {
            value.push_str("ETAG_UNDEFINED");
        }
    }
    let params = values.join(",");
    // A slow register entry can need last-use operands. Discharge all of
    // its guards here before publishing only the live-across set. No
    // effect or budget charge can intervene before the child checks them.
    crate::virtual_frames::begin(out, ctx, index, kid, dst, receiver, args, live);
    crate::virtual_rest::prefix(out, ctx, kid, dst, args);
    writeln!(out, "if (__builtin_expect(_cfid=={kid}u && vm->funcs[{kid}u].aot_fn=={prefix}_fn_{kid} &&
        budget>1u && vm->funcs[{kid}u].code && fp+1<vm->frames_end &&
        (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))>={slots}u && vm->aot_depth<IBEX_AOT_MAX_DEPTH, 1)) {{
        extern __attribute__((visibility(\"hidden\"))) AotRes {prefix}_fn_{kid}_reg(VmState*,CallFrame*,uint64_t,uint64_t,uint64_t,uint64_t,uint64_t,uint64_t);
        CallFrame *_n=fp+1; _n->dst_reg={dst}u; _n->call_len={len}u; _n->argc={argc}u;
        _n->saved_ip=fm->code+{post}u; _n->saved_regs=fp->regs; _n->saved_ics=fm->ics;").unwrap();
    ctx.spill(out, live, pc);
    writeln!(
        out,
        "AotRes pair={prefix}_fn_{kid}_reg(vm,fp,_cv,{receiver},{params});
        vm->aot_depth--; int32_t st=pair.status;
        if (__builtin_expect(st==DISPATCH_BUDGET,0)) return DISPATCH_BUDGET;
        budget=vm->fuel_budget_left;vm->fp=fp;
        if (__builtin_expect(st!=DISPATCH_OK,0)) AOT_EXIT(st,{pc}u);"
    )
    .unwrap();
    ctx.reload(out, live);
    writeln!(out, "r{dst}=pair.value;_called=1; }} else {{").unwrap();
    true
}

/// Use the preceding load as a code-size hint. The generated C checks the actual callee.
pub(super) fn named_native_call(ctx: &EmitCtx<'_>, index: usize) -> Option<(&'static str, String)> {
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

pub(super) fn invoke_prepared(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    hint: Option<u32>,
    pc: usize,
    dst: u8,
    live_after: RegSet,
) {
    let prefix = ctx.prefix;
    let _ = writeln!(
        out,
        "              uint64_t _cret = ETAG_UNDEFINED; int32_t _cst;"
    );
    if let Some(kid) = hint {
        let _ = writeln!(
            out,
            "              if (__builtin_expect(_cfid == {kid}u && _cfm->aot_fn == {prefix}_fn_{kid}, 1)) {{ vm->aot_depth++; _cst = {prefix}_fn_{kid}(vm, _nxt, &_cret); vm->aot_depth--; }}"
        );
        let _ = writeln!(
            out,
            "              else if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}"
        );
    } else {
        let _ = writeln!(
            out,
            "              if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}"
        );
    }
    crate::tail_dispatch::emit(out, ctx, pc);
    let _ = writeln!(
        out,
        "              if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;"
    );
    let _ = writeln!(
        out,
        "              budget = vm->fuel_budget_left; vm->fp = fp;"
    );
    let _ = writeln!(
        out,
        "              if (__builtin_expect(_cst != DISPATCH_OK, 0)) AOT_EXIT(_cst, {pc}u);"
    );
    let _ = write!(out, "              ");
    ctx.reload(out, live_after);
    out.push('\n');
    let _ = writeln!(out, "              r{dst} = _cret; _called = 1;");
}

// @ref LLP 0037.000#189 — choose the existing leaf probe by frequency.
// It must inspect the actual callee and operands even after a shape hit.
pub(super) fn native_hint(ctx: &EmitCtx<'_>, i: usize) -> bool {
    let op = &ctx.fa.insts[i];
    let site = (ctx.fa.fn_id, (op.pc + op.len - 1) as u32);
    ctx.feedback
        .and_then(|f| f.values.get(&site))
        .is_some_and(|v| v.native != 0 && v.hits >= 10_000)
        && std::env::var("IBEX_AOT_IBEX4_FRAME").as_deref() == Ok("builtin")
}

// @ref LLP 0037.000#197 — specialize the helper dispatch after resolving
// the real callee. Keep the same arity cap as the original leaf probe.
pub(super) fn route(ctx: &EmitCtx<'_>, i: usize, n: usize) -> Option<u32> {
    if n > 3 {
        return None;
    }
    let op = &ctx.fa.insts[i];
    let site = (ctx.fa.fn_id, (op.pc + op.len - 1) as u32);
    let v = ctx.feedback?.values.get(&site)?;
    if v.hits < 10_000
        || !matches!(v.native,
        11 | 14 | 19 | 20 | 33 | 35 | 61 | 66 | 67 | 93 | 104 | 211..=214 | 217..=219 |
        221..=223 | 226 | 231..=233 | 250 | 283 | 409)
    {
        return None;
    }
    crate::paths::direct_builtins().then_some(v.native)
}

pub(super) fn emit_route(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    i: usize,
    n: usize,
    dst: u8,
    recv: &str,
) {
    let Some(bid) = route(ctx, i, n) else { return };
    let args = if n == 0 { "NULL" } else { "_na" };
    writeln!(out, "              else if (_nbid == {bid}u) {{ if (ib4_route(vm,cage,_cv,{recv},{bid}u,{args},{n}u,&_nret)) {{ r{dst} = _nret; _called = 1; }} }}").unwrap();
}
