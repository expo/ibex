//! Preflight typed views for the final straight-line block of a function.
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

pub(crate) struct Suffix {
    start: usize,
    views: BTreeMap<u8, View>,
    inputs: RegSet,
    written: RegSet,
    dynamic: bool,
}

pub(crate) fn plan(fa: &FuncAnalysis) -> Option<Suffix> {
    use DecodedOp::*;
    let (ret, body) = fa.insts.split_last()?;
    if fa.start != Start::Entry
        || !fa.handlers.is_empty()
        || fa.has_loops
        || fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
        || !matches!(ret.op, Ret(_) | RetUndef)
    {
        return None;
    }

    // Allow a prefix (for example an optional allocation). Bound the duplicated
    // code and start with a read, so earlier moves of receivers stay outside.
    let mut first = None;
    for (i, inst) in body.iter().enumerate().rev().take(384) {
        match inst.op {
            GetByIdx { .. } | GetByVal { .. } => first = Some(i),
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
    let mut views = BTreeMap::<u8, View>::new();
    let mut inputs = RegSet::EMPTY;
    let mut written = RegSet::EMPTY;
    let mut accesses = 0;
    let mut stores = 0;
    let mut read_after_write = false;
    let mut dynamic = false;
    for inst in &body[start..] {
        let (mut reads, defs) = op_use_def(inst.op, fa.meta.num_regs);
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
        || (dynamic && (read_after_write || stores > 16))
        || views.len() > 4
        || inputs.len() > 8
        || inputs.union(written).len() > 64
        || views.keys().any(|&r| inputs.contains(r))
    {
        return None;
    }
    Some(Suffix {
        start,
        dynamic,
        views,
        inputs,
        written,
    })
}

impl Suffix {
    /// Return the exclusive end so lazy capture decoding covers all inputs.
    pub(crate) fn emit_at(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) -> Option<usize> {
        use DecodedOp::*;
        if self.start != i {
            return None;
        }
        let prefix = ctx.prefix;
        let (ret, body) = ctx.fa.insts.split_last()?;
        out.push_str("    do { /* guarded typed suffix */\n        if (vm->gc_stress) break;\n");
        for r in self.inputs.iter() {
            let _ = writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break;");
        }
        out.push_str("        uint32_t _len; uint16_t _kind;\n");
        for (&r, view) in &self.views {
            let rw = u8::from(view.writable);
            let last = view.last_index;
            let _ = writeln!(out, "        uint8_t *_data{r};");
            let _ = writeln!(
                out,
                "        if (!{prefix}_ta_hoist_resolve(vm, cage, r{r}, {rw}, &_data{r}, &_len, &_kind) || _kind != 8u || _len <= {last}u) break;"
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
                    let _ = writeln!(
                        out,
                        "        _d{dst} = u64_to_f64({prefix}_ta_hoist_load(_data{obj}, 8u, {idx}));"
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
