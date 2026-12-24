//! Bytecode regions admitted independently of the caller's native entry.
use ibex_bc::ModuleView;
use ibex_vm::abi::AotEditRow;

pub fn find(view: &ModuleView<'_>, fn_id: u32) -> Option<(&'static str, AotEditRow)> {
    if let Some(row) = crate::edit_distance::find(view, fn_id) {
        let inner = AotEditRow {
            fn_id,
            pc: row.pc,
            column: row.column,
            limit: row.limit,
            minimum: row.minimum,
            matrix: row.matrix,
            previous: row.previous,
            current: row.current,
            query: row.query,
            letter: row.letter,
            global_ic: row.global_ic,
            method_ic: row.method_ic,
            reserved: [0; 2],
        };
        return Some(band(view, inner).unwrap_or(("byte_edit_distance_row", inner)));
    }
    // @ref LLP 0037.000#47 — re-entry must not observe any virtual iterator,
    // comparison temporaries or the bypassed call results, even via handlers.
    let (row, omitted) = AotEditRow::map_prefix_candidate(view, fn_id)?;
    let fa = crate::analyze::analyze_function(view, fn_id).ok()?;
    let resume = row.pc as usize + usize::from(row.reserved[0]);
    dead_at(&fa, resume, omitted)?;
    // @ref LLP 0037.000#117 — a chain rejoins at the same live boundary.
    let kind = if row.is_map_chain() {
        "map_prefix_chain"
    } else {
        "map_prefix_descent"
    };
    Some((kind, row))
}

// @ref LLP 0037.000#94 — the ordinary exit tests the untruncated minimum.
// All other temporary definitions must be dead, even through a handler.
fn band(view: &ModuleView<'_>, inner: AotEditRow) -> Option<(&'static str, AotEditRow)> {
    let (row, resume) = inner.edit_band(view)?;
    let f = crate::analyze::analyze_function(view, row.fn_id).ok()?;
    let start = *f.pc_to_idx.get(&(row.pc as usize))?;
    let end = *f.pc_to_idx.get(&(inner.pc as usize))?;
    let mut omitted = crate::analyze::RegSet::EMPTY;
    for inst in &f.insts[start + 2..end] {
        omitted.union_with(crate::analyze::op_use_def(inst.op, f.meta.num_regs).1);
    }
    omitted.remove(row.minimum);
    dead_at(&f, resume, omitted.iter().collect())?;
    let kind = if row.is_edit_scan() {
        "byte_edit_distance_scan"
    } else {
        "byte_edit_distance_band"
    };
    Some((kind, row))
}

// Ordinary AOT liveness conservatively treats IterNext as reading its prior
// result. Follow its two outgoing edges separately for a virtual register.
// On exhaustion or throw the old value survives. On success it is overwritten.
fn dead_at(fa: &crate::analyze::FuncAnalysis, resume: usize, omitted: Vec<u8>) -> Option<()> {
    use crate::analyze::{DecodedOp::*, RegSet, op_use_def};
    let mut initial = RegSet::EMPTY;
    for r in omitted {
        initial.insert(r);
    }
    let mut seen = vec![RegSet::EMPTY; fa.insts.len()];
    let mut pending = vec![(*fa.pc_to_idx.get(&resume)?, initial)];
    while let Some((i, mut missing)) = pending.pop() {
        missing = missing.intersect(*fa.live_in.get(i)?).difference(seen[i]);
        if missing.is_empty() {
            continue;
        }
        seen[i].union_with(missing);
        let inst = &fa.insts[i];
        let op = inst.op;
        // A non-throwing LoadTrue arms the generated iterator cleanup handler.
        if !matches!(op, LoadTrue(_) | LoadFalse(_)) {
            for h in &fa.handlers {
                if (h.try_start as usize..h.try_end as usize).contains(&inst.pc) {
                    let mut on_throw = missing;
                    on_throw.remove(h.exc_reg.try_into().ok()?);
                    pending.push((*fa.pc_to_idx.get(&(h.handler_pc as usize))?, on_throw));
                }
            }
        }
        if let IterNext {
            iter,
            next,
            dst,
            target,
        } = op
        {
            if missing.contains(iter) || missing.contains(next) {
                return None;
            }
            pending.push((*fa.pc_to_idx.get(&target)?, missing));
            missing.remove(dst);
            pending.push((i + 1, missing));
            continue;
        }
        let (uses, defs) = op_use_def(op, fa.meta.num_regs);
        if !uses.intersect(missing).is_empty() {
            return None;
        }
        missing = missing.difference(defs);
        if let Some(pc) = op.jump_target() {
            pending.push((*fa.pc_to_idx.get(&pc)?, missing));
        }
        if !matches!(
            op,
            Jmp { .. } | Jmp32 { .. } | Ret(_) | RetUndef | Throw(_) | ThrowError { .. }
        ) {
            pending.push((i + 1, missing));
        }
    }
    Some(())
}

// @ref LLP 0037.000.000#3 — use a verified operation in both backends.
// The private window has no untracked roots across collection. The VM
// helpers stop before a guest call, allocation or suspension.
use crate::analyze::{DecodedOp, FuncAnalysis, Start, analyze_function};
use crate::emit::EmitCtx;
use std::collections::BTreeSet;
use std::fmt::Write;

// @ref LLP 0037.000#183 — let the C backend fold verified operands
// independently of the column recurrence and iterator transition.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Shared,
    Fold,
    Columns,
    Cursor,
}

impl Link {
    fn selected() -> Self {
        match std::env::var("IBEX_AOT_IBEX4_LINK").as_deref() {
            Ok("fold") => Self::Fold,
            Ok("columns") => Self::Columns,
            Ok("cursor") => Self::Cursor,
            _ => Self::Shared,
        }
    }
}

pub(crate) struct Window {
    row: AotEditRow,
    targets: BTreeSet<usize>,
    fixed: bool,
}

impl Window {
    pub(crate) fn plan(ctx: &EmitCtx<'_>, helpers: &mut String) -> Option<Self> {
        let f = ctx.fa;
        if !f.has_loops
            || !f.needs_budget
            || !f.needs_ics
            || !f.needs_fm
            || f.start != Start::Entry
            || f.fn_id == ctx.view.header.entry_func
        {
            return None;
        }
        let (_, row) = find(ctx.view, f.fn_id)?;
        let mut targets = BTreeSet::new();
        let pc = row.pc as usize;
        let inner = pc + row.reserved[0] as usize;
        let at = |pc| f.pc_to_idx.get(&pc).copied();
        let branch = |i: usize| f.insts.get(i)?.op.jump_target();
        if row.is_map_prefix() {
            targets.insert(inner);
        } else if row.is_edit_band() {
            // The verifier checked the exact alternatives returned by
            // ibex_edit_band. Recover their instruction boundaries again
            // from the decoded graph, before emitting any native edge.
            let resume = branch(at(inner)? + 1)?;
            targets.insert(resume);
            if row.is_edit_scan() {
                let check = branch(at(resume)? + 2)?;
                let arm = branch(at(check)? + 1)?;
                let step = at(arm)? + 1;
                let DecodedOp::IterNext { target, .. } = f.insts.get(step)?.op else {
                    return None;
                };
                targets.insert(f.insts[step].pc);
                targets.insert(target);
                targets.insert(branch(step + 2)?);
            }
        } else {
            return None;
        }
        if at(pc).is_none() || targets.iter().any(|&p| at(p).is_none() || pc == p) {
            return None;
        }
        let link = Link::selected();
        headers(helpers, link);
        let fixed = link != Link::Shared && f.meta.code_len <= 4096;
        Some(Self {
            row,
            targets,
            fixed,
        })
    }

    pub(crate) fn emit(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) {
        let f = ctx.fa;
        let pc = f.insts[i].pc;
        if self.targets.contains(&pc) {
            writeln!(out, "linked_resume_{pc}: ;").unwrap();
        }
        let r = self.row;
        if pc != r.pc as usize {
            return;
        }
        writeln!(out,"    {{ static const struct AotEditRow row={{{},{},{},{},{},{},{},{},{},{},{},{},{{{},{}}}}};",
            r.fn_id,r.pc,r.column,r.limit,r.minimum,r.matrix,r.previous,r.current,r.query,r.letter,r.global_ic,r.method_ic,r.reserved[0],r.reserved[1]).unwrap();
        // Decode skipped captures if the helper could see one. Frame-backed
        // activations already have the correct physical register numbering.
        if ctx.frame_backed {
            out.push_str("    uint64_t *window=fp->regs;\n");
        } else {
            out.push_str(&crate::lazy_captures::decode(ctx.fa, ctx.lazy, &f.insts));
            out.push_str("    uint64_t window[]={");
            for reg in 0..f.meta.num_regs {
                write!(out, "r{reg},").unwrap();
            }
            out.push_str("};\n");
        }
        if r.is_map_prefix() {
            let resume = pc + r.reserved[0] as usize;
            out.push_str("    uint32_t spent=ibex_map_prefix(vm,&row,window,ics,budget);\n    if (spent) { budget-=spent-1u;\n");
            if !ctx.frame_backed {
                for reg in [r.column, r.matrix] {
                    writeln!(out, "        r{reg}=window[{reg}];").unwrap();
                }
            }
            ctx.reset_after_region(out);
            writeln!(out, "        goto linked_resume_{resume};").unwrap();
        } else {
            // The linked bytecode is exact. Supply only the control and
            // operand stream as a constant. Keys, views, methods and the
            // iterator are still loaded at their bytecode effects.
            let base = if self.fixed {
                let code = ctx.view.function_code(&f.meta).expect("verified function");
                out.push_str("    static const uint8_t linked_ops[]={");
                for byte in code {
                    write!(out, "{byte},").unwrap();
                }
                out.push_str("};\n");
                "linked_ops"
            } else {
                "fm->code"
            };
            writeln!(out,"    const uint8_t *done=ibex_edit_band(vm,&row,{base}+{pc}u,window,ics,&budget);\n    if (done) {{").unwrap();
            ctx.reset_after_region(out);
            writeln!(out, "        switch (done-{base}) {{").unwrap();
            for target in &self.targets {
                writeln!(out, "        case {target}:").unwrap();
                if !ctx.frame_backed {
                    for reg in f.live_in[f.pc_to_idx[target]].iter() {
                        writeln!(out, "            r{reg}=window[{reg}];").unwrap();
                    }
                }
                writeln!(out, "            goto linked_resume_{target};").unwrap();
            }
            out.push_str("        default: __builtin_trap();\n        }\n");
        }
        out.push_str("    } }\n");
    }
}

fn headers(out: &mut String, link: Link) {
    use ibex_bc::Opcode::*;
    out.push_str("\n#ifndef IBEX_AOT_SHARED_REGIONS\n#define IBEX_AOT_SHARED_REGIONS\n");
    out.push_str(include_str!("../../ibex-vm/src/dispatch_edit_descriptor.h"));
    out.push_str(include_str!("../../ibex-vm/src/dispatch_edit_distance.h"));
    if link != Link::Shared {
        out.push_str("#define IBEX_LINK_OPERANDS 1\n");
    }
    out.push_str(include_str!("../../ibex-vm/src/dispatch_map_prefix.h"));
    out.push_str("\n#undef IBEX_TRY_MAP_PREFIX\n");
    let widths = [
        ("GET_BY_VAL", GetByVal),
        ("JLESS8", JLess8),
        ("GT", Gt),
        ("JFALSE8", JFalse8),
        ("JTRUE", JTrue),
        ("LOAD_TRUE", LoadTrue),
        ("ITER_NEXT", IterNext),
        ("LOAD_FALSE", LoadFalse),
        ("MOV", Mov),
        ("LOAD_ZERO", LoadZero),
        ("GET_LENGTH", GetLength),
    ];
    for (name, op) in widths {
        writeln!(out, "#define OP_LEN_{name} {}u", op.byte_len()).unwrap();
    }
    if link == Link::Cursor {
        out.push_str("#define IBEX_INLINE_ITER_NEXT 1\n");
        out.push_str(include_str!("../../ibex-vm/src/dispatch_iter_next.inc.c"));
        out.push_str("\n#undef IBEX_INLINE_ITER_NEXT\n");
    } else {
        out.push_str("#define ibex_dispatch_iter_next ibex_try_iter_next_raw\n");
    }
    if matches!(link, Link::Columns | Link::Cursor) {
        out.push_str(include_str!("linked/columns.c"));
        out.push_str("#define IBEX_BAND_COLUMNS ib4_columns\n");
    }
    if link == Link::Cursor {
        match std::env::var("IBEX_AOT_IBEX4_REJECTIONS").as_deref() {
            Ok("span") => out.push_str("#define IBEX_BAND_REJECTIONS 1\n"),
            Ok("check") => out.push_str("#define IBEX_BAND_REJECTIONS 2\n"),
            _ => {}
        }
    }
    out.push_str(include_str!("../../ibex-vm/src/dispatch_edit_band.h"));
    out.push_str("\n#undef IBEX_BAND_REJECTIONS\n");
    out.push_str("\n#undef IBEX_BAND_COLUMNS\n");
    out.push_str("\n#undef ibex_dispatch_iter_next\n");
    if link != Link::Shared {
        out.push_str("#undef IBEX_LINK_OPERANDS\n");
    }
    for (name, _) in widths {
        writeln!(out, "#undef OP_LEN_{name}").unwrap();
    }
    out.push_str("#endif\n");
}

pub mod iterator;
mod steps;
pub mod turns;
pub(crate) use steps::Steps;
pub const GUARDS: &str = include_str!("linked/guards.h");

/// A bounded activation with unique inline caches and no local handler.
pub fn analyze(view: &ModuleView<'_>, id: u32) -> Result<FuncAnalysis, String> {
    analyze_region(view, id, false, false)
}

// A default parameter can change Function.length without changing the
// call frame. Never extend this exception to FUNC_FLAG_NEEDS_ARGC.
fn analyze_region(
    view: &ModuleView<'_>,
    id: u32,
    lengths: bool,
    handlers: bool,
) -> Result<FuncAnalysis, String> {
    let m = view.function_meta(id).ok_or("no such function")?;
    let mut allowed = ibex_bc::FUNC_FLAG_NO_PROTOTYPE | ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR;
    if lengths && m.flags & ibex_bc::FUNC_FLAG_HAS_SPEC_LENGTH != 0 {
        allowed |=
            ibex_bc::FUNC_FLAG_HAS_SPEC_LENGTH | (u16::MAX << ibex_bc::FUNC_SPEC_LENGTH_SHIFT);
    }
    if (!handlers && m.exc_count != 0)
        || m.flags & !allowed != 0
        || m.num_regs > 128
        || m.code_len > 8192
    {
        return Err(format!("unsupported activation for fn#{id}"));
    }
    let code = view.function_code(&m).ok_or("no function body")?;
    let ops = ibex_bc::decode::decode_all(code).map_err(|e| e.to_string())?;
    if !ibex_bc::decode::distinct_inline_caches(code, &ops) {
        return Err("shared inline cache".into());
    }
    analyze_function(view, id)
}
