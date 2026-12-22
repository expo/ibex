//! @ref LLP 0037.000#89 — one guarded read for membership, a lazy method and indexing.
use crate::analyze::{DecodedOp::*, Start, analyze_function};
use crate::emit::EmitCtx;
use std::fmt::Write;

// The fast branch skips an initializer. Its contents are irrelevant as
// long as we can prove the forward edge from typeof to the second read.
fn cached_method(ctx: &EmitCtx<'_>, kid: u32) -> Option<(u8, u8, u32, u16)> {
    if !ctx.hints.compiled_fns.contains(&kid) {
        return None;
    }
    let f = analyze_function(ctx.view, kid).ok()?;
    if f.meta.num_params != 0
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || !f.handlers.is_empty()
        || !crate::emit::loop_fast::distinct_sites(&f)
    {
        return None;
    }
    let [
        LoadThis(receiver),
        GetById {
            dst: value,
            obj,
            atom,
            ic: first,
        },
        TypeOf { dst: tag, src },
        LoadStr { dst: name, sid },
        JStrictNeq { a, b, target },
    ] = f.insts.first_chunk::<5>()?.each_ref().map(|i| i.op)
    else {
        return None;
    };
    if receiver != obj
        || (src, a, b) != (value, tag, name)
        || [value, tag, name].contains(&receiver)
        || tag == name
        || target <= f.insts[4].pc
        || ctx.view.string_to_rust(sid)?.as_str() != "function"
    {
        return None;
    }
    let index = *f.pc_to_idx.get(&target)?;
    let [
        GetById {
            dst,
            obj: base,
            atom: other,
            ic: last,
        },
        Ret(r),
    ] = f.insts[index..]
        .first_chunk::<2>()?
        .each_ref()
        .map(|i| i.op)
    else {
        return None;
    };
    ((base, other, r) == (receiver, atom, dst)).then_some((first, last, sid, f.meta.num_regs))
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, index: usize) -> Option<()> {
    let f = ctx.fa;
    if f.start != Start::Entry
        || !f.needs_budget
        || ctx.frame_backed
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let ops = f.insts[index..].first_chunk::<5>()?;
    let [
        In { dst, key, obj },
        JFalse { cond, .. },
        CallProp0 {
            obj: receiver,
            atom,
            ic,
            dst: table,
        },
        GetByVal {
            dst: result,
            obj: map,
            key: field,
        },
        Ret(ret),
    ] = ops.each_ref().map(|i| i.op)
    else {
        return None;
    };
    if (dst, obj, table, result) != (cond, receiver, map, ret)
        || dst == obj
        || dst == field
        || table == field
    {
        return None;
    }
    let site = (f.fn_id, (ops[2].pc + ops[2].len - 1) as u32);
    let &(kid, hits) = ctx.feedback?.mono_calls.get(&site)?;
    if hits < ctx.regions?.min_site_hits {
        return None;
    }
    let (first, last, sid, slots) = cached_method(ctx, kid)?;
    let p = ctx.prefix;
    // The normal emitter decodes only In's operands here. GetByVal can
    // also use a capture that was never unpacked or has since moved.
    out.push_str(&crate::lazy_captures::decode(
        ctx.lazy,
        &ops[3..4],
        f.meta.num_regs,
    ));
    // Require the immediate prototype. A deeper chain might charge fuel
    // for the membership walk. The key is compared at runtime even if
    // another incoming edge bypasses the preceding literal load.
    writeln!(
        out,
        r#"
    /* guarded cached query */
    do {{
        if (vm->gc_stress || budget<=1u || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
            fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{slots}u ||
            (r{obj}&PTAG_MASK)!=PTAG_OBJECT || !vm->mod_strings[{atom}u] ||
            r{key}!=(PTAG_STRING|vm->mod_strings[{atom}u])) break;
        const uint8_t *o=cage+(uint32_t)r{obj};
        const PicEntry *m=ics[{ic}].entries;
        if (*o!=CELL_OBJECT || !m->shape_id || m->shape_id!=rd_u32(o+OFF_HDR_EXTRA) ||
            m->kind_epoch!=((vm->proto_epoch<<8)|PIC_PROTO_INLINE) ||
            !m->aux_u32 || m->aux_u32!=rd_u32(o+OFF_OBJ_PROTO)) break;
        uint32_t ptr=rd_u32(cage+m->aux_u32+OFF_OBJ_SLOTS+4u*m->slot);
        if (!ptr || (ptr&STAG_MASK) || cage[ptr]!=CELL_CLOSURE ||
            rd_u32(cage+ptr+OFF_CL_MOD_ID)!=vm->cur_module_id ||
            rd_u32(cage+ptr+OFF_HDR_EXTRA)!={kid}u) break;
        const FuncExecMeta *g=vm->funcs+{kid}u;
        if (!g->code || g->aot_fn!={p}_fn_{kid} || !vm->mod_strings[{sid}u]) break;
        const PicEntry *a=g->ics[{first}].entries,*b=g->ics[{last}].entries;
        if (a->shape_id!=m->shape_id || b->shape_id!=m->shape_id ||
            (uint8_t)a->kind_epoch!=PIC_OWN_INLINE || (uint8_t)b->kind_epoch!=PIC_OWN_INLINE ||
            a->slot!=b->slot || a->slot>=(rd_u32(o)>>16)) break;
        uint32_t data=rd_u32(o+OFF_OBJ_SLOTS+4u*a->slot);
        if (!data || (data&STAG_MASK) || cage[data]!=CELL_OBJECT) break;
        uint64_t args[2]={{PTAG_OBJECT|data,r{field}}},answer;
        if (!inline_try_reflect_get_fast(vm,cage,args,2,&answer)) break;
        --budget; SAVE_BUDGET(); *out_ret=answer; return DISPATCH_OK;
    }} while (0);"#
    )
    .unwrap();
    Some(())
}
