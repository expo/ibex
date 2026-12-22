//! @ref LLP 0037.000#75 — a fresh empty argument can vanish when a
//! checked data-only return never reads it. Both guest calls retry together.
use crate::analyze::{DecodedOp, DecodedOp::*, FuncAnalysis, Inst, RegSet};
use crate::emit::EmitCtx;
use std::fmt::Write;

fn ops<const N: usize>(f: &FuncAnalysis, at: usize) -> Option<[DecodedOp; N]> {
    Some(
        f.insts
            .get(at..)?
            .first_chunk::<N>()?
            .each_ref()
            .map(|i| i.op),
    )
}

fn child<'a>(
    ctx: &EmitCtx<'_>,
    module: &'a crate::PreparedModule<'_>,
    call: &Inst,
    argc: u8,
) -> Option<&'a FuncAnalysis> {
    let id = ctx.feedback?.mono_callee(ctx.fa.fn_id, call.pc, call.len)?;
    let f = module.analyses.get(id as usize)?.as_ref()?;
    (module.compiled_fns.contains(&id)
        && f.meta.num_params == u16::from(argc)
        && f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            == 0
        && crate::emit::loop_fast::distinct_sites(f))
    .then_some(f)
}

// Follow the producer through Object.create(null) to its zero-length return.
// A capture read used only on the long path can still observe a getter.
fn producer(f: &FuncAnalysis, base: u8) -> Option<String> {
    let mut s = String::new();
    let mut scratch = RegSet::EMPTY;
    let mut i = 0;
    if let Some(
        [
            GetUpval { dst, idx },
            GetByIdx {
                dst: read,
                obj,
                idx: slot,
            },
        ],
    ) = ops(f, 0)
    {
        if obj != dst {
            return None;
        }
        scratch.insert(dst);
        scratch.insert(read);
        writeln!(s,"        uint64_t capture=unpack_sv(cage,rd_u32(cage+(uint32_t)make+OFF_CL_UPVALS+4u*{idx}u)), unused;
        if ((capture & PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)capture]!=CELL_ARRAY ||
            !ibex_aot_compact_get_by_val(vm,cage,capture,f64_to_u64((double){slot}u),&unused)) break;").ok()?;
        i = 2;
    }
    let [
        GetGlobalById {
            dst: global, ic: g, ..
        },
        LoadNull(nil),
        CallProp1 {
            dst: fresh,
            obj,
            a0,
            atom,
            ic,
        },
        GetById {
            dst: list,
            obj: arg,
            atom: field,
            ic: site,
        },
        GetLength {
            dst: len,
            obj: input,
        },
        JStrictNeqI8 { a, imm: 0, .. },
        Ret(ret),
    ] = ops(f, i)?
    else {
        return None;
    };
    if global == nil
        || (obj, a0) != (global, nil)
        || ret != fresh
        || input != list
        || a != len
        || [list, len].contains(&fresh)
        || [global, nil, fresh].contains(&arg)
        || scratch.contains(arg)
        || u16::from(arg) >= f.meta.num_params
    {
        return None;
    }
    let source = base.checked_add(2)?.checked_add(arg)?;
    writeln!(s,"        const PicEntry *binding=&maker->ics[{g}].entries[0];
        const uint8_t *global=cage+vm->global_obj;
        uint32_t shape=rd_u32(global+OFF_HDR_EXTRA), cap=rd_u32(global)>>16;
        if (*global!=CELL_OBJECT || !shape || binding->shape_id!=shape) break;
        uint32_t kind=binding->kind_epoch&255u, slot=binding->slot;
        if (kind==PIC_OWN_OVERFLOW && binding->aux_u32==cap) slot+=cap;
        else if (kind!=PIC_OWN_INLINE || slot>=cap) break;
        uint64_t owner, method, list;
        if (!inline_read_own_slot(cage,global,cap,slot,&owner) ||
            !aot_get_callee(vm,cage,owner,{atom}u,&maker->ics[{ic}],&method) ||
            (method&PTAG_MASK)!=PTAG_OBJECT) break;
        const uint8_t *native=cage+(uint32_t)method;
        if ((rd_u32(native)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
            rd_u32(native+OFF_HDR_EXTRA)!=BID_OBJECT_CREATE || rd_u32(native+OFF_NF_BOUND_CAP)) break;
        if ((r{source}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{source}]!=CELL_OBJECT ||
            ibex_aot_compact_get_by_id(vm,cage,r{source},{field}u,&maker->ics[{site}],&list)!=1 ||
            (list&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)list]!=CELL_ARRAY ||
            rd_u32(cage+(uint32_t)list+OFF_HDR_EXTRA)) break;").ok()?;
    Some(s)
}

// The optional typeof and null check takes its true edge on an ordinary
// object. Keep LoadStr's allocation failure observable on a cold string.
fn object_guard(ctx: &EmitCtx<'_>, f: &FuncAnalysis) -> Option<(usize, Option<u8>, String)> {
    if matches!(f.insts.first()?.op, GetById { .. }) {
        return Some((0, None, String::new()));
    }
    // @ref LLP 0037.000#222 — a fused typeof branch has no string to allocate.
    if let [
        JTypeOf {
            src,
            tag,
            target: other,
        },
        LoadNull(nil),
        JStrictNeq { a, b, target },
    ] = ops(f, 0)?
    {
        use ibex_bc::spec::{TYPEOF_TAG_NEGATE, TYPEOF_TAG_OBJECT};
        let next = *f.pc_to_idx.get(&target)?;
        return (tag == (TYPEOF_TAG_NEGATE | TYPEOF_TAG_OBJECT)
            && (a, b) == (src, nil)
            && u16::from(nil) >= f.meta.num_params
            && other > f.insts[2].pc
            && next > 2)
            .then(|| (next, Some(src), String::new()));
    }
    let [
        TypeOf { dst: ty, src },
        LoadStr { dst: text, sid },
        Eq { dst: cond, a, b } | StrictEq { dst: cond, a, b },
        JFalse { cond: c, .. },
        LoadNull(nil),
        StrictNeq {
            dst: ok,
            a: lhs,
            b: rhs,
        },
        JTrue { cond: test, target },
    ] = ops(f, 0)?
    else {
        return None;
    };
    if ty == text
        || (a, b) != (ty, text)
        || c != cond
        || (lhs, rhs) != (src, nil)
        || test != ok
        || ctx.view.string_to_rust(sid).as_deref() != Some("object")
        || [ty, text, cond, nil, ok]
            .iter()
            .any(|&r| u16::from(r) < f.meta.num_params)
    {
        return None;
    }
    let next = *f.pc_to_idx.get(&target)?;
    (next > 6).then(|| {
        (
            next,
            Some(src),
            format!("        if (!vm->mod_strings[{sid}u]) break;\n"),
        )
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Input {
    Reg(u8),
    Fresh,
    Undefined,
}

// Both input operands must come from real caller registers. A use of
// the virtual argument, including as the property key owner, declines.
fn consumer(ctx: &EmitCtx<'_>, f: &FuncAnalysis, args: &[Input]) -> Option<String> {
    let (i, guard, mut s) = object_guard(ctx, f)?;
    let [
        GetById {
            dst: key,
            obj: meta,
            atom,
            ic,
        },
        GetByVal { dst, obj, key: k },
    ] = ops(f, i)?
    else {
        return None;
    };
    if key != k || key == obj || guard.is_some_and(|r| r != obj) {
        return None;
    }
    let Input::Reg(source) = *args.get(usize::from(obj))? else {
        return None;
    };
    let Input::Reg(owner) = *args.get(usize::from(meta))? else {
        return None;
    };
    // Function.prototype can be an ordinary object cell but has callable typeof.
    if guard.is_some() {
        writeln!(s, "        if ((r{source}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{source}]!=CELL_OBJECT || (uint32_t)r{source}==vm->function_proto) break;").ok()?;
    }
    writeln!(
        s,
        "        uint64_t lookup[2]={{r{source},ETAG_UNDEFINED}}, value;
        if ((r{owner}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{owner}]!=CELL_OBJECT ||
            ibex_aot_compact_get_by_id(vm,cage,r{owner},{atom}u,&reader->ics[{ic}],&lookup[1])!=1 ||
            !inline_try_reflect_get_fast(vm,cage,lookup,2,&value)) break;"
    )
    .ok()?;
    match f.insts.get(i + 2)?.op {
        Ret(reg) if reg == dst => {}
        JTypeOf { src, tag, target }
            if src == dst
                && target > f.insts[i + 2].pc
                && f.insts[*f.pc_to_idx.get(&target)?].op == Ret(dst) =>
        {
            writeln!(
                s,
                "        if (!inline_typeof_matches(vm,cage,value,{tag}u)) break;"
            )
            .ok()?;
        }
        _ => return None,
    }
    Some(s)
}

pub(crate) fn emit(
    out: &mut String,
    _helpers: &mut String,
    ctx: &EmitCtx<'_>,
    module: &crate::PreparedModule<'_>,
    index: usize,
) -> Option<usize> {
    let f = ctx.fa;
    if ctx.frame_backed || !f.needs_budget || ctx.feedback.is_none() {
        return None;
    }
    let start = &f.insts[index];
    let Call { dst, base, argc } = start.op else {
        return None;
    };
    let make = child(ctx, module, start, argc)?;
    let first = producer(make, base)?;
    let mut regs: [Input; 256] = std::array::from_fn(|i| Input::Reg(i as u8));
    let mut modified = RegSet::EMPTY;
    modified.insert(dst);
    regs[dst as usize] = Input::Fresh;
    let mut j = index + 1;
    while let Some(inst) = f.insts.get(j) {
        let (dst, src) = match inst.op {
            Mov { dst, src } => (dst, regs[src as usize]),
            LoadUndef(dst) => (dst, Input::Undefined),
            _ => break,
        };
        regs[dst as usize] = src;
        modified.insert(dst);
        j += 1;
    }
    let second = f.insts.get(j)?;
    let Call {
        dst: result,
        base: window,
        argc: n,
    } = second.op
    else {
        return None;
    };
    let Input::Reg(read) = regs[window as usize] else {
        return None;
    };
    let lo = usize::from(window) + 2;
    let args = regs.get(lo..lo + usize::from(n))?;
    let end = j + 1;
    let pc = f.insts.get(end)?.pc;
    modified.remove(result);
    if !args.contains(&Input::Fresh)
        || !modified.intersect(f.live_in[end]).is_empty()
        || f.insts[index + 1..end]
            .iter()
            .any(|inst| f.cfg_label_pcs.contains(&inst.pc))
    {
        return None;
    }
    let use_site = child(ctx, module, second, n)?;
    let last = consumer(ctx, use_site, args)?;
    let slots = make
        .meta
        .num_regs
        .max(use_site.meta.num_regs)
        .max(u16::from(argc.max(n)));
    let (producer_id, consumer_id) = (make.fn_id, use_site.fn_id);
    let prefix = ctx.prefix;
    writeln!(
        out,
        "    do {{ /* empty argument pair */
        if (budget<=2u || vm->gc_stress || !vm->null_proto_shape_id ||
            (uint64_t)vm->nursery_ptr+32u>vm->nursery_end ||
            vm->aot_depth>=IBEX_AOT_MAX_DEPTH || fp+1>=vm->frames_end ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<{slots}u) break;
        uint64_t make=r{base}, use_fn=r{read};
        const FuncExecMeta *maker=&vm->funcs[{producer_id}u], *reader=&vm->funcs[{consumer_id}u];"
    )
    .ok()?;
    for (cv, meta, id) in [
        ("make", "maker", producer_id),
        ("use_fn", "reader", consumer_id),
    ] {
        writeln!(
            out,
            "        if (({cv}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t){cv}]!=CELL_CLOSURE ||
            rd_u32(cage+(uint32_t){cv}+OFF_HDR_EXTRA)!={id}u ||
            rd_u32(cage+(uint32_t){cv}+OFF_CL_MOD_ID)!=vm->cur_module_id ||
            !{meta}->code || {meta}->aot_fn!={prefix}_fn_{id}) break;"
        )
        .ok()?;
    }
    out.push_str(&first);
    out.push_str(&last);
    ctx.reset_after_region(out);
    writeln!(
        out,
        "        budget-=2u; r{result}=value; goto literal_end_{pc};
    }} while (0);"
    )
    .ok()?;
    Some(end)
}
