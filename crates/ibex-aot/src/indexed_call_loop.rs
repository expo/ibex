//! @ref LLP 0031.018#guarded-chunk — commit completed iterations only and
//! never carry the typed array pointer across a budget refill.
use super::{
    Chunk, Context, FuncAnalysis, Inst, RegSet, bind, declare, emit_unboxed_body, function,
    math_guard, numeric, op_use_def,
};
use crate::analyze::DecodedOp::*;
use crate::loop_opt_typed::{emit_binary_math, resolve_math_intrinsic};
use std::fmt::Write;

// Match an unchanged argument and an unconditional self-shift immediately
// after the call. A signed 32-bit result plus at most 32 byte-sized offsets
// fits exactly in both int64_t and double, even when either arm increments.
fn shifted_argument(
    r: u8,
    prefix: &[Inst],
    post: &[Inst],
    prep: &[Inst],
    scalars: &[u8],
    f: &FuncAnalysis,
) -> Option<u8> {
    let (shift, rest) = post.split_first()?;
    if !matches!(shift.op, ShlI8 {dst,src,..} if dst == r && src == r)
        || prefix.iter().any(|i| op_use_def(i.op, 32).1.contains(r))
        || rest.iter().any(|i| {
            op_use_def(i.op, 32).1.contains(r)
                && !matches!(i.op, AddI8N {dst,src,..} if dst == r && src == r)
        })
    {
        return None;
    }
    let pos = if prep.is_empty() {
        scalars.iter().position(|&s| s == r)?
    } else {
        prep.iter()
            .position(|i| matches!(i.op, Mov { src, .. } if src == r))?
    };
    let arg = pos as u8 + 1;
    f.insts
        .iter()
        .all(|i| !op_use_def(i.op, f.meta.num_regs).1.contains(arg))
        .then_some(arg)
}

// The first instruction consumes ToInt32(r), and every subsequent
// iteration receives the exact signed result. Keep the unconverted header
// separately for replay when the first speculative read misses.
fn leading_shift(body: &[Inst], inputs: RegSet) -> Option<(String, String)> {
    let (first, rest) = body.split_first()?;
    let ShrI8 { dst, src, imm } = first.op else {
        return None;
    };
    if dst != src
        || !inputs.contains(src)
        || rest.iter().any(|i| op_use_def(i.op, 32).1.contains(src))
    {
        return None;
    }
    Some((
        format!("        int32_t _right = js_to_i32(u64_to_f64(r{src}));\n"),
        format!(
            "            _right >>= {}u; _d{src} = (double)_right;\n",
            imm & 31
        ),
    ))
}

fn arithmetic(
    ctx: &Context<'_>,
    out: &mut String,
    numbers: &mut RegSet,
    inst: &Inst,
    cursor: Option<u8>,
) -> Option<()> {
    let dst = match inst.op {
        ShlI8 { dst, .. } | ShrI8 { dst, .. } => dst,
        _ => numeric(inst)?,
    };
    if !op_use_def(inst.op, 32).0.difference(*numbers).is_empty() {
        return None;
    }
    if let AddI8N { src, imm, .. } = inst.op
        && cursor == Some(dst)
        && src == dst
    {
        writeln!(out, "            _ic += ({imm}); _d{dst} = (double)_ic;").ok()?;
        return Some(());
    }
    let shifted = cursor.filter(|&r| matches!(inst.op, ShlI8{src,..} if src == r));
    emit_unboxed_body(
        out,
        ctx.view,
        std::slice::from_ref(inst),
        shifted,
        "            ",
    );
    if shifted == Some(dst) {
        writeln!(out, "            _ic = (int32_t)_d{dst};").ok()?;
    }
    numbers.insert(dst);
    Some(())
}

// Range-check the double before conversion. This excludes NaNs, infinities
// and negative keys without casting an out-of-range value in C.
fn checked_index(out: &mut String, key: u8) -> Option<()> {
    writeln!(
        out,
        "            if (!(_d{key} >= 0 && _d{key} < _len)) break;
            _index = (uint32_t)_d{key};
            if ((double)_index != _d{key}) break;"
    )
    .ok()
}

// The update is straight-line and leaf branches only return early. Track
// (cursor << shift) + offset, preserving JS signed shift semantics.
// @ref LLP 0031.018#indexed-collection-methods — prove indices from the unchanged argument
#[derive(Clone, Copy)]
struct Index {
    shift: u8,
    offset: i32,
}

fn index_keys(insts: &[Inst], regs_count: u16, cursor: Option<u8>) -> Vec<Option<Index>> {
    let mut regs = [None::<Index>; 256];
    insts
        .iter()
        .map(|inst| {
            let read = match inst.op {
                GetByVal { key, .. } | PutByVal { key, .. } => regs[key as usize],
                _ => None,
            };
            let next = match inst.op {
                ShrI8 { dst, src, .. } if Some(dst) == cursor && dst == src => Some(Index {
                    shift: 0,
                    offset: 0,
                }),
                ShlI8 { src, imm, .. } if Some(src) == cursor => Some(Index {
                    shift: imm & 31,
                    offset: 0,
                }),
                AddI8N { src, imm, .. } => regs[src as usize].and_then(|v| {
                    Some(Index {
                        shift: v.shift,
                        offset: v.offset.checked_add(i32::from(imm))?,
                    })
                }),
                Mov { src, .. } => regs[src as usize],
                _ => None,
            };
            for dst in op_use_def(inst.op, regs_count).1.iter() {
                regs[dst as usize] = next;
            }
            read
        })
        .collect()
}

// A positive initial cursor and nonnegative additions on both arms
// preserve the lower bound. On every backedge the signed cursor is
// strictly below the invariant limit. Reject shifts that could wrap.
fn index_range(keys: &[Option<Index>], post: &[Inst]) -> Option<(u8, i32)> {
    let ShlI8 { imm, .. } = post.first()?.op else {
        return None;
    };
    if post
        .iter()
        .any(|i| matches!(i.op, AddI8N {imm,..} if imm<0))
    {
        return None;
    }
    let shift = imm & 31;
    let mut max = None;
    for key in keys.iter().flatten() {
        if key.shift != shift || key.offset < 0 {
            return None;
        }
        max = Some(key.offset.max(max.unwrap_or(0)));
    }
    Some((shift, max?))
}

fn emit_index(
    out: &mut String,
    key: u8,
    proof: Option<Index>,
    guarded: bool,
    cursor: &str,
) -> Option<()> {
    let Some(Index { shift, offset }) = proof else {
        return checked_index(out, key);
    };
    if guarded {
        writeln!(
            out,
            "            _index = ((uint32_t){cursor} << {shift}u) + {offset}u;"
        )
        .ok()
    } else {
        writeln!(out, "            {{ int64_t _key = (int32_t)((uint32_t){cursor} << {shift}u) + (int64_t)({offset});
              if ((uint64_t)_key >= _len) break;
              _index = (uint32_t)_key; }}").ok()
    }
}

// A leaf may return early, but no branch may bypass a definition and rejoin.
// The method and receiver registers are never interpreted as numbers.
fn leaf(
    ctx: &Context<'_>,
    f: &FuncAnalysis,
    top: usize,
    cursor: Option<u8>,
    (keys, bounds_proven): (&[Option<Index>], bool),
    guards: &mut String,
    out: &mut String,
) -> Option<()> {
    let mut numbers = RegSet::all_below(usize::from(f.meta.num_params));
    numbers.remove(0);
    out.push_str("            uint32_t _index;\n");
    let mut indexed = false;
    let mut i = 0;
    while i < f.insts.len() {
        let inst = &f.insts[i];
        match inst.op {
            GetByVal { dst, obj: 0, key } if numbers.contains(key) => {
                indexed = true;
                emit_index(out, key, keys[i], bounds_proven, "_ic")?;
                writeln!(
                    out,
                    "            memcpy(&_d{dst}, _data + (size_t)_index * 8u, 8);"
                )
                .ok()?;
                numbers.insert(dst);
            }
            JStrictNeqI8 { a, imm, target } if numbers.contains(a) => {
                let Ret(ret) = f.insts.get(i + 1)?.op else {
                    return None;
                };
                if !numbers.contains(ret) || f.insts.get(i + 2)?.pc != target {
                    return None;
                }
                writeln!(out, "            if (_d{a} == (double)({imm})) {{ _result = _d{ret}; goto indexed_done_{top}; }}").ok()?;
                i += 1;
            }
            GetGlobalById {
                dst: receiver,
                ic: gi,
                ..
            } => {
                let GetById {
                    dst: method,
                    obj,
                    atom,
                    ic: mi,
                } = f.insts.get(i + 1)?.op
                else {
                    return None;
                };
                if obj != receiver || receiver == method || receiver == 0 || method == 0 {
                    return None;
                }
                let (builtin, op) = resolve_math_intrinsic(ctx.view, atom, 2)?;
                if !matches!(op, "js_min" | "js_max") {
                    return None;
                }
                math_guard(guards, gi, mi, builtin);
                guards.push_str(
                    "        if (rd_u32(cage + (uint32_t)_method + OFF_NF_BOUND_CAP)) break;\n",
                );
                numbers.remove(receiver);
                numbers.remove(method);
                i += 2;
                while let Some(next) = f.insts.get(i) {
                    if let CallThis2 {
                        dst,
                        callee,
                        this_r,
                        a0,
                        a1,
                    } = next.op
                    {
                        if callee != method
                            || this_r != receiver
                            || !numbers.contains(a0)
                            || !numbers.contains(a1)
                        {
                            return None;
                        }
                        let Ret(ret) = f.insts.get(i + 1)?.op else {
                            return None;
                        };
                        if ret != dst || i + 2 != f.insts.len() || !indexed {
                            return None;
                        }
                        emit_binary_math(out, dst, a0, a1, op, "            ");
                        writeln!(out, "            _result = _d{dst};").ok()?;
                        return Some(());
                    }
                    arithmetic(ctx, out, &mut numbers, next, cursor)?;
                    if numbers.contains(method) || numbers.contains(receiver) {
                        return None;
                    }
                    i += 1;
                }
                return None;
            }
            Ret(r) if i + 1 == f.insts.len() && indexed && numbers.contains(r) => {
                writeln!(out, "            _result = _d{r};").ok()?;
                return Some(());
            }
            _ => arithmetic(ctx, out, &mut numbers, inst, cursor)?,
        }
        if numbers.contains(0) {
            return None;
        }
        i += 1;
    }
    None
}

pub(super) fn emit(ctx: &Context<'_>, top: usize) -> Option<Chunk> {
    build(ctx, top, false)
}

pub(super) fn build(ctx: &Context<'_>, top: usize, frameless: bool) -> Option<Chunk> {
    let fa = ctx.fa;
    if fa.meta.num_regs > 32 {
        return None;
    }
    let tail = &fa.insts[top..];
    let last = tail
        .iter()
        .take(32)
        .position(|i| matches!(i.op, JLess { target, .. } if target == tail[0].pc))?;
    let JLess { a, b, .. } = tail[last].op else {
        return None;
    };
    let global = tail[..last]
        .iter()
        .position(|i| matches!(i.op, GetGlobalById { .. }))?;
    let GetGlobalById {
        dst: base,
        atom,
        ic,
    } = tail[global].op
    else {
        return None;
    };
    // Compact calls refer directly to the source registers. Larger calls
    // materialize a contiguous frame including the undefined receiver.
    let setup = tail.get(global + 1..last)?;
    let (dst, src, scalars, prep, post) = match setup {
        [
            Inst {
                op:
                    Call2 {
                        dst,
                        callee,
                        a0,
                        a1,
                    },
                ..
            },
            post @ ..,
        ] if *callee == base => (*dst, *a0, vec![*a1], &setup[..0], post),
        [
            Inst {
                op:
                    Call3 {
                        dst,
                        callee,
                        a0,
                        a1,
                        a2,
                    },
                ..
            },
            post @ ..,
        ] if *callee == base => (*dst, *a0, vec![*a1, *a2], &setup[..0], post),
        [undef, array, rest @ ..] => {
            let Mov { dst: arr, src } = array.op else {
                return None;
            };
            let n = rest.iter().position(|i| matches!(i.op, Call { .. }))?;
            let Call {
                dst,
                base: callee,
                argc,
            } = rest[n].op
            else {
                return None;
            };
            if base != callee
                || arr != base + 2
                || !(2..=8).contains(&argc)
                || !matches!(undef.op, LoadUndef(r) if r == base+1)
                || n + 1 != usize::from(argc)
            {
                return None;
            }
            (
                dst,
                src,
                (0..argc - 1).map(|i| base + 3 + i).collect(),
                &rest[..n],
                &rest[n + 1..],
            )
        }
        _ => return None,
    };
    let argc = scalars.len() as u8 + 1;
    let f = function(ctx, atom, argc)?;
    let id = f.fn_id;
    let regs = f.meta.num_regs;
    if regs < u16::from(argc) {
        return None;
    }
    let mut out = String::from("    do { /* indexed call loop */\n");
    if frameless {
        let slots = u32::from(fa.meta.num_regs) + u32::from(regs);
        writeln!(out, "        if (budget <= 2u || vm->aot_depth + 1u >= IBEX_AOT_MAX_DEPTH || fp+2 >= vm->frames_end ||
            vm->reg_stack_end - (fp->regs + fp->num_regs) < {slots} || !rd_u32(cage + vm->global_obj + OFF_HDR_EXTRA)) break;").ok()?;
    } else {
        writeln!(out, "        if (budget <= 2u || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || fp+1 >= vm->frames_end ||
            vm->reg_stack_end - (fp->regs + fp->num_regs) < {regs} || !rd_u32(cage + vm->global_obj + OFF_HDR_EXTRA)) break;").ok()?;
    }
    bind(&mut out, ctx.prefix, "ics", ic, id, "_callee");
    writeln!(out, "        Pic4 *_sites = vm->funcs[{id}].ics;
        uint8_t *_data; uint32_t _len; uint16_t _kind;
        if (!{}_ta_hoist_resolve(vm, cage, r{src}, 0, &_data, &_len, &_kind) || _kind != 8u) break;",ctx.prefix).ok()?;
    let mut inner = String::new();
    let arg = shifted_argument(a, &tail[..last - post.len()], post, prep, &scalars, f);
    let cursor = arg.map(|_| a);
    let keys = index_keys(&f.insts, f.meta.num_regs, arg);

    let mut inputs = fa.live_in[top];
    inputs.remove(src);
    let mut written = RegSet::EMPTY;
    for inst in &tail[..last] {
        written.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
    }
    if written.contains(src) {
        return None;
    }
    for r in inputs.iter() {
        writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;").ok()?;
    }
    // Keep the last complete header separate from the speculative iteration.
    // A miss must resume before the first uncommitted instruction.
    let carried = written.intersect(inputs);
    for r in carried.iter() {
        if cursor == Some(r) {
            writeln!(
                out,
                "        double _start = u64_to_f64(r{r});
        if (!(_start > 0 && _start < 2147483648.0) || (int32_t)_start != _start) break;
        int64_t _keep{r} = (int32_t)_start;"
            )
            .ok()?;
        } else {
            writeln!(out, "        double _keep{r} = u64_to_f64(r{r});").ok()?;
        }
    }
    let integer_bound =
        keys.iter().any(Option::is_some) && inputs.contains(b) && !written.contains(b);
    let range = index_range(&keys, post).filter(|_| integer_bound);
    leaf(
        ctx,
        f,
        top,
        arg,
        (&keys, range.is_some()),
        &mut out,
        &mut inner,
    )?;
    if integer_bound {
        writeln!(
            out,
            "        double _limit = u64_to_f64(r{b});
        if (!(_limit > 0 && _limit <= 4294967295.0) || (uint32_t)_limit != _limit) break;
        int64_t _bound = (uint32_t)_limit;"
        )
        .ok()?;
    }
    if let Some((shift, offset)) = range {
        writeln!(
            out,
            "        uint64_t _max_index = (uint64_t)(_bound - 1) << {shift}u;
        if (_start >= _limit || _max_index > INT32_MAX || _max_index + {offset}u >= _len) break;"
        )
        .ok()?;
    }
    let shift = leading_shift(&tail[..last], inputs);
    if let Some((init, _)) = &shift {
        out.push_str(init);
    }
    out.push_str("        while (budget > 2u) {\n");
    declare(&mut out, inputs.union(written).difference(carried), inputs);
    for r in carried.iter() {
        writeln!(out, "            double _d{r} = _keep{r};").ok()?;
    }
    if let Some(r) = cursor {
        if !carried.contains(r) {
            return None;
        }
        writeln!(out, "            int64_t _ic = _keep{r};").ok()?;
    }
    let mut nums = inputs;
    if let Some((_, op)) = &shift {
        out.push_str(op);
    }
    for inst in tail[..global].iter().skip(usize::from(shift.is_some())) {
        arithmetic(ctx, &mut out, &mut nums, inst, None)?;
    }
    nums.remove(base);
    if !prep.is_empty() {
        nums.remove(base + 1);
        nums.remove(base + 2);
    }
    for (i, inst) in prep.iter().enumerate() {
        if numeric(inst)? != base + 3 + i as u8 {
            return None;
        }
        arithmetic(ctx, &mut out, &mut nums, inst, None)?;
    }
    out.push_str("            double _result;\n");
    for (i, &r) in scalars.iter().enumerate() {
        if !nums.contains(r) {
            return None;
        }
        writeln!(out, "            double _arg{} = _d{r};", i + 1).ok()?;
    }
    out.push_str("            {\n");
    for r in 0..regs {
        let init = if (1..u16::from(argc)).contains(&r) {
            format!(" = _arg{r}")
        } else {
            String::new()
        };
        writeln!(out, "            double _d{r}{init};").ok()?;
    }
    out.push_str(&inner);
    writeln!(
        out,
        "            }}\n        indexed_done_{top}: _d{dst} = _result;"
    )
    .ok()?;
    nums.insert(dst);
    if let Some(j) = post.iter().position(|i| matches!(i.op, JFalse { .. })) {
        let (before, arms) = post.split_at(j + 1);
        let [ops @ .., cmp, jump] = before else {
            return None;
        };
        for inst in ops {
            arithmetic(ctx, &mut out, &mut nums, inst, cursor)?;
        }
        let (cond, x, y, op) = match cmp.op {
            Lt { dst, a, b } => (dst, a, b, "<"),
            Le { dst, a, b } => (dst, a, b, "<="),
            Ge { dst, a, b } => (dst, a, b, ">="),
            Gt { dst, a, b } => (dst, a, b, ">"),
            _ => return None,
        };
        let JFalse { cond: test, target } = jump.op else {
            return None;
        };
        if test != cond || !nums.contains(x) || !nums.contains(y) {
            return None;
        }
        nums.remove(cond);
        let (left, right) = if target == tail[last].pc {
            (arms, &arms[..0])
        } else {
            let split = arms.iter().position(|i| i.pc == target)?;
            let (left, right) = arms.split_at(split);
            let (jmp, left) = left.split_last()?;
            if !matches!(jmp.op, Jmp { target } if target == tail[last].pc) {
                return None;
            }
            (left, right)
        };
        writeln!(out, "            if (_d{x} {op} _d{y}) {{").ok()?;
        let mut other = nums;
        for inst in left {
            arithmetic(ctx, &mut out, &mut nums, inst, cursor)?;
        }
        out.push_str("            } else {\n");
        for inst in right {
            arithmetic(ctx, &mut out, &mut other, inst, cursor)?;
        }
        nums = nums.intersect(other);
        out.push_str("            }\n");
    } else {
        for inst in post {
            arithmetic(ctx, &mut out, &mut nums, inst, cursor)?;
        }
    }
    if !nums.contains(a) || !nums.contains(b) || !inputs.difference(nums).is_empty() {
        return None;
    }
    let back = tail[last].pc;
    let exit = fa.live_in[top + last].intersect(written);
    if !exit.difference(nums).is_empty() {
        return None;
    }
    if integer_bound {
        out.push_str("            if (_ic >= _bound) {\n");
    } else {
        writeln!(out, "            if (!(_d{a} < _d{b})) {{").ok()?;
    }
    for r in exit.iter() {
        writeln!(out, "                r{r} = f64_to_u64(_d{r});").ok()?;
    }
    writeln!(
        out,
        "                --budget; goto ordinary_{back};\n            }}"
    )
    .ok()?;
    for r in carried.iter() {
        if cursor == Some(r) {
            writeln!(out, "            _keep{r} = _ic;").ok()?;
        } else {
            writeln!(out, "            _keep{r} = _d{r};").ok()?;
        }
    }
    out.push_str("            budget -= 2u;\n        }\n");
    for r in carried.iter() {
        writeln!(out, "        r{r} = f64_to_u64(_keep{r});").ok()?;
    }
    out.push_str("    } while (0);\n");
    Some(Chunk {
        pc: tail[0].pc,
        kind: "indexed_call_loop",
        code: out,
        misses: vec![back],
        action: None,
    })
}

// A bottom-tested recurrence has one effect. Delay it until all bounds
// checks succeed, so the first uncommitted iteration can replay safely.
pub(super) fn update(ctx: &Context<'_>, top: usize) -> Option<Chunk> {
    update_body(ctx, top, false)
}

pub(super) fn write_entry(ctx: &Context<'_>, top: usize) -> Option<String> {
    Some(update_body(ctx, top, true)?.code)
}

fn update_body(ctx: &Context<'_>, top: usize, trial: bool) -> Option<Chunk> {
    let fa = ctx.fa;
    let tail = &fa.insts[top..];
    let last = tail
        .iter()
        .take(32)
        .position(|i| matches!(i.op,JLess{target,..} if target==tail[0].pc))?;
    let JLess { a, b, .. } = tail[last].op else {
        return None;
    };
    let obj = tail[..last].iter().find_map(|i| {
        if let PutByVal { obj, .. } = i.op {
            Some(obj)
        } else {
            None
        }
    })?;
    let mut inputs = fa.live_in[top];
    inputs.remove(obj);
    let mut written = RegSet::EMPTY;
    let mut numbers = inputs;
    let mut body = String::from("            uint32_t _index;\n");
    let mut store = false;
    let shift = leading_shift(&tail[..last], inputs);
    let cursor = shift.as_ref().and_then(|_| match tail[0].op {
        ShrI8 { dst, imm, .. } => Some((dst, imm & 31)),
        _ => None,
    });
    let keys = index_keys(&tail[..last], fa.meta.num_regs, cursor.map(|c| c.0));
    // A signed right shift cannot increase a nonnegative integer. The first
    // shifted value therefore bounds every subsequent iteration of this chunk.
    // @ref LLP 0031.018#indexed-collection-methods — guard the whole view before stores
    let range = cursor.and_then(|(_, right)| {
        let mut max_shift = 0;
        let mut max_offset = 0;
        for key in keys.iter().flatten() {
            if key.offset < 0 {
                return None;
            }
            max_shift = max_shift.max(key.shift);
            max_offset = max_offset.max(key.offset);
        }
        keys.iter()
            .any(Option::is_some)
            .then_some((right, max_shift, max_offset))
    });
    for (i, inst) in tail[..last].iter().enumerate() {
        written.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
        if i == 0
            && let Some((_, op)) = &shift
        {
            body.push_str(op);
            continue;
        }
        match inst.op {
            GetByVal { obj: r, dst, key } if !store && r == obj && numbers.contains(key) => {
                emit_index(&mut body, key, keys[i], range.is_some(), "_right")?;
                writeln!(
                    body,
                    "            memcpy(&_d{dst}, _data + (size_t)_index * 8u, 8);"
                )
                .ok()?;
                numbers.insert(dst);
            }
            PutByVal { obj: r, key, val }
                if !store && r == obj && numbers.contains(key) && numbers.contains(val) =>
            {
                emit_index(&mut body, key, keys[i], range.is_some(), "_right")?;
                writeln!(body, "            uint64_t _bits = f64_to_u64(_d{val});").ok()?;
                store = true;
            }
            _ => arithmetic(ctx, &mut body, &mut numbers, inst, None)?,
        }
    }
    if !store || written.contains(obj) || !numbers.contains(a) || !numbers.contains(b) {
        return None;
    }
    // @ref LLP 0031.018#indexed-collection-methods — all misses precede the seed store
    // A nonnegative int32 shifted right at least once reaches zero in
    // at most 31 iterations. Reserve the entire backedge budget up front.
    if trial {
        let (r, right) = cursor?;
        let (_, left, offset) = range?;
        if obj != 0
            || right == 0
            || b != r
            || last < 2
            || tail.len() != last + 2
            || !matches!(tail[last + 1].op, RetUndef)
            || inputs.iter().any(|reg| reg != r)
            || tail[..last]
                .iter()
                .zip(&keys)
                .any(|(i, k)| matches!(i.op, GetByVal { .. } | PutByVal { .. }) && k.is_none())
        {
            return None;
        }
        let limit = match tail[last - 1].op {
            LoadZero(dst) if dst == a => 0,
            LoadI8 { dst, imm } if dst == a && imm >= 0 => imm,
            _ => return None,
        };
        let [add, put, jump] = &fa.insts[..top] else {
            return None;
        };
        let Add { a: x, b: y, dst } = add.op else {
            return None;
        };
        let PutByVal { obj: 0, key, val } = put.op else {
            return None;
        };
        if dst != r
            || key != r
            || val == r
            || [x, y, val]
                .iter()
                .any(|&v| v == 0 || u16::from(v) >= fa.meta.num_params)
            || !matches!(jump.op,Jmp{target} if target==tail[last-1].pc)
        {
            return None;
        }
        let mut code = format!("    if (budget <= 32u || r{x}>=FIRST_TAG_BITS || r{y}>=FIRST_TAG_BITS || r{val}>=FIRST_TAG_BITS) return 0;
    uint8_t *_data; uint32_t _len; uint16_t _kind;
    if (!{}_ta_hoist_resolve(vm,cage,r0,1,&_data,&_len,&_kind) || _kind!=8u) return 0;
    double start = u64_to_f64(r{x}) + u64_to_f64(r{y});
    if (!(start > {limit} && start <= INT32_MAX && start < _len) || (int32_t)start != start) return 0;
    int32_t _right = (int32_t)start;
    uint64_t largest = ((uint64_t)_right >> {right}u) << {left}u;
    if (largest > INT32_MAX || largest + {offset}u >= _len) return 0;
    memcpy(_data + 8u*(size_t)_right, &r{val},8);
",ctx.prefix);
        for reg in written.iter() {
            writeln!(code, "    double _d{reg};").ok()?;
        }
        writeln!(
            code,
            "    do {{
        --budget;
{body}
        memcpy(_data + 8u*(size_t)_index, &_bits, 8);
    }} while (_right > {limit});
    *result = ETAG_UNDEFINED; *fuel = budget; return 1;"
        )
        .ok()?;
        return Some(Chunk {
            pc: tail[0].pc,
            kind: "indexed_write_entry",
            code,
            misses: vec![],
            action: None,
        });
    }
    let mut out=format!("    do {{ /* indexed numeric update */
        uint8_t *_data; uint32_t _len; uint16_t _kind;
        if (budget <= 1u || vm->gc_stress || !{}_ta_hoist_resolve(vm,cage,r{obj},1,&_data,&_len,&_kind) || _kind != 8u) break;\n",ctx.prefix);
    for r in inputs.iter() {
        writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;").ok()?;
    }
    if let Some((init, _)) = shift {
        out.push_str(&init);
    }
    if let Some((right, left, offset)) = range {
        writeln!(
            out,
            "        if (_right < 0) break;
        uint64_t _largest = ((uint64_t)_right >> {right}u) << {left}u;
        if (_largest > INT32_MAX || _largest + {offset}u >= _len) break;"
        )
        .ok()?;
    }
    declare(&mut out, inputs.union(written), inputs);
    let back = tail[last].pc;
    writeln!(
        out,
        "        while (budget > 1u) {{
{body}            memcpy(_data + 8u*(size_t)_index, &_bits, 8);
            if (!(_d{a} < _d{b})) {{"
    )
    .ok()?;
    for r in fa.live_in[top + last].intersect(written).iter() {
        writeln!(out, "                r{r} = f64_to_u64(_d{r});").ok()?;
    }
    writeln!(
        out,
        "                goto ordinary_{back};\n            }}\n            --budget;"
    )
    .ok()?;
    for r in inputs.intersect(written).iter() {
        writeln!(out, "            r{r} = f64_to_u64(_d{r});").ok()?;
    }
    out.push_str("        }\n    } while (0);\n");
    Some(Chunk {
        pc: tail[0].pc,
        kind: "indexed_update",
        code: out,
        misses: vec![back],
        action: None,
    })
}
