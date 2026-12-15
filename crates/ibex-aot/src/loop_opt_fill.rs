//! Descending fills of existing dense doubles. The normal header performs
//! the final comparison and any budget exit, including its temporary writes.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact fuel and guarded dense stores
use crate::analyze::{DecodedOp::*, Inst};
use crate::emit::EmitCtx;
use crate::loop_opt_affine::emit_array_guard;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let code = &ctx.fa.insts;
    let [
        Inst {
            op:
                IncDec {
                    dst: t,
                    old: n,
                    delta: -1,
                },
            ..
        },
        Inst {
            op: Mov { dst, src },
            ..
        },
        Inst {
            op: LoadZero(z), ..
        },
        Inst {
            op: Ge { dst: flag, a, b },
            ..
        },
        Inst {
            op: JTrue { cond, target },
            ..
        },
        ..,
    ] = code[top..]
    else {
        return;
    };
    if dst != n
        || src != t
        || a != t
        || b != z
        || flag != cond
        || t == z
        || n == z
        || n == flag
        || target >= code[top].pc
    {
        return;
    }
    let Some(&start) = ctx.fa.pc_to_idx.get(&target) else {
        return;
    };
    let Some((store, prefix)) = code[start..top].split_last() else {
        return;
    };
    let PutByVal { obj, key, val } = store.op else {
        return;
    };
    let changed = [n, t, z, flag];
    if key != n || changed.contains(&obj) || val == obj || val == n {
        return;
    }
    let literal = match prefix {
        [] if !changed.contains(&val) => None,
        [
            Inst {
                op: LoadZero(r), ..
            },
        ] if *r == val => Some(0),
        [
            Inst {
                op: LoadI8 { dst, imm },
                ..
            },
        ] if *dst == val => Some(i32::from(*imm)),
        [
            Inst {
                op: LoadI32 { dst, imm },
                ..
            },
        ] if *dst == val => Some(*imm),
        _ => return,
    };
    let _ = writeln!(
        out,
        "    do {{ /* descending dense fill */
        if (budget <= 1u || r{n} >= FIRST_TAG_BITS) break;
        double _end = u64_to_f64(r{n});"
    );
    emit_array_guard(out, obj, false);
    let _ = writeln!(
        out,
        "        if (!(_end >= 1.0 && _end <= _len{obj} && trunc(_end) == _end)) break;
        uint32_t _hi = (uint32_t)_end;
        uint32_t _count = _hi < budget ? _hi : budget - 1u;
        uint32_t _lo = _hi - _count;"
    );
    if let Some(value) = literal {
        let _ = writeln!(out, "        r{val} = f64_to_u64((double)({value}));");
    } else {
        let _ = writeln!(out, "        if (r{val} >= FIRST_TAG_BITS) break;");
    }
    // With no calls or getters, every destination is distinct and the
    // fill order within this chunk is unobservable. Clang can vectorize it.
    let _ = writeln!(
        out,
        "        uint64_t _bits = f64_to_u64(u64_to_f64(r{val}));
        for (uint32_t _k = _lo; _k < _hi; ++_k)
            memcpy(_data{obj} + (size_t)_k * 8u, &_bits, 8);
        r{n} = f64_to_u64((double)_lo);
        budget -= _count;
    }} while (0);"
    );
}

// A forward copy to an equal or lower offset is memmove even when both
// receivers alias. Require dense doubles so no hole or barrier is skipped.
pub(crate) fn emit_copy(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let Some(code) = ctx.fa.insts.get(top..top + 8) else {
        return;
    };
    let GetById {
        obj,
        ic,
        atom,
        dst: limit,
    } = code[0].op
    else {
        return;
    };
    let JLess {
        a: index,
        b,
        target,
    } = code[1].op
    else {
        return;
    };
    let Sub {
        dst: key,
        a,
        b: offset,
    } = code[3].op
    else {
        return;
    };
    let GetByVal {
        obj: src,
        key: i,
        dst: value,
    } = code[4].op
    else {
        return;
    };
    if b != limit
        || a != index
        || i != index
        || target != code[3].pc
        || key == value
        || !matches!(code[2].op, Jmp { .. } | Jmp32 { .. })
        || !matches!(code[6].op,IncDec{dst,old,delta:1} if dst==index&&old==index)
        || !matches!(code[7].op,Jmp{target}|Jmp32{target} if target==code[0].pc)
    {
        return;
    }
    let PutByVal {
        obj: dst,
        key: k,
        val,
    } = code[5].op
    else {
        return;
    };
    if offset == index
        || val != value
        || k != key
        || [limit, key, value].iter().any(|&r| {
            [src, dst, obj, index, offset].contains(&r) || ctx.fa.live_in[top].contains(r)
        })
    {
        return;
    }
    let _=writeln!(out,"    do {{ /* forward dense copy */
        uint64_t _limit;
        if (budget<=1u || r{index}>=FIRST_TAG_BITS || r{offset}>=FIRST_TAG_BITS ||
            (r{obj}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{obj}]!=CELL_OBJECT ||
            !ibex_aot_get_callee(vm,cage,r{obj},{atom}u,&ics[{ic}],&_limit) || _limit>=FIRST_TAG_BITS) break;");
    emit_array_guard(out, src, false);
    if src != dst {
        emit_array_guard(out, dst, false);
    }
    let _=writeln!(out,"        double _at=u64_to_f64(r{index}), _end=u64_to_f64(_limit), _shift=u64_to_f64(r{offset});
        if (!(_shift>=0 && _shift<=_at && _at<_end && _end<=_len{src} && _end-_shift<=_len{dst}
            && trunc(_at)==_at && trunc(_end)==_end && trunc(_shift)==_shift)) break;
        uint32_t _count=(uint32_t)(_end-_at);
        if (_count>=budget) _count=budget-1;
        memmove(_data{dst}+(size_t)(_at-_shift)*8u,_data{src}+(size_t)_at*8u,(size_t)_count*8u);
        r{index}=f64_to_u64(_at+_count); budget-=_count;
    }} while (0);");
}
