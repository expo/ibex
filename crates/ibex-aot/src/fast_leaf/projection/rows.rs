//! @ref LLP 0037.000#55 — retire packed writes only at a paid loop backedge.
//! A failed row falls through to the real bytecode header with the last
//! successful index. Earlier rows may already have changed the input.
mod reduction;
mod sparse;
use super::{Graph, dead, eligible, pair};
use crate::analyze::{DecodedOp::*, RegSet, analyze_function, op_use_def};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, helpers: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if let Some(code) = plan(ctx, top) {
        helpers.push_str(include_str!("rows.c"));
        out.push_str(&code);
    }
}

// @ref LLP 0037.000#250 — the general loop can consume a
// backedge before the checked projection at the same header.
pub(crate) fn claims(ctx: &EmitCtx<'_>, top: usize) -> bool {
    ctx.feedback.is_none()
        && ctx.fa.cfg_label_pcs.contains(&ctx.fa.insts[top].pc)
        && plan(ctx, top).is_some()
}

fn plan(ctx: &EmitCtx<'_>, top: usize) -> Option<String> {
    let fa = ctx.fa;
    let code = &fa.insts;
    let GetLength {
        dst: len,
        obj: source,
    } = code[top].op
    else {
        return None;
    };
    if ctx.frame_backed || !crate::emit::loop_fast::distinct_sites(fa) {
        return None;
    }
    // @ref LLP 0037.000#244 — an origin proposes the child to lower.
    // The header still checks the actual closure before the first row.
    if ctx.feedback.is_none()
        && (!cfg!(feature = "linked-regions")
            || std::env::var("IBEX_AOT_IBEX4_PROJECTION").as_deref() != Ok("rows")
            || ctx.origins.is_none_or(|targets| targets.is_empty()))
    {
        return None;
    }
    let (JLess {
        a: index,
        b,
        target,
    }
    | JLessN {
        a: index,
        b,
        target,
    }) = code.get(top + 1)?.op
    else {
        return None;
    };
    if b != len
        || index == len
        || target != code.get(top + 3)?.pc
        || !matches!(code[top + 2].op, Jmp { .. } | Jmp32 { .. })
    {
        return None;
    }
    let back = (top + 4..code.len().min(top + 66))
        .find(|&j| matches!(code[j].op,Jmp{target}|Jmp32{target} if target==code[top].pc))?;
    let inc = back - 1;
    if code[inc].op
        != (AddI8N {
            dst: index,
            src: index,
            imm: 1,
        })
    {
        return None;
    }
    let mut commit = inc;
    let mut writes = RegSet::EMPTY;
    while commit > top + 3 {
        let PutByVal { obj, key, .. } = code[commit - 1].op else {
            break;
        };
        if key != index {
            return None;
        }
        writes.insert(obj);
        commit -= 1;
    }
    let mut p = Plan {
        ctx,
        top,
        commit,
        index,
        arrays: writes,
        callees: RegSet::EMPTY,
        body: String::new(),
        probes: String::new(),
    };
    p.arrays.insert(source);
    let mut read = RegSet::EMPTY;
    let mut modified = RegSet::EMPTY;
    for i in &code[top..inc] {
        let (uses, defs) = op_use_def(i.op, fa.meta.num_regs);
        read.union_with(uses);
        modified.union_with(defs);
    }
    if modified.contains(index) || ctx.lazy.keys().any(|&r| read.contains(r)) {
        return None;
    }
    if ctx.feedback.is_some()
        && writes.is_empty()
        && let Some(fold) = reduction::emit(&p, source, len, modified)
    {
        return Some(fold);
    }
    let mut j = top + 3;
    while j < commit {
        let pc = code[j].pc;
        writeln!(p.body, "row_{top}_{pc}: ;").ok()?;
        j = p.lower(j)?;
    }
    if !modified.intersect(p.arrays.union(p.callees)).is_empty()
        || p.arrays.union(p.callees).contains(index)
        || p.callees.is_empty()
    {
        return None;
    }
    let mut s=format!("    {{ double start = u64_to_f64(r{index});
    if (vm->gc_stress || (r{index} >> 63) || !(start >= 0.0 && start < 4294967295.0) || (double)(uint32_t)start != start) goto stop_rows_{top};
    uint32_t pos = (uint32_t)start;\n");
    for a in p.arrays.iter() {
        writeln!(
            s,
            "    PackedRows rows{a}; if (!row_view(cage,r{a},{},&rows{a})) goto stop_rows_{top};",
            u8::from(writes.contains(a))
        )
        .ok()?;
    }
    s.push_str(&p.probes);
    writeln!(
        s,
        "    for (; pos < rows{source}.length && budget > 1u; ++pos) {{
        uint32_t cost=1;"
    )
    .ok()?;
    for r in read.union(modified).iter() {
        if r == len {
            writeln!(
                s,
                "        uint64_t w{r}=f64_to_u64((double)rows{source}.length);"
            )
            .ok()?;
        } else if r == index {
            writeln!(s, "        uint64_t w{r}=f64_to_u64((double)pos);").ok()?;
        } else if fa.live_in[top].contains(r) {
            writeln!(s, "        uint64_t w{r}=r{r};").ok()?;
        } else {
            writeln!(s, "        uint64_t w{r}=ETAG_UNDEFINED;").ok()?;
        }
    }
    s.push_str(&p.body);
    writeln!(s, "row_{top}_{}: ;", code[commit].pc).ok()?;
    for (k, i) in code[commit..inc].iter().enumerate() {
        let PutByVal { obj, val, .. } = i.op else {
            return None;
        };
        writeln!(
            s,
            "        uint32_t sv{k}; if (!row_can_store(&rows{obj},pos,w{val},&sv{k})) break;"
        )
        .ok()?;
    }
    // Every store, including a write back to the input, happens after
    // the last read and all guards. Preserve original store order.
    for (k, i) in code[commit..inc].iter().enumerate() {
        let PutByVal { obj, .. } = i.op else {
            return None;
        };
        writeln!(s, "        row_store(vm,cage,&rows{obj},pos,sv{k});").ok()?;
    }
    for r in modified.intersect(fa.live_in[top]).iter() {
        writeln!(s, "        r{r}=w{r};").ok()?;
    }
    writeln!(
        s,
        "        budget-=cost; r{index}=f64_to_u64((double)(pos+1u));\n    }}\nstop_rows_{top}: ;"
    )
    .ok()?;
    for slot in 0..ctx.cse.num_slots {
        writeln!(s, "    _cse_hdr_{slot}=0;").ok()?;
    }
    s.push_str("    }\n");
    Some(s)
}

struct Plan<'a> {
    ctx: &'a EmitCtx<'a>,
    top: usize,
    commit: usize,
    index: u8,
    arrays: RegSet,
    callees: RegSet,
    probes: String,
    body: String,
}
impl Plan<'_> {
    fn lower(&mut self, j: usize) -> Option<usize> {
        let f = self.ctx.fa;
        let ins = &f.insts[j];
        let top = self.top;
        let branch = |target| {
            let k = *f.pc_to_idx.get(&target)?;
            (k > j && k <= self.commit).then(|| format!("goto row_{top}_{target};"))
        };
        let s = match ins.op {
            GetByVal { dst, obj, key } if key == self.index => {
                self.arrays.insert(obj);
                format!("if (!row_read(cage,&rows{obj},pos,&w{dst})) break;")
            }
            Call2 { callee, a0, a1, .. } => {
                let pair = pair(f, j)?;
                if j + 4 > self.commit
                    || !dead(f, &pair)
                    || f.insts[j + 1..j + 4]
                        .iter()
                        .any(|i| f.cfg_label_pcs.contains(&i.pc))
                {
                    return None;
                }
                let id = if let Some(profile) = self.ctx.feedback {
                    profile.mono_callee(f.fn_id, ins.pc, ins.len)?
                } else {
                    *self.ctx.origins?.get(&(f.fn_id, ins.pc))?
                };
                if !self.ctx.hints.compiled_fns.contains(&id) {
                    return None;
                }
                let child = analyze_function(self.ctx.view, id).ok()?;
                if !eligible(&child) {
                    return None;
                }
                let mut graph = Graph {
                    view: self.ctx.view,
                    child: &child,
                    pair: &pair,
                    remaining: 16,
                    row: Some(top),
                };
                let expr = graph
                    .path(0, 3)?
                    .replace("MISS", &format!("goto stop_rows_{top}"));
                self.callees.insert(callee);
                let prefix = self.ctx.prefix;
                let n = child.meta.num_regs;
                writeln!(self.probes,"    const FuncExecMeta *item{j}=&vm->funcs[{id}u];
    if ((r{callee} & PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{callee}]!=CELL_CLOSURE ||
        rd_u32(cage+(uint32_t)r{callee}+4)!={id}u ||
        rd_u32(cage+(uint32_t)r{callee}+OFF_CL_MOD_ID)!=vm->cur_module_id ||
        !item{j}->code || item{j}->aot_fn!={prefix}_fn_{id} || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
        fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{n}u) goto stop_rows_{top};").ok()?;
                sparse::emit(self, &graph, j);
                writeln!(self.body,"        {{ if (budget<=cost+1u) break; const FuncExecMeta *leaf=item{j}; uint64_t v[{n}]; v[0]=w{a0}; v[1]=w{a1}; {expr} }}").ok()?;
                return Some(j + 4);
            }
            JTrue { cond, target } => {
                format!("if (inline_truthy(vm,cage,w{cond})) {}", branch(target)?)
            }
            JFalse { cond, target } => {
                format!("if (!inline_truthy(vm,cage,w{cond})) {}", branch(target)?)
            }
            Jmp { target } | Jmp32 { target } => branch(target)?,
            Neq { dst, a, b } => format!(
                "if (w{b}!=ETAG_NULL) break; w{dst}=(w{a}==ETAG_NULL || w{a}==ETAG_UNDEFINED)? ETAG_FALSE:ETAG_TRUE;"
            ),
            Mov { dst, src } => format!("w{dst}=w{src};"),
            LoadNull(r) => format!("w{r}=ETAG_NULL;"),
            LoadUndef(r) => format!("w{r}=ETAG_UNDEFINED;"),
            LoadTrue(r) => format!("w{r}=ETAG_TRUE;"),
            LoadFalse(r) => format!("w{r}=ETAG_FALSE;"),
            _ => return None,
        };
        writeln!(self.body, "        {s}").ok()?;
        Some(j + 1)
    }
}
