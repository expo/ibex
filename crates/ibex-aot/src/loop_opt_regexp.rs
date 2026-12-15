//! Counted loops calling one native method on a dense stream of strings.
//! @ref LLP 0004#settled-decisions-post-blind-panel — consume only confirmed effect hits
use crate::analyze::{DecodedOp::*, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::loop_opt_affine::{emit_array_guard, emit_array_guard_for};
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if !ctx.compact_calls || !ctx.fa.handlers.is_empty() {
        return;
    }
    let code = &ctx.fa.insts[top..];
    if code.len() < 8 {
        return;
    }
    let (limit, n) = match code[0].op {
        LoadI8 { dst, imm } => (dst, i32::from(imm)),
        LoadI32 { dst, imm } => (dst, imm),
        _ => return,
    };
    let JLess {
        a: index,
        b,
        target,
    } = code[1].op
    else {
        return;
    };
    if n < 4
        || index == limit
        || b != limit
        || code[3].pc != target
        || !matches!(code[2].op, Jmp { .. } | Jmp32 { .. })
    {
        return;
    }
    // A captured array may itself reside in a one-element box. Only
    // fold a dense own element immediately feeding the indexed load.
    let indirect = (3..=4).find_map(|p| {
        if let GetByIdx { dst, obj, idx: 0 } = code[p].op
            && matches!(code[p+1].op,GetByVal{obj:base,..} if base==dst)
        {
            Some((p, dst, obj))
        } else {
            None
        }
    });
    let extra = usize::from(indirect.is_some());
    if code.len() < 8 + extra {
        return;
    }
    let op = |p: usize| code[p + usize::from(indirect.is_some_and(|(at, _, _)| at <= p))].op;
    let mut replacement = String::from("0u");
    let (obj, rx, call, method, guard) = match (op(3), op(4), op(5)) {
        (
            GetById {
                dst: f,
                obj: rx,
                ic,
                ..
            },
            GetByVal { obj, key, dst: x },
            CallThis1 {
                callee, this_r, a0, ..
            },
        ) if key == index && callee == f && this_r == rx && a0 == x && f != x => (
            obj,
            rx,
            5,
            "BID_REGEXP_EXEC",
            format!("inline_pic_get_obj(vm,cage,r{rx},&ics[{ic}],&_fn)"),
        ),
        (
            GetByVal { obj, key, dst: x },
            GetById {
                dst: f,
                obj: recv,
                ic,
                ..
            },
            LoadStr { dst: y, sid },
        ) if key == index && recv == x && x != f && f != y && x != y && code.len() >= 9 + extra => {
            let CallThis2 {
                callee,
                this_r,
                a0: rx,
                a1,
                ..
            } = op(6)
            else {
                return;
            };
            if callee != f || this_r != x || a1 != y {
                return;
            }
            replacement = format!("vm->mod_strings[{sid}]");
            (
                obj,
                rx,
                6,
                "BID_STRING_REPLACE",
                format!(
                    "vm->mod_strings[{sid}] && inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_STRING,&ics[{ic}],&_fn)"
                ),
            )
        }
        (
            GetByVal { obj, key, dst: x },
            GetById {
                dst: f,
                obj: recv,
                ic,
                ..
            },
            CallThis1 {
                callee,
                this_r,
                a0: rx,
                ..
            },
        ) if key == index && recv == x && x != f && callee == f && this_r == x => (
            obj,
            rx,
            5,
            "BID_STRING_SPLIT",
            format!("inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_STRING,&ics[{ic}],&_fn)"),
        ),
        _ => return,
    };
    let call = call + extra;
    if !matches!(code[call+1].op,IncDec{dst,old,delta:1} if dst==index && old==index)
        || !matches!(code[call+2].op,Jmp{target}|Jmp32{target} if target==code[0].pc)
    {
        return;
    }
    // No loop-carried register other than the index can be changed.
    let mut defs = RegSet::EMPTY;
    for i in &code[..=call] {
        defs.union_with(op_use_def(i.op, ctx.fa.meta.num_regs).1);
    }
    let source = indirect.map_or(obj, |(_, _, source)| source);
    if let Some((pos, tmp, _)) = indirect
        && (tmp != obj
            || tmp == rx
            || tmp == index
            || (pos == 4 && matches!(code[3].op,GetById{dst,..} if dst==tmp)))
    {
        return;
    }
    if [index, rx, source].iter().any(|r| defs.contains(*r))
        || !defs.intersect(ctx.fa.live_in[top]).is_empty()
    {
        return;
    }
    let _=writeln!(out,"    do {{ /* cached regexp stream */
        if (budget <= 1u || vm->gc_stress || vm->fuel_remaining_u64 != UINT64_MAX || r{index} >= FIRST_TAG_BITS) break;
        double _at = u64_to_f64(r{index});
        if (!(_at >= 0.0 && _at < {n}.0 && trunc(_at) == _at)) break;
        uint64_t _fn;
        if (!({guard}) || (_fn & PTAG_MASK) != PTAG_OBJECT) break;
        uint64_t _h; memcpy(&_h,cage+(uint32_t)_fn,8);
        if ((uint8_t)_h != CELL_NATIVE_FN || (uint32_t)(_h >> 32) != {method}) break;");
    if indirect.is_some() {
        emit_array_guard(out, source, true);
        let _ = writeln!(
            out,
            "        if (!_kind{source} || !_len{source}) break;
        uint32_t _box; memcpy(&_box,_data{source},4);
        if ((_box & STAG_MASK)!=STAG_OBJECT) break;
        uint64_t _seq = unpack_sv(cage,_box);"
        );
        emit_array_guard_for(out, obj, true, "_seq");
    } else {
        emit_array_guard(out, obj, true);
    }
    let _ = writeln!(
        out,
        "        if (!_kind{obj} || _len{obj} < {n}u) break;
        uint32_t _count = {n}u - (uint32_t)_at;
        if (_count >= budget) _count = budget - 1u;
        uint32_t _done = ibex_regexp_stream(vm,r{rx},{method},{replacement},_data{obj}+(size_t)_at*4u,_count);
        if (_done) {{ r{index} = f64_to_u64(_at + _done); budget -= _done; }}
    }} while (0);"
    );
}
