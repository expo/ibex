//! @ref LLP 0037.000#41 — inline a read-only call whose caller immediately
//! destructures an unobservable, fresh pair. A miss precedes every effect.

use crate::analyze::{DecodedOp::*, FuncAnalysis, analyze_function, op_use_def};
use crate::emit::EmitCtx;
use ibex_bc::ModuleView;
use std::fmt::Write;

pub(crate) mod rows;

struct Pair {
    result: u8,
    fields: [(u16, u8); 2],
    resume: usize,
}

fn pair(fa: &FuncAnalysis, i: usize) -> Option<Pair> {
    let [call, check, first, second, next] = fa.insts.get(i..i + 5)? else {
        return None;
    };
    let Call2 { dst, .. } = call.op else {
        return None;
    };
    let GetById {
        dst: x,
        obj: a,
        atom: left,
        ..
    } = first.op
    else {
        return None;
    };
    let GetById {
        dst: y,
        obj: b,
        atom: right,
        ..
    } = second.op
    else {
        return None;
    };
    if check.op != (RequireObject { src: dst })
        || dst != a
        || dst != b
        || x == dst
        || y == dst
        || x == y
    {
        return None;
    }
    Some(Pair {
        result: dst,
        fields: [(left, x), (right, y)],
        resume: next.pc,
    })
}

pub(crate) fn resume(out: &mut String, fa: &FuncAnalysis, i: usize) {
    if i >= 4
        && let Some(p) = pair(fa, i - 4)
    {
        let _ = writeln!(out, "L_pair_after_{}: ;", p.resume);
    }
}

// Normal liveness treats IterNext.dst as a use, conservatively keeping the
// old value live even when only the yielded-value path reads it. Follow the
// exhausted edge and all exception handlers before accepting a dead result.
fn dead(fa: &FuncAnalysis, p: &Pair) -> bool {
    let result = p.result;
    let mut todo = vec![p.resume];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(at) = todo.pop() {
        let Some(&idx) = fa.pc_to_idx.get(&at) else {
            return false;
        };
        if !fa.live_in[idx].contains(result) || !seen.insert(at) {
            continue;
        }
        let inst = &fa.insts[idx];
        for h in &fa.handlers {
            if h.try_start as usize <= at && at < (h.try_end as usize) && h.exc_reg != result as u16
            {
                todo.push(h.handler_pc as usize);
            }
        }
        if let IterNext {
            dst,
            iter,
            next,
            target,
        } = inst.op
            && dst == result
            && iter != result
            && next != result
        {
            todo.push(target);
            continue;
        }
        let (uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        if uses.contains(result) {
            return false;
        }
        if defs.contains(result) {
            continue;
        }
        if let Some(j) = inst.op.jump_target() {
            todo.push(j);
        }
        if !matches!(
            inst.op,
            Ret(_) | RetUndef | Jmp { .. } | Jmp32 { .. } | Throw(_) | ThrowError { .. }
        ) {
            todo.push(at + inst.len);
        }
    }
    true
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, index: usize, id: u32) {
    let Some(p) = pair(ctx.fa, index) else { return };
    let Call2 { a0, a1, .. } = ctx.fa.insts[index].op else {
        return;
    };
    if ctx.frame_backed || !dead(ctx.fa, &p) {
        return;
    }
    let Ok(child) = analyze_function(ctx.view, id) else {
        return;
    };
    if !eligible(&child) {
        return;
    }
    let mut graph = Graph {
        view: ctx.view,
        child: &child,
        pair: &p,
        remaining: 16,
        row: None,
    };
    let Some(code) = graph.path(0, 3) else { return };
    let prefix = ctx.prefix;
    let call = ctx.fa.insts[index].pc;
    let _ = writeln!(
        out,
        "    if (_cfid == {id}u && vm->funcs[{id}u].aot_fn == {prefix}_fn_{id} && vm->funcs[{id}u].code && !vm->gc_stress) {{"
    );
    let _ = writeln!(
        out,
        "        const FuncExecMeta *leaf = &vm->funcs[{id}u]; uint64_t v[{}]; v[0]=r{a0}; v[1]=r{a1};",
        child.meta.num_regs
    );
    // The skipped named loads can initialize CSE headers. Empty any
    // carried slots even on a miss before returning to ordinary code.
    for slot in 0..ctx.cse.num_slots {
        let _ = writeln!(out, "        _cse_hdr_{slot} = 0u;");
    }
    let _ = writeln!(
        out,
        "        {}",
        code.replace("MISS", &format!("goto L_pair_miss_{call}"))
    );
    let _ = writeln!(out, "L_pair_miss_{call}: ;\n    }}");
}

fn eligible(child: &FuncAnalysis) -> bool {
    child.meta.flags == 0
        && child.meta.num_params == 2
        && (2..=super::MAX_FAST_LEAF_REGS).contains(&child.meta.num_regs)
        && child.handlers.is_empty()
        && !child.has_loops
        && crate::emit::loop_fast::distinct_sites(child)
}

struct Graph<'a> {
    view: &'a ModuleView<'a>,
    child: &'a FuncAnalysis,
    pair: &'a Pair,
    remaining: u8,
    row: Option<usize>,
}

impl Graph<'_> {
    fn path(&mut self, pc: usize, mut defined: u32) -> Option<String> {
        self.remaining = self.remaining.checked_sub(1)?;
        let i = *self.child.pc_to_idx.get(&pc)?;
        let inst = &self.child.insts[i];
        let next = pc + inst.len;
        let has = |r: u8| defined & (1u32 << r) != 0;
        let (dst, mut code) = match inst.op {
            GetByVal { dst, obj, key } if has(obj) && has(key) => (
                dst,
                format!(
                    "{{ uint64_t key[]={{v[{obj}],v[{key}]}}; if(!inline_try_reflect_get_fast(vm,cage,key,2,&v[{dst}])) MISS; }}\n"
                ),
            ),
            // @ref LLP 0037.000#67 — use two fresh negative hints together.
            GetById { dst, obj, atom, ic }
                if self.row.is_some()
                    && has(obj)
                    && obj != dst
                    && let GetById {
                        dst: out,
                        obj: other,
                        atom: key,
                        ic: site,
                    } = self.child.insts.get(i + 1)?.op
                    && other == obj
                    && out != dst =>
            {
                self.remaining = self.remaining.checked_sub(1)?;
                let tail = self.path(
                    self.child.insts.get(i + 2)?.pc,
                    defined | (1 << dst) | (1 << out),
                )?;
                return Some(format!(
                    "if((v[{obj}] & PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)v[{obj}]]!=CELL_OBJECT) MISS;
                    {{ uint32_t shape=rd_u32(cage+(uint32_t)v[{obj}]+OFF_HDR_EXTRA);
                    if(row_shared_misses(vm,leaf,{ic}u,{site}u) &&
                       row_absent(vm,shape,{atom}u) && row_absent(vm,shape,{key}u)) {{
                        v[{dst}]=v[{out}]=ETAG_UNDEFINED;
                    }} else if(ibex_aot_compact_get_by_id(vm,cage,v[{obj}],{atom}u,&leaf->ics[{ic}],&v[{dst}])!=1 ||
                               ibex_aot_compact_get_by_id(vm,cage,v[{obj}],{key}u,&leaf->ics[{site}],&v[{out}])!=1) MISS; }}
                    {tail}"
                ));
            }
            GetById { dst, obj, atom, ic } if has(obj) => (
                dst,
                format!(
                    "if((v[{obj}] & PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)v[{obj}]]!=CELL_OBJECT || ibex_aot_compact_get_by_id(vm,cage,v[{obj}],{atom}u,&leaf->ics[{ic}],&v[{dst}])!=1) MISS;\n"
                ),
            ),
            LoadUndef(dst) => (dst, format!("v[{dst}]=ETAG_UNDEFINED;\n")),
            Mov { dst, src } if has(src) => (dst, format!("v[{dst}]=v[{src}];\n")),
            JTypeOf { src, tag, target } if has(src) && target > pc => {
                let yes = self.path(target, defined);
                let no = self.path(next, defined);
                if yes.is_none() && no.is_none() {
                    return None;
                }
                return Some(format!(
                    "if(inline_typeof_matches(vm,cage,v[{src}],{tag})){{{}}}else{{{}}}\n",
                    yes.as_deref().unwrap_or("MISS;"),
                    no.as_deref().unwrap_or("MISS;")
                ));
            }
            NewObjectWithBuffer { dst, tid } => {
                let [first, second, ret] = self.child.insts.get(i + 1..i + 4)? else {
                    return None;
                };
                let PutOwnBySlot {
                    obj: a,
                    slot: 0,
                    val: x,
                } = first.op
                else {
                    return None;
                };
                let PutOwnBySlot {
                    obj: b,
                    slot: 1,
                    val: y,
                } = second.op
                else {
                    return None;
                };
                if !has(x)
                    || !has(y)
                    || dst == x
                    || dst == y
                    || a != dst
                    || b != dst
                    || ret.op != Ret(dst)
                {
                    return None;
                }
                return self.commit(tid, [x, y]);
            }
            _ => return None,
        };
        defined |= 1u32 << dst;
        code.push_str(&self.path(next, defined)?);
        Some(code)
    }

    fn commit(&self, tid: u16, sources: [u8; 2]) -> Option<String> {
        let entries = self.view.obj_template(tid)?;
        let [(k0, _), (k1, _)] = entries.as_slice() else {
            return None;
        };
        let left = self.view.string_to_rust(*k0)?;
        let right = self.view.string_to_rust(*k1)?;
        if left == right
            || [left, right].iter().any(|s| {
                s.is_empty()
                    || s == "__proto__"
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphabetic() || matches!(c, b'_' | b'$'))
            })
        {
            return None;
        }
        let mut code = format!(
            "{{ const ObjTmplEntry *t=&vm->obj_tmpls[{tid}]; uint32_t packed; if(!t->ready || t->slot_count!=2 || t->inline_cap<2 || (uint64_t)vm->nursery_ptr+t->alloc_bytes>vm->nursery_end) MISS;\n"
        );
        for r in sources {
            let _ = writeln!(
                code,
                "if(v[{r}]==ETAG_EMPTY || (v[{r}]&PTAG_MASK)==PTAG_CELL || !pack_sv_noalloc(v[{r}],&packed)) MISS;"
            );
        }
        let local = if self.row.is_some() { "w" } else { "r" };
        let _ = writeln!(code, "{local}{}=ETAG_UNDEFINED;", self.pair.result);
        for (atom, reg) in self.pair.fields {
            let key = entries.iter().position(|(k, _)| *k == u32::from(atom))?;
            let _ = writeln!(code, "{local}{reg}=v[{}];", sources[key]);
        }
        if let Some(top) = self.row {
            let _ = writeln!(code, "++cost; goto row_{top}_{}; }}", self.pair.resume);
        } else {
            let _ = writeln!(code, "--budget; goto L_pair_after_{}; }}", self.pair.resume);
        }
        Some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_compile::{CompileOptions, compile_source};

    #[test]
    fn iter_next_kills_destination_only_on_yield() {
        let bytes=compile_source(
            "function sum(rows) { let n=0; for (const row of rows) n += row; return n; } print(sum([2,3]));",
            &CompileOptions::default(),
        ).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let mut f = (0..view.header.num_functions)
            .map(|id| analyze_function(&view, id).unwrap())
            .find(|f| f.insts.iter().any(|i| matches!(i.op, IterNext { .. })))
            .unwrap();
        let i = f
            .insts
            .iter()
            .position(|i| matches!(i.op, IterNext { .. }))
            .unwrap();
        let IterNext { dst, iter, .. } = f.insts[i].op else {
            unreachable!()
        };
        let resume = f.insts[i].pc;
        let pair = Pair {
            result: dst,
            fields: [(0, 0); 2],
            resume,
        };
        assert!(f.live_in_at_pc(resume).contains(dst));
        assert!(dead(&f, &pair));
        // Redirect each non-yield edge to the code reading the yielded row.
        // The same code would now read the old destination on that edge.
        let read = f.insts[i + 1].pc;
        let handlers = std::mem::take(&mut f.handlers);
        f.handlers.push(ibex_bc::ExceptionHandler {
            try_start: resume as u32,
            try_end: read as u32,
            handler_pc: read as u32,
            exc_reg: u16::from(iter),
            pad: 0,
        });
        assert!(!dead(&f, &pair));
        f.handlers = handlers;
        if let IterNext { target, .. } = &mut f.insts[i].op {
            *target = read
        }
        assert!(!dead(&f, &pair));
    }
}
