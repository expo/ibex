//! @ref LLP 0004#indexed-buffer-walks — keep checked storage across calls
//! until the next frame, callback or budget boundary.
use super::*;
mod exact;
use exact::Exact;

// Starting just after a returned call, compute the next call's register file
// privately. The only observable operations before publication are checked
// reads through the views we already hold. A miss replays this suffix only.
fn continuation(
    ctx: &EmitCtx<'_>,
    site: usize,
    dst: u8,
    arrays: &BTreeMap<u8, u8>,
    callee: u8,
    back: usize,
    exact: Option<&Exact>,
) -> Option<(RegSet, String)> {
    let fa = ctx.fa;
    let IncAndJLessN { target, ra, rb } = fa.insts[back].op else {
        return None;
    };
    let top = *fa.pc_to_idx.get(&target)?;
    if top > site || back - top > 32 || ra == rb {
        return None;
    }
    let mut written = RegSet::EMPTY;
    let mut inputs = RegSet::EMPTY;
    let mut code = String::new();
    written.insert(dst);
    for i in (site + 1..=back).chain(top..site) {
        let op = fa.insts[i].op;
        let (mut uses, defs) = op_use_def(op, fa.meta.num_regs);
        let stmt = match op {
            LoadZero(d) => format!("q{d} = 0.0"),
            LoadI8 { dst, imm } => format!("q{dst} = {imm}"),
            LoadI32 { dst, imm } => format!("q{dst} = {imm}"),
            Mov { dst, src } => format!("q{dst} = q{src}"),
            AddI8N { dst, src, imm } => format!("q{dst} = q{src} + ({imm})"),
            Add { dst, a, b } | AddN { dst, a, b } => format!("q{dst} = q{a} + q{b}"),
            Sub { dst, a, b } => format!("q{dst} = q{a} - q{b}"),
            Mul { dst, a, b } | MulN { dst, a, b } => format!("q{dst} = q{a} * q{b}"),
            BitAnd { dst, a, b } => format!("q{dst} = (double)(js_to_i32(q{a}) & js_to_i32(q{b}))"),
            BitAndI8N { dst, src, imm } => {
                format!("q{dst} = (double)(js_to_i32(q{src}) & (int32_t)({imm}))")
            }
            BitAndU16N { dst, src, imm } => {
                format!("q{dst} = (double)(js_to_i32(q{src}) & (int32_t)({imm}u))")
            }
            GetByVal { dst, obj, key } if obj != key && exact.is_some_and(|p| p.slot == key) => {
                uses.remove(obj);
                let r = arrays.get(&obj)?;
                let _ = writeln!(
                    code,
                    "        if ((uint64_t)next_slot >= len{r}) goto walk_done_{site};"
                );
                if exact.is_some_and(|x| x.floats.contains(*r)) {
                    format!("memcpy(&q{dst}, data{r} + (size_t)next_slot * 8u, 8)")
                } else {
                    format!(
                        "q{dst} = u64_to_f64({}_ta_hoist_load(data{r}, kind{r}, (uint32_t)next_slot))",
                        ctx.prefix
                    )
                }
            }
            GetByVal { dst, obj, key } if obj != key => {
                uses.remove(obj);
                let r = arrays.get(&obj)?;
                let _ = writeln!(
                    code,
                    "        if (!(q{key} >= 0.0 && q{key} < len{r}) || (uint32_t)q{key} != q{key}) goto walk_done_{site};"
                );
                format!(
                    "q{dst} = u64_to_f64({}_ta_hoist_load(data{r}, kind{r}, (uint32_t)q{key}))",
                    ctx.prefix
                )
            }
            IncAndJLessN { .. } if i == back => {
                format!("q{ra} += 1.0; if (!(q{ra} < q{rb})) goto walk_done_{site}")
            }
            _ => return None,
        };
        inputs.union_with(uses.difference(written));
        written.union_with(defs);
        let stmt = exact.and_then(|x| x.steps.get(&i)).unwrap_or(&stmt);
        let _ = writeln!(code, "        {stmt};");
    }
    let numbers = inputs.union(written);
    if numbers.contains(callee)
        || arrays
            .keys()
            .chain(ctx.lazy.keys())
            .any(|&r| numbers.contains(r))
    {
        return None;
    }
    let mut body = String::new();
    for r in numbers.iter() {
        if exact.is_some_and(|x| x.carry == Some(r)) {
            let _ = writeln!(body, "        double q{r} = carried_sum;");
        } else if inputs.contains(r) || r == dst {
            let _ = writeln!(body, "        double q{r} = u64_to_f64(r{r});");
        } else {
            let _ = writeln!(body, "        double q{r};");
        }
    }
    body += &code;
    for r in written.iter() {
        if exact.is_some_and(|x| x.carry == Some(r)) {
            let _ = writeln!(body, "        carried_sum = q{r};");
        } else if exact.is_some_and(|x| x.sum == Some(r)) {
            let _ = writeln!(body, "        memcpy(&r{r}, &q{r}, 8);");
        } else {
            let _ = writeln!(body, "        r{r} = f64_to_u64(q{r});");
        }
    }
    Some((inputs, body))
}

pub(crate) fn emit(
    ctx: &EmitCtx<'_>,
    site: usize,
    args: &[u8],
    hint: Option<u32>,
) -> Option<String> {
    let id = hint?;
    let fa = ctx.fa;
    if ctx.compact_calls
        || !fa.has_loops
        || ctx.has_frame_slots
        || fa.start != Start::Entry
        || !fa.handlers.is_empty()
        || !ctx.hints.compiled_fns.contains(&id)
    {
        return None;
    }
    let (dst, callee) = match fa.insts[site].op {
        Call2 { dst, callee, .. } | Call3 { dst, callee, .. } => (dst, callee),
        _ => return None,
    };
    // Resuming at PC zero must be equivalent to entering the child with
    // just its updated live arguments. Nothing can observe original arguments
    // or an uninitialized scratch register.
    let child = ctx.analyses.get(id as usize)?.as_ref()?;
    if !child.has_loops
        || child.insts.len() > 80
        || child.meta.num_params as usize != args.len()
        || child.meta.num_upvalues != 0
        || child.meta.flags
            & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || child.live_in[0].iter().any(|r| r as usize >= args.len())
    {
        return None;
    }
    let walk = plan(child).remove(&0)?;
    if walk.top != 0
        || walk.stores.is_empty()
        || !child.insts.iter().enumerate().any(|(i, inst)| {
            i < walk.stores[0].0 && matches!(inst.op, Ret(r) if walk.numbers.contains(r))
        })
    {
        return None;
    }
    let arrays = walk
        .arrays
        .iter()
        .map(|r| Some((*args.get(r as usize)?, r)))
        .collect::<Option<BTreeMap<_, _>>>()?;
    let back = (site + 1..fa.insts.len().min(site + 33))
        .find(|&i| fa.insts[i].op.jump_target().is_some())?;
    let (mut inputs, body) = continuation(ctx, site, dst, &arrays, callee, back, None)?;
    for r in walk.inputs.iter() {
        inputs.insert(*args.get(r as usize)?);
    }
    if inputs.contains(callee)
        || arrays.keys().any(|&r| inputs.contains(r))
        || args.iter().any(|r| ctx.lazy.contains_key(r))
    {
        return None;
    }
    let mut out = String::new();
    let prefix = ctx.prefix;
    let tag = fa.insts.len() + site;
    let regs = child.meta.num_regs;
    for (i, ar) in args.iter().enumerate() {
        let _ = writeln!(out, "      uint64_t walk_arg{i} = r{ar};");
    }
    let _ = writeln!(
        out,
        "      if (_cfid == {id}u && _cfm->aot_fn == {prefix}_fn_{id} && _nregs == {regs}u && !vm->gc_stress && vm->status == DISPATCH_OK && budget > 2u) {{ /* repeated indexed walk */"
    );
    for r in inputs.iter() {
        let _ = writeln!(
            out,
            "        if (r{r} >= FIRST_TAG_BITS) goto walk_end_{tag};"
        );
    }
    let index_arrays = walk.index_arrays(child);
    walk.emit_views(&mut out, prefix, tag, index_arrays, "walk_arg");
    // A failed seed guard still qualifies for the original repeated walk.
    // Both paths share the views. A partial child must leave the region.
    let exact = Exact::plan(fa, site, back, args, child, &walk);
    let mut paths = Vec::new();
    if let Some(plan) = &exact {
        let (_, specialized) = continuation(ctx, site, dst, &arrays, callee, back, Some(plan))?;
        paths.push((Some(plan), specialized));
    }
    paths.push((None, body));
    for (k, (plan, body)) in paths.into_iter().enumerate() {
        let exit = tag;
        let tag = tag + k * fa.insts.len();
        if let Some(plan) = plan {
            out.push_str(&plan.entry);
        } else if k != 0 {
            let _ = writeln!(out, "      walk_generic_{exit}: ;");
        }
        out.push_str("      {\n");
        let _ = writeln!(
            out,
            "        uint64_t walk_answer; unsigned calls = 0u;\n        walk_again_{tag}: --budget;"
        );
        // Both a partial child and a completed last call expose the
        // accumulator *before* the caller suffix. Canonicalize on escape.
        if let Some(r) = plan.and_then(|x| x.carry) {
            let _ = writeln!(out, "        r{r} = f64_to_u64(carried_sum);");
        }
        out.push_str("        {\n");
        for r in walk.inputs.iter() {
            let _ = writeln!(out, "        uint64_t r{r} = walk_arg{r};");
        }
        walk.emit_turns(
            &mut out,
            ctx,
            child,
            tag,
            index_arrays,
            plan.map(|x| x.child_index),
        );
        // Refund only entry, since the ordinary framed path charges it again.
        // Keep committed child backedges and leave the caller's inputs untouched.
        for r in walk.carried.iter() {
            let _ = writeln!(out, "        walk_arg{r} = r{r};");
        }
        let _ = writeln!(
            out,
            "        ++budget; goto walk_end_{exit}; }}\n        walk_return_{tag}: r{dst} = walk_answer; _called = 1;\n        if (budget <= 3u || ++calls >= 256u) goto walk_done_{site};"
        );
        out.push_str(&body);
        for (i, ar) in args.iter().enumerate() {
            if !walk.arrays.contains(i as u8) {
                let _ = writeln!(out, "        walk_arg{i} = r{ar};");
            }
        }
        let _ = writeln!(out, "        --budget; goto walk_again_{tag}; }}");
    }
    let _ = writeln!(out, "      }}\n      walk_end_{tag}: ;");
    Some(out)
}
