//! @ref LLP 0004#filtered-property-copies — match the filtered for-in loop
//! recognized by the x86-64 key scanner, with AOT register and entry checks.
use crate::analyze::{DecodedOp::*, FuncAnalysis, RegSet, Start, op_normal_succs, op_use_def};
use crate::emit::EmitCtx;
use ibex_bc::ModuleView;
use std::fmt::Write;

// Require a fresh empty literal on every path from entry. A backedge or
// handler could carry a previously populated or escaped target.
fn fresh(f: &FuncAnalysis, view: &ModuleView<'_>, at: usize, dest: u8) -> bool {
    if !f.needs_budget
        || at > 256
        || f.start != Start::Entry
        || !f.handlers.is_empty()
        || u16::from(dest) < f.meta.num_params
    {
        return false;
    }
    let mut incoming = vec![None; at + 1];
    incoming[0] = Some(false);
    for (i, k) in f.insts.iter().enumerate() {
        if i >= at {
            if k.op.jump_target().is_some_and(|t| t <= f.insts[at].pc) {
                return false;
            }
            continue;
        }
        let Some(mut private) = incoming[i] else {
            continue;
        };
        let (uses, defs) = op_use_def(k.op, f.meta.num_regs);
        if uses.contains(dest) || defs.contains(dest) || matches!(k.op, NewRestArray { .. }) {
            private = matches!(
                k.op,
                NewObjectWithBuffer { dst, tid }
                    if dst == dest && view.obj_template(tid).is_some_and(|t| t.is_empty())
            );
        }
        for j in op_normal_succs(k.op, i, f.insts.len(), &f.pc_to_idx)
            .into_iter()
            .flatten()
        {
            if j <= i {
                return false;
            }
            if j <= at {
                *incoming[j].get_or_insert(true) &= private;
            }
        }
    }
    incoming[at] == Some(true)
}

/// Where a loop has its method: in a register, in a cell or in an array of variables.
#[derive(Clone, Copy)]
pub(crate) enum Method {
    Value(u8),
    Cell(u8),
    Element(u8, u16),
}

/// A matched loop: the registers it reads, its method site, the filtered names and where it exits.
pub(crate) struct FilteredCopy {
    pub argument: u8,
    pub source: u8,
    pub dest: u8,
    pub method: Method,
    pub atom: u16,
    pub ic: u8,
    pub excluded: Vec<u32>,
    pub after: usize,
    pub site: u64,
}

pub(crate) fn find(f: &FuncAnalysis, view: &ModuleView<'_>, pos: usize) -> Option<FilteredCopy> {
    let code = &f.insts;
    let [start, length, zero, less, jump, ..] = code.get(pos..)? else {
        return None;
    };
    let CallBuiltin {
        dst: keys,
        base: argument,
        argc: 1,
        bid,
    } = start.op
    else {
        return None;
    };
    let GetLength { dst: len, obj } = length.op else {
        return None;
    };
    let LoadZero(i) = zero.op else { return None };
    let Jmp { target: after } = jump.op else {
        return None;
    };
    let exit = code.binary_search_by_key(&after, |d| d.pc).ok()?;
    let [get, has, absent, save, rest @ ..] = code.get(pos + 5..exit)? else {
        return None;
    };
    let (load, rest) = match rest {
        [load, rest @ ..] if matches!(load.op, LoadCell { .. } | GetByIdx { .. }) => (Some(load.op), rest),
        _ => (None, rest),
    };
    let [call, skip, filters @ .., read, put, back] = rest else {
        return None;
    };
    let GetByVal {
        dst: item,
        obj: array,
        key: index,
    } = get.op
    else {
        return None;
    };
    let In {
        dst: test,
        key: name,
        obj: record,
    } = has.op
    else {
        return None;
    };
    let Mov { dst: key, src } = save.op else {
        return None;
    };
    let CallProp2 {
        dst,
        obj: callee,
        a0: source,
        a1,
        ic,
        atom,
    } = call.op
    else {
        return None;
    };
    let (receiver, holder, method) = match load {
        Some(LoadCell { dst, cell }) => (dst, cell, Method::Cell(cell)),
        Some(GetByIdx { dst, obj, idx }) => (dst, obj, Method::Element(obj, idx)),
        _ => (test, callee, Method::Value(callee)),
    };
    let PutByVal {
        obj: dest,
        key: to,
        val,
    } = put.op
    else {
        return None;
    };
    if bid != 568 // ForInKeys
        || obj != keys
        || array != keys
        || index != i
        || less.op
            != (JLessN {
                a: i,
                b: len,
                target: get.pc,
            })
        || name != item
        || record != argument
        || absent.op
            != (JFalse {
                cond: test,
                target: back.pc,
            })
        || src != item
        || receiver != test
        || load.is_some() && callee != receiver
        || a1 != key
        || dst != item
        || skip.op
            != (JFalse {
                cond: item,
                target: back.pc,
            })
        || filters.len() > 8
        || !filters.len().is_multiple_of(2)
        || read.op
            != (GetByVal {
                dst: item,
                obj: source,
                key,
            })
        || to != key
        || val != item
        || back.op
            != (IncAndJLessN {
                ra: i,
                rb: len,
                target: get.pc,
            })
    {
        return None;
    }
    let mut temps = RegSet::EMPTY;
    for r in [keys, len, i, item, test, key] {
        temps.insert(r);
    }
    if temps.len() != 6
        || dest == source
        || [source, argument, holder, dest]
            .iter()
            .any(|&r| temps.contains(r))
        || !f.live_in_at_pc(after).intersect(temps).is_empty()
    {
        return None;
    }
    let mut excluded = Vec::new();
    for pair in filters.as_chunks::<2>().0 {
        let LoadStr { dst, sid } = pair[0].op else {
            return None;
        };
        if dst != test
            || pair[1].op
                != (JStrictEq {
                    a: key,
                    b: test,
                    target: back.pc,
                })
            || view.string_entry(sid)?.raw.len() > 128
        {
            return None;
        }
        let name = view.string_to_rust(sid)?;
        if !name.is_ascii() {
            return None;
        }
        excluded.push(sid);
    }
    if excluded.is_empty()
        || dest == argument
        || dest == holder
        || !fresh(f, view, pos, dest)
        || view.string_to_rust(atom.into())? != "call"
    {
        return None;
    }
    let site = (u64::from(f.fn_id) << 32) | start.pc as u64;
    Some(FilteredCopy { argument, source, dest, method, atom, ic, excluded, after, site })
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    pos: usize,
) -> Option<()> {
    let FilteredCopy { argument, source, dest, method, atom, ic, excluded, after, site } = find(ctx.fa, ctx.view, pos)?;
    let (Method::Value(holder) | Method::Cell(holder) | Method::Element(holder, _)) = method;
    if [source, argument, holder, dest].iter().any(|r| ctx.lazy.contains_key(r)) {
        return None;
    }
    if !helpers.contains("static int ibex_aot_filtered_copy(") {
        helpers.push_str(include_str!("filtered_copy.c"));
    }
    let ids = excluded
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let method = match method {
        Method::Value(r) => format!("r{r}"),
        Method::Cell(r) => format!("ibex_aot_copy_cell(cage, r{r})"),
        Method::Element(r, k) => format!("ibex_aot_copy_element(cage, r{r}, {k}u)"),
    };
    write!(
        out,
        "    if (r{argument} == r{source} && ibex_aot_filtered_copy(vm, cage, UINT64_C({site}), \
         r{source}, r{dest}, {method}, {atom}u, &ics[{ic}], (const uint32_t[]){{{ids}}}, {}u, &budget)) {{",
        excluded.len()
    ).ok()?;
    for n in 0..ctx.cse.num_slots {
        write!(out, " _cse_hdr_{n} = 0u;").ok()?;
    }
    writeln!(out, " goto L_pc_{after}; }}").ok()?;
    Some(())
}
