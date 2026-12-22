//! Preflight typed views for a straight-line block ending at a call, branch or return.
//! @ref LLP 0004#typed-suffixes — all guards precede the first effect.

use crate::analyze::{DecodedOp, FuncAnalysis, RegSet, Start, op_use_def};
use crate::emit::EmitCtx;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Default)]
struct View {
    last_index: u16,
    writable: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Return,
    Call,
    Branch,
}

impl Exit {
    fn join(self) -> Option<&'static str> {
        match self {
            Self::Return => None,
            Self::Call => Some("typed_args_done"),
            Self::Branch => Some("typed_branch_done"),
        }
    }
}

pub(crate) struct Region {
    exit: Exit,
    end: usize,
    index_views: RegSet,
    staged: RegSet,
    start: usize,
    views: BTreeMap<u8, View>,
    inputs: RegSet,
    written: RegSet,
    dynamic: bool,
}

pub(crate) fn plan(fa: &FuncAnalysis) -> Option<Region> {
    use DecodedOp::*;
    let (ret, body) = fa.insts.split_last()?;
    if fa.start != Start::Entry
        || !fa.handlers.is_empty()
        || fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
    {
        return None;
    }

    if !fa.has_loops
        && matches!(ret.op, Ret(_) | RetUndef)
        && let Some(region) = block(fa, body.len(), Exit::Return)
    {
        return Some(region);
    }
    // Bound duplication to one region. Prefer a return, then a call.
    for (end, inst) in body.iter().enumerate() {
        if matches!(inst.op, Call { .. })
            && let Some(region) = block(fa, end, Exit::Call)
        {
            return Some(region);
        }
    }
    if !fa.has_loops {
        return None;
    }
    body.iter()
        .enumerate()
        .filter(|(_, inst)| inst.op.jump_target().is_some())
        .find_map(|(end, _)| block(fa, end, Exit::Branch))
}

fn block(fa: &FuncAnalysis, end: usize, exit: Exit) -> Option<Region> {
    use DecodedOp::*;
    let body = &fa.insts[..end];
    let call = exit == Exit::Call;
    // Rejoining at a loop header would skip its entry cache resets.
    if (exit != Exit::Return && fa.label_pcs.contains(&fa.insts[end].pc))
        || (call && !matches!(body.last()?.op, GetByVal { .. }))
    {
        return None;
    }
    // Allow a prefix (for example an optional allocation). Bound the duplicated
    // code and start with a read, so earlier moves of receivers stay outside.
    let mut first = None;
    for (i, inst) in body
        .iter()
        .enumerate()
        .rev()
        .take(if exit == Exit::Return { 384 } else { 96 })
    {
        match inst.op {
            GetByIdx { .. } | GetByVal { .. } => first = Some(i),
            LoadUndef(_) if call => {}
            PutByIdx { .. } | PutByVal { .. } if call => break,
            PutByIdx { .. }
            | PutByVal { .. }
            | Mov { .. }
            | LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | LoadConstF64 { .. }
            | Add { .. }
            | AddN { .. }
            | AddI8N { .. }
            | Sub { .. }
            | SubN { .. }
            | Mul { .. }
            | MulN { .. }
            | Div { .. }
            | DivN { .. }
            | Neg { .. } => {}
            _ => break,
        }
        if fa.label_pcs.contains(&inst.pc) {
            break;
        }
    }
    let start = first?;
    // Follow each subscript back to the loads that produced it.
    // This chooses a view kind to check, without assuming its contents.
    let mut index_views = RegSet::EMPTY;
    if call {
        let mut needed = RegSet::EMPTY;
        for inst in body[start..].iter().rev() {
            let (uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
            let used = !needed.intersect(defs).is_empty();
            needed = needed.difference(defs);
            match inst.op {
                GetByVal { obj, key, .. } => {
                    if used {
                        index_views.insert(obj);
                    }
                    needed.insert(key);
                }
                GetByIdx { obj, .. } if used => index_views.insert(obj),
                _ if used => needed.union_with(uses),
                _ => {}
            }
        }
        if index_views.is_empty() {
            return None;
        }
    }
    let mut staged = RegSet::EMPTY;
    let mut views = BTreeMap::<u8, View>::new();
    let mut inputs = RegSet::EMPTY;
    let mut written = RegSet::EMPTY;
    let mut accesses = 0;
    let mut stores = 0;
    let mut read_after_write = false;
    let mut dynamic = false;
    for inst in &body[start..] {
        let (mut reads, defs) = op_use_def(inst.op, fa.meta.num_regs);
        // Keep the untouched callee and undefined receiver boxed. Reject
        // any subsequent read or overwrite before the call.
        if !reads.union(defs).intersect(staged).is_empty() {
            return None;
        }
        if call
            && (matches!(inst.op, LoadUndef(_))
                || matches!(inst.op, Mov { src, .. } if !written.contains(src)))
        {
            if !defs.intersect(written).is_empty() {
                return None;
            }
            staged.union_with(defs);
            continue;
        }
        let access = match inst.op {
            GetByIdx { obj, idx, .. } => Some((obj, idx, false)),
            PutByIdx { obj, idx, val } if obj != val => Some((obj, idx, true)),
            GetByVal { obj, key, .. } if obj != key => {
                dynamic = true;
                Some((obj, 0, false))
            }
            PutByVal { obj, key, val } if obj != key && obj != val => {
                dynamic = true;
                Some((obj, 0, true))
            }
            GetByVal { .. } | PutByVal { .. } | PutByIdx { .. } => return None,
            _ => None,
        };
        if let Some((obj, idx, store)) = access {
            // The checked receiver must still be its entry value. Every other
            // read must be a number, including a store's source.
            if written.contains(obj) {
                return None;
            }
            if store {
                stores += 1;
            } else {
                read_after_write |= stores != 0;
            }
            let view = views.entry(obj).or_default();
            view.last_index = view.last_index.max(idx);
            view.writable |= store;
            reads.remove(obj);
            accesses += 1;
        }
        inputs.union_with(reads.difference(written));
        written.union_with(defs);
    }
    // Bound both entry checks and temporary doubles, even in large frames.
    if accesses < 8
        || (exit == Exit::Branch && (!dynamic || stores < 2 || accesses - stores < 8))
        || (dynamic && (read_after_write || stores > 16))
        || views.len() > 4
        || inputs.len() > 8
        || inputs.union(written).union(staged).len() > 64
        || views.keys().any(|&r| inputs.contains(r))
    {
        return None;
    }
    Some(Region {
        exit,
        end,
        index_views,
        staged,
        start,
        dynamic,
        views,
        inputs,
        written,
    })
}

/// A jump into another loop resets its hoisted caches at the jump site.
/// Rejoin before those resets, even when the jump has no incoming edges.
pub(crate) fn emit_join(out: &mut String, region: Option<&Region>, i: usize) {
    if let Some(region) = region
        && i == region.end
        && let Some(label) = region.exit.join()
    {
        let _ = writeln!(out, "{label}: ;");
    }
}

pub(crate) fn emit_at(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    region: Option<&Region>,
    i: usize,
) -> (usize, usize) {
    let Some(region) = region else {
        return (out.len(), i + 1);
    };
    let start = out.len();
    let end = region.emit_at(out, ctx, i).unwrap_or(i + 1);
    (start, end)
}

impl Region {
    fn kind(&self, r: u8) -> u8 {
        if self.index_views.contains(r) { 6 } else { 8 }
    }

    /// Return the exclusive end so lazy capture decoding covers all inputs.
    fn emit_at(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) -> Option<usize> {
        use DecodedOp::*;
        if self.start != i {
            return None;
        }
        let prefix = ctx.prefix;
        let ret = &ctx.fa.insts[self.end];
        let body = &ctx.fa.insts[..self.end];
        let marker = match self.exit {
            Exit::Return => "guarded typed suffix",
            Exit::Call => "guarded typed arguments",
            Exit::Branch => "guarded typed branch",
        };
        let _ = writeln!(
            out,
            "    do {{ /* {marker} */\n        if (vm->gc_stress) break;"
        );
        for r in self.inputs.iter() {
            let _ = writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;");
        }
        out.push_str("        uint32_t _len; uint16_t _kind;\n");
        for (&r, view) in &self.views {
            let rw = u8::from(view.writable);
            let last = view.last_index;
            let kind = self.kind(r);
            let _ = writeln!(out, "        uint8_t *_data{r};");
            if self.exit == Exit::Branch && !view.writable {
                // A read-only input may be an ordinary packed double array.
                // No allocation, callback or GC can move its storage here.
                let _ = writeln!(out, "        if ((r{r} & PTAG_MASK) == PTAG_OBJECT && (rd_u32(cage + (uint32_t)r{r}) & 0xffu) == CELL_ARRAY) {{
            uint8_t *_arr = cage + (uint32_t)r{r};
            uint32_t _m = rd_u32(_arr), _st = rd_u32(_arr + OFF_ARR_STORAGE);
            if ((_m >> 16) != 0u || (_m & FLAG_ARRAY_HAS_INDEX_PROPS) || !_st || rd_u32(_arr + OFF_ARR_PROPS)) break;
            _len = rd_u32(_arr + OFF_HDR_EXTRA);
            uint32_t _dl = rd_u32(cage + _st + OFF_DA_LEN);
            if (_dl < _len) _len = _dl;
            if (_len <= {last}u) break;
            _data{r} = cage + _st + OFF_DA_ELEMS;
        }} else");
            }
            let _ = writeln!(
                out,
                "        if (!{prefix}_ta_hoist_resolve(vm, cage, r{r}, {rw}, &_data{r}, &_len, &_kind) || _kind != {kind}u || _len <= {last}u) break;"
            );
            if self.dynamic {
                let _ = writeln!(out, "        const uint32_t _len{r} = _len;");
            }
        }
        for r in self.inputs.iter() {
            let _ = writeln!(out, "        double _d{r} = u64_to_f64(r{r});");
        }
        for r in self.written.difference(self.inputs).iter() {
            let _ = writeln!(out, "        double _d{r};");
        }

        // Fixed subscripts are already safe. For computed ones, delay writes
        // until all checks pass. No later read can observe a deferred write.
        let mut commit = String::new();
        for (j, inst) in body[i..].iter().enumerate() {
            match inst.op {
                LoadUndef(dst) => {
                    let _ = writeln!(out, "        const uint64_t _v{dst} = ETAG_UNDEFINED;");
                    continue;
                }
                Mov { dst, src } if self.staged.contains(dst) => {
                    let _ = writeln!(out, "        const uint64_t _v{dst} = r{src};");
                    continue;
                }
                _ => {}
            }
            let idx = match inst.op {
                GetByVal { obj, key, .. } | PutByVal { obj, key, .. } => {
                    let _ = writeln!(
                        out,
                        "        if (!(_d{key} >= 0.0 && _d{key} < _len{obj}) || (uint32_t)_d{key} != _d{key}) break;"
                    );
                    let _ = writeln!(out, "        const uint32_t _idx{j} = (uint32_t)_d{key};");
                    format!("_idx{j}")
                }
                GetByIdx { idx, .. } | PutByIdx { idx, .. } => format!("{idx}u"),
                _ => {
                    crate::loop_opt::emit_unboxed_body(
                        out,
                        ctx.view,
                        std::slice::from_ref(inst),
                        None,
                        "        ",
                    );
                    continue;
                }
            };
            match inst.op {
                GetByIdx { dst, obj, .. } | GetByVal { dst, obj, .. } => {
                    let kind = self.kind(obj);
                    let _ = writeln!(
                        out,
                        "        _d{dst} = u64_to_f64({prefix}_ta_hoist_load(_data{obj}, {kind}u, {idx}));"
                    );
                }
                PutByIdx { obj, val, .. } | PutByVal { obj, val, .. } => {
                    let (target, value) = if self.dynamic {
                        let _ = writeln!(out, "        const double _saved{j} = _d{val};");
                        (&mut commit, format!("_saved{j}"))
                    } else {
                        (&mut *out, format!("_d{val}"))
                    };
                    let _ = writeln!(
                        target,
                        "        {prefix}_ta_hoist_store(_data{obj}, 8u, {idx}, u64_to_f64(f64_to_u64({value})));"
                    );
                }
                _ => unreachable!(),
            }
        }
        out.push_str(&commit);
        if let Some(label) = self.exit.join() {
            for r in self.staged.iter() {
                let _ = writeln!(out, "        r{r} = _v{r};");
            }
            for r in self.written.iter() {
                let _ = writeln!(out, "        r{r} = f64_to_u64(_d{r});");
            }
            let _ = writeln!(out, "        goto {label};\n    }} while (0);");
            return Some(self.end);
        }
        let result = match ret.op {
            Ret(r) if self.written.contains(r) => format!("f64_to_u64(_d{r})"),
            Ret(r) => format!("r{r}"),
            RetUndef => "ETAG_UNDEFINED".into(),
            _ => unreachable!(),
        };
        let _ = writeln!(
            out,
            "        SAVE_BUDGET(); *out_ret = {result}; return DISPATCH_OK;"
        );
        out.push_str("    } while (0);\n");
        Some(ctx.fa.insts.len())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn argument_region_cannot_rejoin_after_a_header_reset() {
        let ibc = ibex_compile::compile_source(
            include_str!("../tests/fixtures/typed_arguments.js"),
            &Default::default(),
        )
        .unwrap();
        let module = crate::prepare_module(&ibc, &Default::default()).unwrap();
        let mut fa = crate::analyze::analyze_function(&module.view, 1).unwrap();
        let region = super::plan(&fa).unwrap();
        assert!(matches!(
            fa.insts[region.end].op,
            super::DecodedOp::Call { .. }
        ));
        fa.label_pcs.insert(fa.insts[region.end].pc);
        assert!(super::plan(&fa).is_none());
    }
}
