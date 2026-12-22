//! @ref LLP 0037.000#64 — keep an unaliased snapshot across arbitrary guest calls.
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use std::fmt::Write;
mod reject;

struct Traversal {
    captures: Vec<u8>,
    array: u8,
    index: u8,
    fast: u8,
    iter: u8,
    next: u8,
    done: u8,
    base: u8,
    dst: u8,
    call: usize,
    post: usize,
    header: usize,
}

// Match the indexed arm of a literal for-of. A failed proof starts at ordinary
// entry. Once committed the indexed arm cannot switch to the iterator arm.
fn plan(f: &FuncAnalysis) -> Option<Traversal> {
    if f.meta.num_params != 4
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
    {
        return None;
    }
    let [handler] = f.handlers.as_slice() else {
        return None;
    };
    let mut insts = f.insts.iter();
    let GetUpvals {
        dst: first,
        start,
        count,
    } = insts.next()?.op
    else {
        return None;
    };
    let NewArray { dst: array, cap } = insts.next()?.op else {
        return None;
    };
    if !(2..=16).contains(&count) || cap != u16::from(count) {
        return None;
    }
    let mut captures = Vec::new();
    let mut index = None;
    let mut tmp = None;
    let mut take = || {
        let mut inst = insts.next()?;
        if let LoadZero(r) = inst.op {
            if index.replace(r).is_some() {
                return None;
            }
            inst = insts.next()?;
        }
        Some(inst)
    };
    for _ in 0..count {
        let GetByIdx { dst, obj, idx: 0 } = take()?.op else {
            return None;
        };
        let slot = obj.checked_sub(first)?;
        if slot >= count || tmp.replace(dst).is_some_and(|t| t != dst) {
            return None;
        }
        captures.push(start.checked_add(slot)?);
        if !matches!(take()?.op, ArrayPush { arr, val } if arr == array && val == dst) {
            return None;
        }
    }
    let CallBuiltin {
        dst: fast,
        bid: 408,
        base: src,
        argc: 1,
    } = take()?.op
    else {
        return None;
    };
    if src != array || fast != tmp? || !matches!(take()?.op, JFalse { cond, .. } if cond == fast) {
        return None;
    }
    let LoadUndef(iter) = take()?.op else {
        return None;
    };
    let LoadUndef(next) = take()?.op else {
        return None;
    };
    let LoadTrue(done) = take()?.op else {
        return None;
    };
    let jmp = take()?;
    let Jmp { target: header } = jmp.op else {
        return None;
    };
    let index = index?;
    if header <= jmp.pc {
        return None;
    }
    let at = |pc: usize| f.insts.get(*f.pc_to_idx.get(&pc)?);
    let mut body = f.insts.get(*f.pc_to_idx.get(&header)?..)?.iter();
    let GetLength { dst: len, obj } = body.next()?.op else {
        return None;
    };
    let JLeN { a, b, target: exit } = body.next()?.op else {
        return None;
    };
    let GetByVal {
        dst: base,
        obj: list,
        key,
    } = body.next()?.op
    else {
        return None;
    };
    if obj != array
        || a != len
        || b != index
        || list != array
        || key != index
        || !matches!(at(exit)?.op, RetUndef)
        || !matches!(body.next()?.op, AddI8N { dst, src, imm: 1 } if dst == index && src == index)
    {
        return None;
    }
    let Mov { dst: local, src } = body.next()?.op else {
        return None;
    };
    if src != base
        || len != base.checked_add(1)?
        || !matches!(body.next()?.op, LoadUndef(r) if r == len)
    {
        return None;
    }
    for arg in 0..4 {
        let slot = base.checked_add(2 + arg)?;
        if !matches!(body.next()?.op, Mov { dst, src } if dst == slot && src == arg) {
            return None;
        }
    }
    let invoke = body.next()?;
    let call = invoke.pc;
    let Call {
        dst,
        base: cv,
        argc: 4,
    } = invoke.op
    else {
        return None;
    };
    let test = body.next()?;
    let post = test.pc;
    let JStrictEq { a, b, target: back } = test.op else {
        return None;
    };
    let Mov { dst: result, src } = body.next()?.op else {
        return None;
    };
    let jump = body.next()?;
    let Jmp { target: close } = jump.op else {
        return None;
    };
    if cv != base
        || a != dst
        || b != len
        || src != dst
        || back <= post
        || close <= jump.pc
        || exit <= header
        || !matches!(at(back)?.op, JTrue { cond, target } if cond == fast && target == header)
    {
        return None;
    }
    let JTrue { cond, target: ret } = at(close)?.op else {
        return None;
    };
    if cond != done || ret <= close || !matches!(at(ret)?.op, Ret(r) if r == result) {
        return None;
    }
    // Route exceptions through the original handler, including entry fuel.
    let catch = handler.handler_pc as usize;
    let JTrue { cond, target } = at(catch)?.op else {
        return None;
    };
    if !(handler.try_start..handler.try_end).contains(&(call as u32))
        || cond != done
        || handler.exc_reg == u16::from(done)
        || target <= catch
        || !matches!(at(target)?.op, Throw(r) if u16::from(r) == handler.exc_reg)
    {
        return None;
    }
    let mut used = [false; 256];
    for r in (0..4)
        .chain(first..=first.checked_add(count - 1)?)
        .chain(base..=base.checked_add(5)?)
        .chain([array, index, fast, iter, next, done, local, dst, result])
    {
        if std::mem::replace(&mut used[r as usize], true) {
            return None;
        }
    }
    Some(Traversal {
        captures,
        array,
        index,
        fast,
        iter,
        next,
        done,
        base,
        dst,
        call,
        post,
        header,
    })
}
pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &crate::emit::EmitCtx<'_>,
    module: Option<&crate::PreparedModule<'_>>,
) {
    if ctx.fa.start != Start::Entry || !ctx.fa.has_loops || ctx.frame_backed {
        return;
    }
    let Some(module) = module else { return };
    let Some(f) = module.analyses[ctx.fa.fn_id as usize].as_ref() else {
        return;
    };
    let Some(Traversal {
        captures,
        array,
        index,
        fast,
        iter,
        next,
        done,
        base,
        dst,
        call,
        post,
        header,
    }) = plan(f)
    else {
        return;
    };
    helpers.push_str(include_str!("effects.c"));
    let (reject, backedge) = reject::generate(helpers, module);
    let prefix = ctx.prefix;
    let count = captures.len();
    let slots = captures
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let len = post - call;
    let this = base + 1;
    let _ = writeln!(
        out,
        r#"
    /* callback traversal */
    do {{
        if (vm->gc_stress || vm->fast_array_valid_epoch != vm->proto_epoch || fp + 1 >= vm->frames_end) break;
        static const uint8_t slots[] = {{ {slots} }};
        uint64_t callbacks[{count}], snapshot;
        IbexAotRegFn entries[{count}];
        if (!ibex_collect_callbacks(vm, fp, {prefix}_reg_fns, slots, {count}u, callbacks, entries)) break;
        CallFrame values = {{ .regs = callbacks, .argc = {count}u }};
        if (!ibex_try_new_rest_array_fast(vm, cage, &values, 0u, &snapshot)) break;
        uint64_t *roots = fp->regs;
        roots[0] = r0; roots[1] = r1; roots[2] = r2; roots[3] = r3;
        roots[{array}] = snapshot;
        for (uint32_t i = 0; i < {count}u; ++i) {{
            /* Only the parent can access this packed array. Reload after every possible GC. */
            const uint8_t *heap = vm->cage_base;
            uint32_t store = rd_u32(heap + (uint32_t)roots[{array}] + OFF_ARR_STORAGE);
            uint64_t cv = PTAG_OBJECT | rd_u32(heap + store + OFF_SVA_SLOTS + 4u*i);
            {reject}
            CallFrame *child = fp + 1;
            child->dst_reg = {dst}u; child->call_len = {len}u; child->argc = 4u;
            child->saved_ip = fm->code + {post}u; child->saved_regs = roots; child->saved_ics = fm->ics;
            SAVE_BUDGET();
            AotRes ar = entries[i](vm, fp, cv, ETAG_UNDEFINED, roots[0], roots[1], roots[2], roots[3]);
            vm->aot_depth--;
            if (ar.status != DISPATCH_BUDGET) vm->fp = fp;
            if (__builtin_expect(ar.status != DISPATCH_OK, 0)) {{
                roots[{iter}] = roots[{next}] = roots[{this}] = ETAG_UNDEFINED;
                roots[{fast}] = roots[{done}] = ETAG_TRUE;
                roots[{index}] = f64_to_u64((double)(i + 1u));
                AOT_EXIT((int32_t)ar.status, {call}u);
            }}
            RELOAD_BUDGET();
            if (ar.value != ETAG_UNDEFINED) {{ *out_ret = ar.value; return DISPATCH_OK; }}
            {backedge}
            if (__builtin_expect(!budget || !--budget, 0)) {{
                vm->fp = fp; vm->cur_ip = fm->code + {header}u;
                budget = ibex_slow_budget(vm);
                if (!budget) {{
                    roots[{iter}] = roots[{next}] = ETAG_UNDEFINED;
                    roots[{fast}] = roots[{done}] = ETAG_TRUE;
                    roots[{index}] = f64_to_u64((double)(i + 1u));
                    vm->paused_regs = roots; vm->paused_ics = fm->ics;
                    SAVE_BUDGET(); return DISPATCH_BUDGET;
                }}
            }}
        }}
        SAVE_BUDGET(); *out_ret = ETAG_UNDEFINED; return DISPATCH_OK;
    }} while (0);"#
    );
}
