//! @ref LLP 0037.000#66 — eliminate the private key array in a guarded own-field copy.
use crate::analyze::{DecodedOp::*, FuncAnalysis, RegSet, Start, op_use_def};
use crate::emit::EmitCtx;
use std::fmt::Write;

struct Projection {
    source: u8,
    output: u8,
    predicate: u8,
    distinct: Option<(u8, u8)>,
    index: Option<u16>,
    method: u16,
    ic: u8,
    skips: Vec<u32>,
    exit: usize,
}

// The allocation must dominate the copy. No access can expose the object,
// and no other incoming edge may bypass the allocation or reenter the copy.
fn private_output(fa: &FuncAnalysis, start: usize, end: usize, output: u8) -> bool {
    let Some(alloc) = (0..start).rev().find(|&i| {
        let (uses, defs) = op_use_def(fa.insts[i].op, fa.meta.num_regs);
        uses.contains(output) || defs.contains(output)
    }) else {
        return false;
    };
    if !matches!(fa.insts[alloc].op, NewObjectWithBuffer { dst, .. } | NewObject { dst, .. } if dst == output)
    {
        return false;
    }
    let window = fa.insts[alloc].pc + 1..fa.insts[end].pc;
    fa.insts.iter().enumerate().all(|(i, inst)| {
        (alloc..end).contains(&i) || inst.op.jump_target().is_none_or(|pc| !window.contains(&pc))
    })
}

fn recognize(fa: &FuncAnalysis, start: usize) -> Option<Projection> {
    if !matches!(fa.insts[start].op, Mov { .. })
        || fa.start != Start::Entry
        || !fa.handlers.is_empty()
    {
        return None;
    }
    let ops = &fa.insts[start..];
    let mut iter = ops.iter().map(|inst| inst.op).peekable();
    let Mov {
        dst: copy,
        src: source,
    } = iter.next()?
    else {
        return None;
    };
    let JNullish { cond, target: exit } = iter.next()? else {
        return None;
    };
    // Object.assign(x) converts its sole argument to an object. ForInKeys
    // snapshots enumerable strings. Neither builtin is loaded from a global.
    let CallBuiltin {
        dst: obj,
        bid: 14,
        base,
        argc: 1,
    } = iter.next()?
    else {
        return None;
    };
    let CallBuiltin {
        dst: keys,
        bid: 568,
        base: boxed,
        argc: 1,
    } = iter.next()?
    else {
        return None;
    };
    let GetLength {
        dst: len,
        obj: array,
    } = iter.next()?
    else {
        return None;
    };
    let LoadZero(index) = iter.next()? else {
        return None;
    };
    let JLessN { a, b, target: body } = iter.next()? else {
        return None;
    };
    let (Jmp { target } | Jmp32 { target }) = iter.next()? else {
        return None;
    };
    let mut persistent = RegSet::EMPTY;
    for reg in [obj, keys, len, index] {
        persistent.insert(reg);
    }
    if copy != cond
        || copy != base
        || boxed != obj
        || array != keys
        || a != index
        || b != len
        || target != exit
        || persistent.len() != 4
        || ops.get(8)?.pc != body
    {
        return None;
    }
    let GetByVal {
        dst: element,
        obj: list,
        key: pos,
    } = iter.next()?
    else {
        return None;
    };
    let In {
        dst: present,
        key: test,
        obj: holder,
    } = iter.next()?
    else {
        return None;
    };
    let JFalse {
        cond,
        target: latch,
    } = iter.next()?
    else {
        return None;
    };
    let Mov { dst: key, src } = iter.next()? else {
        return None;
    };
    if list != keys
        || pos != index
        || test != element
        || present == element
        || holder != obj
        || cond != present
        || src != element
    {
        return None;
    }
    // @ref LLP 0037.000#222 — early-lexical reads test the binding against
    // an identity sentinel. Take the normal edge only after proving it.
    let distinct = if let Some(&JStrictNeq { a, b, target }) = iter.peek() {
        iter.next();
        let ThrowError { .. } = iter.next()? else {
            return None;
        };
        if fa.insts.get(fa.insts.len() - iter.len())?.pc != target {
            return None;
        }
        Some((a, b))
    } else {
        None
    };
    let capture = if let Some(&GetByIdx { dst, obj, idx }) = iter.peek() {
        iter.next();
        Some((dst, obj, idx))
    } else {
        None
    };
    let CallProp2 {
        dst,
        obj: receiver,
        a0,
        a1,
        atom: method,
        ic,
    } = iter.next()?
    else {
        return None;
    };
    let JFalse { cond, target } = iter.next()? else {
        return None;
    };
    if receiver == key || dst == key || a0 != source || a1 != key || cond != dst || target != latch
    {
        return None;
    }
    let (predicate, index_in_cell) = match capture {
        Some((reg, cell, idx)) if receiver == reg => (cell, Some(idx)),
        Some(_) => return None,
        None => (receiver, None),
    };
    let mut skips = Vec::new();
    while let Some(&LoadStr { dst, sid }) = iter.peek() {
        iter.next();
        let JStrictEq { a, b, target } = iter.next()? else {
            return None;
        };
        if skips.len() >= 16
            || dst == key
            || target != latch
            || ![(key, dst), (dst, key)].contains(&(a, b))
        {
            return None;
        }
        skips.push(sid);
    }
    let GetByVal {
        dst,
        obj: input,
        key: read,
    } = iter.next()?
    else {
        return None;
    };
    let PutByVal {
        obj: output,
        key: write,
        val,
    } = iter.next()?
    else {
        return None;
    };
    let IncAndJLessN { ra, rb, target } = iter.next()? else {
        return None;
    };
    let end = fa.insts.len() - iter.len();
    if input != source
        || read != key
        || write != key
        || dst == key
        || val != dst
        || ra != index
        || rb != len
        || target != body
        || fa.insts[end - 1].pc != latch
        || fa.insts.get(end)?.pc != exit
        || source == output
        || predicate == output
    {
        return None;
    }
    // No iteration can change the inputs or loop-carried registers.
    // Any temporary observable after the loop requires the ordinary lowering.
    let mut written = RegSet::EMPTY;
    for i in start..end {
        let defs = op_use_def(fa.insts[i].op, fa.meta.num_regs).1;
        if i >= start + 8 && i != end - 1 && !defs.intersect(persistent).is_empty() {
            return None;
        }
        written.union_with(defs);
    }
    if distinct.is_some_and(|(a, b)| written.contains(a) || written.contains(b))
        || [source, predicate, output]
            .iter()
            .any(|&r| written.contains(r))
        || !written.intersect(fa.live_in[end]).is_empty()
        || !private_output(fa, start, end, output)
    {
        return None;
    }
    Some(Projection {
        source,
        output,
        predicate,
        distinct,
        index: index_in_cell,
        method,
        ic,
        skips,
        exit,
    })
}

// @ref LLP 0037.000#102 — fuse a presence check, own check and read without
// removing the snapshot that survives mutation, throw, allocation or pause.
pub(super) struct OwnedRead {
    holder: u8,
    source: u8,
    current: u8,
    predicate: u8,
    atom: u16,
    ic: u8,
    present: u8,
    key: u8,
    owned: u8,
    value: u8,
    resume: usize,
}

pub(super) fn owned_read(ctx: &EmitCtx<'_>, start: usize) -> Option<OwnedRead> {
    let fa = ctx.fa;
    let mut ops = fa.insts[start..].iter().map(|inst| inst.op);
    let In {
        dst: present,
        key: current,
        obj: holder,
    } = ops.next()?
    else {
        return None;
    };
    let JFalse {
        cond: first,
        target: skip,
    } = ops.next()?
    else {
        return None;
    };
    let Mov { dst: key, src } = ops.next()? else {
        return None;
    };
    let CallProp2 {
        dst: owned,
        obj: predicate,
        a0: source,
        a1,
        atom,
        ic,
    } = ops.next()?
    else {
        return None;
    };
    let JFalse {
        cond: second,
        target,
    } = ops.next()?
    else {
        return None;
    };
    let GetByVal {
        dst: value,
        obj,
        key: read,
    } = ops.next()?
    else {
        return None;
    };
    let resume = start + 6;
    if fa.start != Start::Entry
        || !fa.handlers.is_empty()
        || skip != target
        || skip < fa.insts.get(resume)?.pc
        || first != present
        || second != owned
        || src != current
        || key != a1
        || source != obj
        || read != key
        || [current, source, predicate].contains(&present)
        || [source, predicate].contains(&key)
        || [source, key].contains(&owned)
        || [holder, source, current, predicate]
            .iter()
            .any(|r| ctx.lazy.contains_key(r))
        || !ctx
            .feedback?
            .mono_calls
            .values()
            .any(|&(id, hits)| id == fa.fn_id && hits >= u64::from(fa.meta.code_len))
    {
        return None;
    }

    Some(OwnedRead {
        holder, source, current, predicate, atom, ic, present, key, owned, value, resume,
    })
}

fn include_helpers(helpers: &mut String) {
    if !helpers.contains("static int ibex_aot_project_fields(") {
        helpers.push_str(include_str!("project_fields.c"));
    }
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    start: usize,
    resumes: &mut std::collections::BTreeSet<usize>,
) {
    if matches!(ctx.fa.insts[start].op, In { .. }) {
        let Some(OwnedRead {
            holder, source, current, predicate, atom, ic, present, key, owned, value, resume,
        }) = owned_read(ctx, start) else { return };
        include_helpers(helpers);
        resumes.insert(resume);
        let _ = writeln!(out, "    {{ uint64_t field;
        if (r{holder} == r{source} && ibex_aot_read_owned(vm, cage, r{source}, r{current}, r{predicate}, {atom}u, &ics[{ic}u], &field)) {{
            r{present} = ETAG_TRUE; r{key} = r{current}; r{owned} = ETAG_TRUE; r{value} = field;");
        ctx.reset_after_region(out);
        let _ = writeln!(out, "            goto restore_record_{resume}; }} }}");
        return;
    }
    let Some(p) = recognize(ctx.fa, start) else {
        return;
    };
    if let Some((a, b)) = p.distinct {
        if ctx.lazy.contains_key(&a) || ctx.lazy.contains_key(&b) {
            return;
        }
        let _ = writeln!(
            out,
            "    if ((r{a}&PTAG_MASK)==PTAG_OBJECT && r{a}!=r{b}) {{"
        );
    }
    include_helpers(helpers);
    let index = p.index.map_or(-1, i32::from);
    let mut skips = String::from("NULL");
    if !p.skips.is_empty() {
        skips = String::from("(const uint32_t[]){");
        for sid in &p.skips {
            let _ = write!(skips, "vm->mod_strings[{sid}u],");
        }
        skips.push('}');
    }
    let _ = writeln!(
        out,
        "    if (ibex_aot_project_fields(vm, cage, r{}, r{}, r{}, {index}, {}u, &ics[{}u], {skips}, {}u, &budget)) {{",
        p.source,
        p.output,
        p.predicate,
        p.method,
        p.ic,
        p.skips.len()
    );
    ctx.reset_after_region(out);
    let _ = writeln!(out, "        goto L_pc_{}; }}", p.exit);
    if p.distinct.is_some() {
        out.push_str("    }\n");
    }
}
