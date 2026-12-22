//! @ref LLP 0005.006#2-liveness-filtered-safepoint-spills-in-ibex-aot — bound scalar pressure in branch-heavy functions.

use crate::analyze::{FuncAnalysis, RegSet, Start, op_use_def};
use std::fmt::Write;

// Named field hits can keep a chain of receivers in locals. Use the
// live set at every instruction to bound the cost of spills on misses.
pub(crate) fn promote_fields(fa: &FuncAnalysis) -> bool {
    use crate::analyze::DecodedOp::{GetById, PutById};
    let count = fa.insts.len();
    fa.start == Start::Entry
        && count <= 1280
        && fa.meta.num_ics >= 64
        && fa.insts.iter()
            .filter(|i| matches!(i.op, GetById { .. } | PutById { .. }))
            .count()
            >= count.div_ceil(5)
        && fa.live_in.iter().map(|r| r.len()).sum::<usize>() <= count * 12
}

/// Retain a small set of frequently referenced temporaries in otherwise
/// frame-backed functions. This is a static estimate, independent of input.
pub(crate) fn select(fa: &FuncAnalysis, has_frame_slots: bool) -> RegSet {
    let nregs = usize::from(fa.meta.num_regs);
    if !has_frame_slots {
        return RegSet::all_below(nregs);
    }
    // Multiple-entry bodies may resume in the middle of any live range.
    if fa.start != Start::Entry || !fa.has_loops || nregs > crate::emit::SCALAR_PROMOTE_MAX_REGS {
        return RegSet::EMPTY;
    }

    let mut scores = vec![0u32; nregs];
    for inst in &fa.insts {
        let (uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        for reg in uses.iter().chain(defs.iter()) {
            scores[reg as usize] += 1;
        }
    }
    // Sparse references do not repay the spill and reload code. Require
    // at least one slot with a use or definition per two instructions on average.
    if !scores.iter().any(|&count| count as usize >= fa.insts.len().div_ceil(2)) {
        return RegSet::EMPTY;
    }
    // Limit both the number of PHIs and the spill code at slow exits.
    let mut order: Vec<_> = (0..nregs).filter(|&i| scores[i] >= 32).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(scores[i]));
    let mut locals = RegSet::EMPTY;
    for reg in order.into_iter().take(6) {
        locals.insert(reg as u8);
    }
    locals
}

pub(crate) fn declare(
    out: &mut String,
    fa: &FuncAnalysis,
    has_frame_slots: bool,
    local_regs: RegSet,
) {
    let nregs = usize::from(fa.meta.num_regs);
    if has_frame_slots {
        let _ = writeln!(out, "    uint64_t * const _fr = fp->regs;");
        for r in 0..nregs {
            if local_regs.contains(r as u8) {
                let _ = writeln!(out, "    uint64_t r{r} = _fr[{r}];");
            } else {
                let _ = writeln!(out, "#define r{r} (_fr[{r}])");
            }
        }
    } else {
        // Declare scalar locals: load entry-live registers from fp->regs and initialize
        // dead-on-entry slots to ETAG_UNDEFINED so no uninitialized local can exist.
        let entry_live = fa.live_in.first().copied().unwrap_or(RegSet::EMPTY);
        if entry_live
            .iter()
            .any(|r| r >= 4 || fa.start != Start::Entry)
        {
            let _ = writeln!(out, "    uint64_t *_init_r = fp->regs;");
        }
        for r in 0..nregs {
            if entry_live.contains(r as u8) && r < 4 && fa.start == Start::Entry {
                let _ = writeln!(out, "    uint64_t r{r} = a{r};");
            } else if entry_live.contains(r as u8) {
                let _ = writeln!(out, "    uint64_t r{r} = _init_r[{r}];");
            } else {
                let _ = writeln!(out, "    uint64_t r{r} = ETAG_UNDEFINED;");
            }
        }
    }
}

// @ref LLP 0005.006#2-liveness-filtered-safepoint-spills-in-ibex-aot — operands needed to retry a runtime helper
pub(crate) fn spill_retry_regs(out: &mut String, ctx: &crate::emit::EmitCtx<'_>, inst_idx: usize, required: RegSet) {
    // A native call, constructor or property read can pause and retry the same instruction.
    // Save last-use operands before dispatch, while GC has not moved them.
    let retry = ctx.fa.live_in[inst_idx].difference(required).intersect(ctx.local_regs);
    if !ctx.frame_backed && !retry.is_empty() {
        out.push_str("if (__builtin_expect(vm->fuel_remaining_u64 != UINT64_MAX, 0)) { ");
        for r in retry.iter() {
            let _ = write!(out, "fp->regs[{r}] = r{r}; ");
        }
        out.push_str("} ");
    }
    ctx.spill_regs(out, required);
}

impl crate::emit::EmitCtx<'_> {
    /// Emit a liveness-filtered spill of `regs` and the fuel count for the `ibex_aot_compact_*`
    /// helpers, which publish `vm->fp` / `vm->cur_ip` themselves.
    pub(crate) fn spill_regs(&self, out: &mut String, regs: RegSet) {
        let regs = regs.intersect(self.local_regs);
        if !self.frame_backed && !regs.is_empty() {
            out.push_str("{ uint64_t *_sr = fp->regs; ");
            for r in regs.iter() {
                let _ = write!(out, "_sr[{r}] = r{r}; ");
            }
            out.push_str("} ");
        }
        out.push_str("SAVE_BUDGET();");
    }

    /// Emit a liveness-filtered spill of local registers to `fp->regs`
    /// and publish `vm->fp` / `vm->cur_ip` / `vm->fuel_budget_left` (so any re-entrant JS call
    /// inside a slow path — getters, setters, `valueOf`, Proxy traps — settles exact fuel).
    pub(crate) fn spill(&self, out: &mut String, regs: RegSet, pc: usize) {
        let regs = regs.intersect(self.local_regs);
        let nregs = self.fa.meta.num_regs as usize;
        if regs.is_empty() || nregs == 0 {
            let _ = write!(out, "vm->fp = fp; vm->cur_ip = fm->code + {pc}u; SAVE_BUDGET();");
        } else {
            out.push_str("{ uint64_t *_sr = fp->regs; ");
            for r in regs.iter() {
                let _ = write!(out, "_sr[{r}] = r{r}; ");
            }
            let _ = write!(out, "vm->fp = fp; vm->cur_ip = fm->code + {pc}u; SAVE_BUDGET(); }}");
        }
    }

    /// Emit a liveness-filtered reload of `regs` from `fp->regs` (plus `cage` if needed).
    pub(crate) fn reload(&self, out: &mut String, regs: RegSet) {
        let regs = regs.intersect(self.local_regs);
        if self.frame_backed || regs.is_empty() {
            if self.fa.needs_cage { out.push_str("cage = vm->cage_base;"); }
        } else {
            out.push_str("{ const uint64_t *_rr = fp->regs; ");
            for r in regs.iter() { let _ = write!(out, "r{r} = _rr[{r}]; "); }
            if self.fa.needs_cage { out.push_str("cage = vm->cage_base; "); }
            out.push('}');
        }
    }
}
