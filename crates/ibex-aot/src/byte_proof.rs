//! @ref LLP 0032.003#2.3 — verify the entire path from a byte view to a string.
mod utf8;
pub const C_BID_BIGINT_STEP: u16 = 550;
pub const C_BID_APPEND_ITERABLE: u16 = 411;
pub const C_BID_REFLECT_APPLY: u16 = 254;
use crate::analyze::{Inst, RegSet};
use ibex_bc::decode::DecodedOp as Op;
use ibex_bc::format::{FunctionMeta, ModuleView};

pub(crate) fn candidate(code: &[Inst]) -> bool {
    code.len() >= 16
        && code.iter().take(5).any(|d| matches!(d.op, Op::NewArrayWithBuffer { .. }))
        && code.iter().rev().take(8).any(|d| {
            matches!(d.op, Op::CallBuiltin { bid, argc: 2, .. } if bid == C_BID_APPEND_ITERABLE)
        })
}

#[derive(Clone, Copy)]
pub struct Site {
    pub atom: u16,
    pub ic: u8,
}
pub struct Collect {
    pub source: u8,
    pub start: u8,
    pub count: u8,
    pub limit: Option<(u8, bool)>,
    pub ascii: bool,
    pub push: Site,
    pub global: Site,
    pub method: Site,
    pub apply: Option<Site>,
}

fn unique(regs: &[u8]) -> bool {
    let mut set = RegSet::EMPTY;
    for &r in regs {
        set.insert(r)
    }
    set.len() == regs.len()
}

pub fn select(view: &ModuleView<'_>, meta: &FunctionMeta, code: &[Inst]) -> Option<Collect> {
    select_with_units(view, meta, code, false).map(|(collect, _, _)| collect)
}

pub(crate) fn select_with_units(
    view: &ModuleView<'_>,
    meta: &FunctionMeta,
    code: &[Inst],
    wide: bool,
) -> Option<(Collect, bool, Option<u32>)> {
    use Op::*;
    let mut input = code;
    let mut limit_cell = false;
    let limit = if let [get, load, rest @ ..] = input
        && let GetUpval { dst, idx } = get.op
    {
        limit_cell = load.op == (LoadCell { dst, cell: dst });
        input = if limit_cell { rest } else { &input[1..] };
        Some((dst, idx))
    } else {
        None
    };
    let [init, bound, array, rest @ ..] = input else {
        return None;
    };
    let Mov { dst: i, src: start } = init.op else {
        return None;
    };
    let Add {
        dst: end,
        a,
        b: count,
    } = bound.op
    else {
        return None;
    };
    let NewArrayWithBuffer { dst: out, tid } = array.op else {
        return None;
    };
    if a != i || !view.arr_template(tid)?.is_empty() {
        return None;
    }
    let (acc, mut empty, rest) = if let [load, rest @ ..] = rest
        && let LoadStr { dst, sid } = load.op
        && view.string_to_rust(sid)?.is_empty()
    {
        (Some(dst), Some(sid), rest)
    } else {
        (None, None, rest)
    };
    let [jump, convert, rest @ ..] = rest else {
        return None;
    };
    let Jmp { target: head } = jump.op else {
        return None;
    };
    // @ref LLP 0032.009#15 — preserve the old numeric key for the load.
    // The pair of IncDec instructions needs no temporary for the one.
    let (t, scratch, read, mut_body) = match convert.op {
        IncDec {
            dst: t,
            old,
            delta: 0,
        } if old == i => {
            let [step, read, body @ ..] = rest else {
                return None;
            };
            if step.op
                != (IncDec {
                    dst: i,
                    old: t,
                    delta: 1,
                })
            {
                return None;
            }
            (t, None, read, body)
        }
        Neg { dst: t, src } if src == i => {
            let [positive, one, step, read, body @ ..] = rest else {
                return None;
            };
            let u = t.checked_add(1)?;
            if positive.op != (Neg { dst: t, src: t })
                || one.op != (LoadI8 { dst: u, imm: 1 })
                || step.op
                    != (CallBuiltin {
                        dst: i,
                        bid: C_BID_BIGINT_STEP,
                        base: t,
                        argc: 2,
                    })
            {
                return None;
            }
            (t, Some(u), read, body)
        }
        _ => return None,
    };
    let GetByVal {
        dst: unit,
        obj: source,
        key,
    } = read.op
    else {
        return None;
    };
    let mut live = vec![source, start, count, i, end, out];
    if let Some((r, _)) = limit {
        live.push(r);
    }
    if let Some(r) = acc {
        live.push(r);
    }
    if !unique(&live)
        || [source, start, count]
            .iter()
            .any(|r| u16::from(*r) >= meta.num_params)
        || key != t
        || scratch.is_some_and(|r| live.contains(&r))
        || [t, unit].iter().any(|r| live.contains(r))
    {
        return None;
    }
    // Trace only the path that appends the input unit unmodified. Any
    // high-bit input can replay the original arbitrary conversion instead.
    let mut body = mut_body;
    let mut high = None;
    if let [mask, test, rest @ ..] = body
        && let BitAndU16N { dst, src, imm: 128 } = mask.op
        && !live.contains(&dst)
        && dst != unit
        && src == unit
        && let JStrictNeqI8 { a, imm: 0, target } = test.op
        && a == dst
    {
        high = Some((test.pc, target));
        body = rest;
    }
    let [append, rest @ ..] = body else {
        return None;
    };
    let CallProp1 {
        dst,
        obj,
        a0,
        ic: push,
        atom,
    } = append.op
    else {
        return None;
    };
    if obj != out
        || a0 != unit
        || live.contains(&dst)
        || view.string_to_rust(atom.into())? != "push"
    {
        return None;
    }
    let push = Site { atom, ic: push };
    let at = |pc| code.get(code.binary_search_by_key(&pc, |d| d.pc).ok()?..);
    let mut tail = rest;
    if let [d, ..] = rest
        && let Jmp { target } = d.op
        && target > d.pc
    {
        tail = at(target)?;
    }
    let verified = if wide
        && let Some((branch, target)) = high
        && target > branch
    {
        utf8::Loop {
            code,
            live: &live,
            src: source,
            pos: i,
            lead: unit,
            array: out,
            push: atom,
            high: target,
            tail: tail.first()?.pc,
        }
        .verified()
    } else {
        false
    };
    if let Some((r, _)) = limit {
        let [len, rest @ ..] = tail else {
            return None;
        };
        let GetLength { dst: n, obj } = len.op else {
            return None;
        };
        // The bound may be copied directly, or loaded from its cell
        // either before the loop or at the comparison.
        let (r, check) = if !limit_cell
            && let [load, tail @ ..] = rest
            && let LoadCell { dst, cell } = load.op
        {
            limit_cell = true;
            if cell != r || dst == n || live.contains(&dst) {
                return None;
            }
            (dst, tail)
        } else {
            (r, rest)
        };
        let [test, branch, ..] = check else {
            return None;
        };
        if obj != out || live.contains(&n) || branch.pc >= head {
            return None;
        }
        match test.op {
            Ge { dst, a, b }
                if a == n
                    && b == r
                    && !live.contains(&dst)
                    && branch.op
                        == (JFalse {
                            cond: dst,
                            target: head,
                        }) => {}
            JLeN { a, b, .. } if a == r && b == n && branch.op == (Jmp { target: head }) => {}
            _ => return None,
        }
        tail = at(head)?;
    }
    let [check, rest @ ..] = tail else {
        return None;
    };
    if check.pc != head
        || check.op
            != (JLess {
                a: i,
                b: end,
                target: convert.pc,
            })
    {
        return None;
    }
    let finish = if let Some(acc) = acc {
        let [length, zero, test, skip, rest @ ..] = rest else {
            return None;
        };
        let GetLength { dst: n, obj } = length.op else {
            return None;
        };
        let LoadZero(z) = zero.op else { return None };
        if obj != out
            || !unique(&[out, acc, n, z])
            || test.op
                != (JLessN {
                    a: z,
                    b: n,
                    target: rest.first()?.pc,
                })
        {
            return None;
        }
        // @ref LLP 0037.000.000#3 — the positive-length proof can
        // ignore this edge. With no iterations, require the untouched
        // initial literal and a direct return, possibly via a forward jump.
        let last = code.last()?;
        if skip.op != Ret(acc)
            && !(skip.op == (Jmp { target: last.pc }) && last.pc > skip.pc && last.op == Ret(acc))
        {
            empty = None;
        }
        rest
    } else {
        rest
    };
    let [global, get, create, copy, append, tail @ ..] = finish else {
        return None;
    };
    let GetGlobalById { dst: g, atom, ic } = global.op else {
        return None;
    };
    let global = Site { atom, ic };
    let GetById {
        dst: f,
        obj,
        atom,
        ic,
    } = get.op
    else {
        return None;
    };
    let method_site = Site { atom, ic };
    let NewArray { dst: args, cap: 0 } = create.op else {
        return None;
    };
    let CallBuiltin {
        dst: s,
        bid,
        base,
        argc: 2,
    } = append.op
    else {
        return None;
    };
    let v = args.checked_add(1)?;
    if !unique(&[out, g, f, args, v])
        || obj != g
        || copy.op != (Mov { dst: v, src: out })
        || bid != C_BID_APPEND_ITERABLE
        || base != args
        || [g, f, args].contains(&s)
    {
        return None;
    }
    // @ref LLP 0032.003#2.3 — spread uses a private argument array.
    // Only the older lowering performs an observable .apply lookup.
    let (apply, res, end) = match tail {
        [call, end @ ..]
            if let CallBuiltin {
                dst,
                bid,
                base,
                argc: 3,
            } = call.op
                && bid == C_BID_REFLECT_APPLY
                && base == f
                && f.checked_add(1) == Some(g)
                && g.checked_add(1) == Some(args) =>
        {
            (None, dst, end)
        }
        [method, call, end @ ..]
            if let GetById {
                dst: m,
                obj,
                atom,
                ic,
            } = method.op
                && obj == f
                && ![g, f, args].contains(&m)
                && Some(m) != acc
                && let CallThis2 {
                    dst,
                    callee,
                    this_r,
                    a0,
                    a1,
                } = call.op
                && (callee, this_r, a0, a1) == (m, f, g, args) =>
        {
            (Some(Site { atom, ic }), dst, end)
        }
        _ => return None,
    };
    match (acc, end) {
        (None, [ret]) if ret.op == Ret(res) => {}
        (Some(text), [add, ret])
            if ![out, g, f, args, v, s, res].contains(&text)
                && add.op
                    == (Add {
                        dst: text,
                        a: text,
                        b: res,
                    })
                && ret.op == Ret(text) => {}
        _ => return None,
    }
    Some((
        Collect {
            source,
            start,
            count,
            limit: limit.map(|(_, idx)| (idx, limit_cell)),
            ascii: high.is_some(),
            push,
            global,
            method: method_site,
            apply,
        },
        verified,
        empty,
    ))
}

#[cfg(test)]
#[test]
fn intrinsic_ids_are_stable() {
    use ibex_vm::builtin_ids::BuiltinId;
    assert_eq!(C_BID_APPEND_ITERABLE, BuiltinId::ArrayAppendIterable as u16);
    assert_eq!(C_BID_REFLECT_APPLY, BuiltinId::ReflectApply as u16);
}
