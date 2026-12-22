//! @ref LLP 0037.000#87 — prove a forwarding chain before preparing its first frame.
use crate::PreparedModule;
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use std::fmt::Write;

// As in the §42 entry probe, the shape here controls code size. The live
// verified roles on all three functions authorize the shortcut.
fn candidate(ctx: &EmitCtx<'_>, id: u32) -> bool {
    let Some(meta) = ctx.view.function_meta(id) else {
        return false;
    };
    meta.num_params == 2
        && meta.num_ics == 2
        && meta.code_len <= 80
        && ctx
            .view
            .function_code(&meta)
            .is_some_and(|b| b.first() == Some(&(ibex_bc::Opcode::NewRestArray as u8)))
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    module: Option<&PreparedModule<'_>>,
) {
    let Some(fb) = ctx.feedback else { return };
    if !ctx.fa.insts.iter().any(|i| {
        matches!(i.op, Call3 { .. } | Call { argc: 3, .. })
            && fb
                .mono_callee(ctx.fa.fn_id, i.pc, i.len)
                .is_some_and(|id| candidate(ctx, id))
    }) {
        return;
    }
    helpers.push_str(include_str!("worklist.c"));
    helpers.push_str(include_str!("virtual_rest.c"));
    if let Some(code) = module.and_then(|m| pair(ctx, m)) {
        out.push_str(&code);
    }
}

// The site has checked the closure tag and module. A miss falls through to
// the existing register entry, including its stack and suspension handling.
pub(crate) fn prefix(out: &mut String, ctx: &EmitCtx<'_>, kid: u32, dst: u8, args: &[u8]) {
    let [mode, array, key] = args else { return };
    if !candidate(ctx, kid) {
        return;
    }
    let prefix = ctx.prefix;
    writeln!(
        out,
        "    uint64_t vr_result;
    if (_cfid=={kid}u && vm->funcs[{kid}u].aot_fn=={prefix}_fn_{kid} &&
        budget>3u && vr_read(vm,fp,_cv,r{mode},r{array},r{key},&vr_result)) {{
        r{dst}=vr_result; budget-=3u; _called=1;
    }} else"
    )
    .unwrap();
}

fn distinct(regs: &[u8]) -> bool {
    regs.iter().enumerate().all(|(i, r)| !regs[..i].contains(r))
}

// Both functions read this.field and call a captured wrapper. The second
// read can be shared only when the first is an own data slot on this
// receiver and the called getter reads the identical property name.
struct Read {
    capture: u8,
    this: u8,
    value: u8,
    field: u16,
}
fn read(f: &FuncAnalysis) -> Option<Read> {
    if f.start != Start::Entry
        || f.meta.num_params != 0
        || !f.handlers.is_empty()
        || f.has_loops
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let GetUpval {
        dst: cell,
        idx: capture,
    } = f.insts[0].op
    else {
        return None;
    };
    let LoadThis(this) = f.insts[1].op else {
        return None;
    };
    let GetById {
        dst: value,
        obj,
        atom: field,
        ic: 0,
    } = f.insts[3].op
    else {
        return None;
    };
    (obj == this && f.insts[2].op == RequireObject { src: this } && this != cell && value != cell)
        .then_some(Read {
            capture,
            this,
            value,
            field,
        })
}

fn wrapper(ctx: &EmitCtx<'_>, f: &FuncAnalysis, site: usize) -> Option<u32> {
    let inst = &f.insts[site];
    let &(id, hits) = ctx
        .feedback?
        .mono_calls
        .get(&(f.fn_id, (inst.pc + inst.len - 1) as u32))?;
    (hits >= ctx.regions?.min_site_hits && candidate(ctx, id)).then_some(id)
}

fn inner(ctx: &EmitCtx<'_>, f: &FuncAnalysis, field: u16, wrap: u32) -> Option<(u8, i8)> {
    if f.insts.len() != 15 {
        return None;
    }
    let r = read(f)?;
    if r.field != field || wrapper(ctx, f, 7)? != wrap {
        return None;
    }
    let op = |i: usize| f.insts[i].op;
    let GetUpval { dst: cell, .. } = op(0) else {
        return None;
    };
    let LoadCell {
        dst: fun,
        cell: src,
    } = op(4)
    else {
        return None;
    };
    let LoadZero(mode) = op(5) else { return None };
    let LoadI8 { dst: off, imm } = op(6) else {
        return None;
    };
    let Call3 {
        dst: item,
        callee,
        a0,
        a1,
        a2,
    } = op(7)
    else {
        return None;
    };
    let GetGlobalById {
        dst: owner, ic: 1, ..
    } = op(8)
    else {
        return None;
    };
    let CallProp1 {
        dst: test,
        obj,
        a0: arg,
        ic: 2,
        ..
    } = op(9)
    else {
        return None;
    };
    let Mov {
        dst: ret,
        src: found,
    } = op(11)
    else {
        return None;
    };
    (src == cell
        && distinct(&[r.value, fun, mode, off])
        && (callee, a0, a1, a2) == (fun, mode, r.value, off)
        && item != owner
        && item != test
        && (obj, arg, found) == (owner, item, item)
        && op(10)
            == JFalse {
                cond: test,
                target: f.insts[13].pc,
            }
        && op(12)
            == Jmp {
                target: f.insts[14].pc,
            }
        && op(13) == LoadNull(ret)
        && op(14) == Ret(ret))
    .then_some((r.capture, imm))
}

fn pair(ctx: &EmitCtx<'_>, m: &PreparedModule<'_>) -> Option<String> {
    let f = ctx.fa;
    if f.insts.len() != 17 {
        return None;
    }
    let r = read(f)?;
    let op = |i: usize| f.insts[i].op;
    let GetUpval { dst: cell, .. } = op(0) else {
        return None;
    };
    let GetById {
        dst: other,
        obj,
        atom,
        ic: 1,
    } = op(4)
    else {
        return None;
    };
    let LoadCell {
        dst: fun,
        cell: src,
    } = op(5)
    else {
        return None;
    };
    let LoadZero(mode) = op(6) else { return None };
    let Mov {
        dst: array,
        src: value,
    } = op(7)
    else {
        return None;
    };
    let LoadNull(null) = op(8) else { return None };
    let LoadI8 {
        dst: key,
        imm: missing,
    } = op(10)
    else {
        return None;
    };
    let LoadI8 {
        dst: alt,
        imm: present,
    } = op(12)
    else {
        return None;
    };
    let Call3 {
        dst,
        callee,
        a0,
        a1,
        a2,
    } = op(13)
    else {
        return None;
    };
    if !distinct(&[cell, r.this, r.value, other, fun, mode, array, null, key])
        || (obj, src, value, key) != (r.this, cell, r.value, alt)
        || op(9)
            != (JStrictNeq {
                a: other,
                b: null,
                target: f.insts[12].pc,
            })
        || op(11)
            != (Jmp {
                target: f.insts[13].pc,
            })
        || (callee, a0, a1, a2) != (fun, mode, array, key)
        || op(14)
            != (JNotNullish {
                cond: dst,
                target: f.insts[16].pc,
            })
        || op(15) != LoadNull(dst)
        || op(16) != Ret(dst)
    {
        return None;
    }
    let wrap = wrapper(ctx, f, 13)?;
    if !m.compiled_fns.contains(&wrap) {
        return None;
    }
    let mut getters = m
        .analyses
        .iter()
        .flatten()
        .filter(|g| m.compiled_fns.contains(&g.fn_id))
        .filter_map(|g| inner(ctx, g, r.field, wrap).map(|plan| (g.fn_id, plan)));
    let (kid, (child, first)) = getters.next()?;
    if getters.next().is_some() {
        return None;
    }
    let (prefix, parent, capture) = (ctx.prefix, f.fn_id, r.capture);
    Some(format!("    do {{
        if (budget<=7u || vm->gc_stress || vm->frames_end-fp<=3 || vm->aot_depth+3u>IBEX_AOT_MAX_DEPTH) break;
        uint64_t obj=fp->this_val, arr, getter, result, item, test;
        if (!wl_closure(vm,fp->closure,{parent}u,{prefix}_fn_{parent}) ||
            !WL_TAG(obj,PTAG_OBJECT) || cage[(uint32_t)obj]!=CELL_OBJECT ||
            !rd_u32(cage+(uint32_t)obj+OFF_HDR_EXTRA) ||
            !inline_pic_get_own_props(cage,(uint32_t)obj,ics,&arr) ||
            ibex_aot_compact_get_by_id(vm,cage,obj,{atom}u,ics+1,&getter)!=2 ||
            !wl_closure(vm,getter,{kid}u,{prefix}_fn_{kid})) break;
        const FuncExecMeta *g=vm->funcs+{kid}u;
        size_t room=vm->reg_stack_end-(fp->regs+fp->num_regs);
        uint64_t cv=vr_capture(cage,fp->closure,{capture}u);
        if (room<g->num_regs || !wl_closure(vm,cv,{wrap}u,{prefix}_fn_{wrap}) ||
            vr_capture(cage,getter,{child}u)!=cv ||
            !vr_forward(vm,vm->funcs+{wrap}u,cv,arr,room-g->num_regs) ||
            !vr_relative(cage,arr,{first},&item) || !vr_is_array(vm,cage,g->ics+1) ||
            !inline_try_array_is_array(vm,cage,item,&test) ||
            !vr_relative(cage,arr,test==ETAG_TRUE?{present}:{missing},&result)) break;
        *out_ret=result==ETAG_UNDEFINED?ETAG_NULL:result;
        budget-=7u; SAVE_BUDGET(); return DISPATCH_OK;
    }} while (0);\n"))
}
