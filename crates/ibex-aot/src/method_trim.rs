//! Inline methods that trim a dense array's logical length by a sentinel.
//! @ref LLP 0004#settled-decisions-post-blind-panel — a put PIC proves the
//! length slot is writable, non-dictionary and outside the prototype chain.
use super::{EmitCtx, FuncAnalysis, guard_closure};
use crate::analyze::DecodedOp::*;
use crate::loop_opt_guard::global_value;
use std::fmt::Write;

pub(super) fn emit(ctx: &EmitCtx<'_>, f: &FuncAnalysis, dst: u8) -> Option<String> {
    if !f.handlers.is_empty()
        || f.meta.num_params != 0
        || f.insts.len() != 19
        || f.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
            != 0
    {
        return None;
    }
    let op = |i: usize| f.insts[i].op;
    let LoadThis(this) = op(0) else { return None };
    let GetById {
        obj,
        dst: array,
        ic: arr,
        ..
    } = op(1)
    else {
        return None;
    };
    let GetById {
        obj: o,
        dst: s,
        ic: sign,
        ..
    } = op(2)
    else {
        return None;
    };
    let GetGlobalById {
        dst: g, ic: mask, ..
    } = op(3)
    else {
        return None;
    };
    let BitAnd {
        dst: sentinel,
        a,
        b,
    } = op(4)
    else {
        return None;
    };
    let GetById {
        obj: l,
        dst: n,
        atom,
        ..
    } = op(6)
    else {
        return None;
    };
    let IncDec {
        old,
        dst: new,
        delta: -1,
    } = op(7)
    else {
        return None;
    };
    let PutById {
        obj: w,
        atom: field,
        val,
        ic: put,
    } = op(8)
    else {
        return None;
    };
    let GetById {
        obj: h,
        dst: m,
        atom: count,
        ..
    } = op(9)
    else {
        return None;
    };
    let LoadZero(z) = op(10) else { return None };
    let gt_flag = match (op(11), op(12)) {
        (Gt { dst: flag, a: u, b: v }, JFalse { cond, target })
            if (m, z) == (u, v) && cond == flag && target == f.insts[18].pc =>
        {
            Some(flag)
        }
        (JLess { a: u, b: v, target: body }, Jmp { target: exit } | Jmp32 { target: exit })
            if (z, m) == (u, v) && body == f.insts[13].pc && exit == f.insts[18].pc =>
        {
            None
        }
        _ => return None,
    };
    let GetById {
        obj: t,
        dst: i,
        atom: key,
        ..
    } = op(13)
    else {
        return None;
    };
    let AddI8N {
        src,
        dst: at,
        imm: -1,
    } = op(14)
    else {
        return None;
    };
    let GetByVal {
        obj: data,
        key: index,
        dst: value,
    } = op(15)
    else {
        return None;
    };
    let Eq {
        dst: eq,
        a: x,
        b: y,
    } = op(16)
    else {
        return None;
    };
    if [obj, o, l, w, h, t].iter().any(|&r| r != this)
        || [field, count, key].iter().any(|&k| k != atom)
        || (s, g) != (a, b)
        || (n, new) != (old, val)
        || i != src
        || (array, at) != (data, index)
        || (value, sentinel) != (x, y)
        || !matches!(op(5),Jmp{target}|Jmp32{target} if target==f.insts[9].pc)
        || !matches!(op(17),JTrue{cond,target} if cond==eq && target==f.insts[6].pc)
        || !matches!(op(18), RetUndef)
    {
        return None;
    }
    if this == array
        || s == g
        || m == z
        || [s, g, sentinel].iter().any(|&r| [this, array].contains(&r))
        || gt_flag.is_some_and(|flag| [this, array, sentinel].contains(&flag))
        || [n, new, m, z, i, at, value, eq]
            .iter()
            .any(|&r| [this, array, sentinel].contains(&r))
    {
        return None;
    }
    let id = f.fn_id;
    let regs = f.meta.num_regs;
    let mut out = format!(
        "      do {{ /* trim sentinel suffix */
        if (budget<=1u || vm->gc_stress || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
            fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{regs} ||
            (_cp_ov&PTAG_MASK)!=PTAG_OBJECT || (uint32_t)_cp_ov==vm->global_obj) break;\n"
    );
    guard_closure(&mut out, "_cp_cv", ctx.prefix, id);
    writeln!(out,"        const Pic4 *_ic=vm->funcs[{id}].ics;
        uint8_t *_obj=cage+(uint32_t)_cp_ov;
        uint64_t _h; memcpy(&_h,_obj,8);
        const PicEntry *_e=_ic[{put}].entries;
        if (((uint32_t)_h&(255u|FLAG_FROZEN|FLAG_OBJ_NON_CONFIG))!=CELL_OBJECT ||
            !_e->shape_id || (uint32_t)(_h>>32)!=_e->shape_id || (_e->kind_epoch&255u)!=PIC_OWN_INLINE ||
            _e->slot>=(uint16_t)(_h>>16)) break;
        uint8_t *_slot=_obj+OFF_OBJ_SLOTS+4u*_e->slot;
        uint32_t _sv; memcpy(&_sv,_slot,4);
        uint64_t _arr,_sign;
        if ((_sv&STAG_MASK)!=STAG_SMI || (int32_t)_sv<0 ||
            !inline_pic_get_own_props(cage,(uint32_t)_cp_ov,&_ic[{arr}],&_arr) ||
            !inline_pic_get_own_props(cage,(uint32_t)_cp_ov,&_ic[{sign}],&_sign) ||
            (_arr&PTAG_MASK)!=PTAG_OBJECT || _sign>=FIRST_TAG_BITS) break;").ok()?;
    global_value(&mut out, "_mask", mask, "_ic");
    writeln!(
        out,
        "        if (_mask>=FIRST_TAG_BITS) break;
        double _end=(double)(js_to_i32(u64_to_f64(_sign)) & js_to_i32(u64_to_f64(_mask)));
        const uint8_t *_ar=cage+(uint32_t)_arr;
        uint32_t _n=_sv>>3, _data,_len,_left=budget-1;
        memcpy(&_h,_ar,8); memcpy(&_data,_ar+12,4);
        if ((uint32_t)_h!=CELL_ARRAY || _n>(_h>>32) || !_data) break;
        memcpy(&_len,cage+_data+8,4); if (_n>_len) break;
        while (_n && _left) {{
            double _v; memcpy(&_v,cage+_data+16+8u*(_n-1),8);
            if (_v!=_end) break;
            --_left; --_n;
        }}
        if (!_left) break;
        _sv=(_n<<3)|STAG_SMI; memcpy(_slot,&_sv,4);
        budget=_left; r{dst}=ETAG_UNDEFINED; _wrapped=1;
      }} while (0);"
    )
    .ok()?;
    Some(out)
}
