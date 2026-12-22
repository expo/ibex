//! Keep a walk through indexed numeric buffers in native registers.
//! @ref LLP 0004#indexed-buffer-walks — replay only the unfinished iteration.
use crate::analyze::{DecodedOp, FuncAnalysis, RegSet, Start, op_normal_succs, op_use_def};
use crate::emit::EmitCtx;
use std::collections::BTreeMap;
use std::fmt::Write;

use DecodedOp::*;

pub(crate) mod caller;

fn supported(op: DecodedOp) -> bool {
    matches!(
        op,
        LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | Mov { .. }
            | Add { .. }
            | AddN { .. }
            | AddI8N { .. }
            | Sub { .. }
            | Mul { .. }
            | Mod { .. }
            | GetByVal { .. }
            | PutByVal { .. }
            | Call2 { .. }
            | Jmp { .. }
            | Jmp32 { .. }
            | JLess { .. }
            | JLessN { .. }
            | JStrictEq { .. }
            | JStrictNeq { .. }
            | JStrictEqI8 { .. }
            | JStrictNeqI8 { .. }
    )
}

// @ref LLP 0004#indexed-buffer-walks — integer shadows are exact JS Numbers,
// including the sign of zero. A missing fact always selects the double path.
#[derive(Clone, Copy)]
struct Bounds {
    lo: i128,
    hi: i128,
}

type Integers = BTreeMap<u8, Bounds>;

impl Bounds {
    const WORD: Self = Self {
        lo: i32::MIN as i128,
        hi: u32::MAX as i128,
    };

    fn constant(n: impl Into<i128>) -> Self {
        let n = n.into();
        Self { lo: n, hi: n }
    }

    fn exact(lo: i128, hi: i128) -> Option<Self> {
        // Even a product of two prior bounds fits in the compiler's i128.
        // Only emit operations whose result fits in both int64_t and binary64.
        (lo >= -(1 << 53) && hi <= 1 << 53).then_some(Self { lo, hi })
    }
}

fn integer_expr(op: DecodedOp, facts: &Integers) -> Option<(u8, Bounds, String)> {
    let get = |r| facts.get(&r).copied();
    let result = match op {
        LoadZero(dst) => (dst, Bounds::constant(0), "0".into()),
        LoadI8 { dst, imm } => (dst, Bounds::constant(imm), imm.to_string()),
        LoadI32 { dst, imm } => (dst, Bounds::constant(imm), imm.to_string()),
        Mov { dst, src } => (dst, get(src)?, format!("wi{src}")),
        AddI8N { dst, src, imm } => {
            let v = get(src)?;
            let d = i128::from(imm);
            (
                dst,
                Bounds::exact(v.lo + d, v.hi + d)?,
                format!("wi{src} + ({imm})"),
            )
        }
        Add { dst, a, b } | AddN { dst, a, b } | Sub { dst, a, b } => {
            let (x, y) = (get(a)?, get(b)?);
            if matches!(op, Sub { .. }) {
                (
                    dst,
                    Bounds::exact(x.lo - y.hi, x.hi - y.lo)?,
                    format!("wi{a} - wi{b}"),
                )
            } else {
                (
                    dst,
                    Bounds::exact(x.lo + y.lo, x.hi + y.hi)?,
                    format!("wi{a} + wi{b}"),
                )
            }
        }
        Mul { dst, a, b } | MulN { dst, a, b } => {
            let (x, y) = (get(a)?, get(b)?);
            // A positive scale cannot create negative zero.
            let (v, k) = if y.lo == y.hi && y.lo > 0 {
                (x, y.lo)
            } else if x.lo == x.hi && x.lo > 0 {
                (y, x.lo)
            } else {
                return None;
            };
            (
                dst,
                Bounds::exact(v.lo * k, v.hi * k)?,
                format!("wi{a} * wi{b}"),
            )
        }
        Mod { dst, a, b } => {
            let (x, y) = (get(a)?, get(b)?);
            // A negative multiple has a negative-zero JS remainder.
            if x.lo < 0 || y.lo <= 0 {
                return None;
            }
            (
                dst,
                Bounds {
                    lo: 0,
                    hi: x.hi.min(y.hi - 1),
                },
                format!("wi{a} % wi{b}"),
            )
        }
        _ => return None,
    };
    Some(result)
}

fn merge(target: &mut Option<Integers>, incoming: &Integers) {
    if let Some(target) = target {
        target.retain(|r, v| {
            let Some(other) = incoming.get(r) else {
                return false;
            };
            v.lo = v.lo.min(other.lo);
            v.hi = v.hi.max(other.hi);
            true
        });
    } else {
        *target = Some(incoming.clone());
    }
}

fn guard_word(out: &mut String, r: u8, top: usize) {
    let _ = writeln!(
        out,
        "      if (!(w{r} >= INT32_MIN && w{r} <= UINT32_MAX)) goto walk_restore_{top};\n      wi{r} = (int64_t)w{r};\n      if (f64_to_u64((double)wi{r}) != f64_to_u64(w{r})) goto walk_restore_{top};\n      low{r} = (uint32_t)wi{r};"
    );
}

#[derive(Default)]
struct IntegerPlan {
    exact: BTreeMap<usize, RegSet>,
    writes: BTreeMap<usize, (u8, String)>,
    recheck: RegSet,
}

pub(crate) struct Walk {
    index_regs: RegSet,
    entry: usize,
    initial: RegSet,
    loop_arrays: RegSet,
    top: usize,
    back: usize,
    active: Vec<bool>,
    arrays: RegSet,
    stores: Vec<(usize, u8)>,
    pow: RegSet,
    numbers: RegSet,
    inputs: RegSet,
    carried: RegSet,
}

impl Walk {
    fn plan(fa: &FuncAnalysis, top: usize, back: usize) -> Option<Self> {
        if back - top >= 80 || !supported(fa.insts[back].op) {
            return None;
        }
        // A forward path must be able to reach the taken backedge. Exclude
        // cold arms (including arbitrary JS) before collecting register uses.
        let mut active = vec![false; back - top + 1];
        for i in (top..=back).rev() {
            let op = fa.insts[i].op;
            let successors = op_normal_succs(op, i, fa.insts.len(), &fa.pc_to_idx);
            active[i - top] = supported(op)
                && successors
                    .into_iter()
                    .flatten()
                    .any(|j| (i == back && j == top) || (i < j && j <= back && active[j - top]));
            if active[i - top]
                && op
                    .jump_target()
                    .is_some_and(|pc| !fa.pc_to_idx.contains_key(&pc))
            {
                return None;
            }
        }
        if !active[0] {
            return None;
        }
        // @ref LLP 0004#indexed-buffer-walks — require a single store tail.
        // No edge can skip a staged write or load an alias after it. A failed
        // check can therefore discard the entire turn, even with overlapping views.
        let mut stores = Vec::new();
        for i in top..=back {
            if !active[i - top] {
                continue;
            }
            let inst = &fa.insts[i];
            if !stores.is_empty()
                && (fa.cfg_label_pcs.contains(&inst.pc)
                    || (i != back && inst.op.jump_target().is_some())
                    || matches!(inst.op, GetByVal { .. }))
            {
                return None;
            }
            if let PutByVal { obj, .. } = inst.op {
                stores.push((i, obj));
            }
        }
        if !stores.is_empty()
            && (stores.len() > 4
                || fa.start != Start::Entry
                || !fa.handlers.is_empty()
                || fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0)
        {
            return None;
        }
        // A straight-line block feeding this loop can share its views and
        // numeric registers. Incoming jumps still have the ordinary header.
        let mut entry = top;
        let mut has_read = false;
        for i in (top.saturating_sub(32)..top).rev() {
            let inst = &fa.insts[i];
            if !stores.is_empty()
                || !supported(inst.op)
                || matches!(inst.op, PutByVal { .. })
                || inst.op.jump_target().is_some()
            {
                break;
            }
            has_read |= matches!(inst.op, GetByVal { .. });
            if fa.cfg_label_pcs.contains(&inst.pc) {
                if has_read {
                    entry = i;
                }
                break;
            }
        }
        let mut initial = RegSet::EMPTY;
        let mut loop_written = RegSet::EMPTY;
        let mut loop_arrays = RegSet::EMPTY;
        let mut arrays = RegSet::EMPTY;
        let mut pow = RegSet::EMPTY;
        let mut reads = RegSet::EMPTY;
        let mut written = RegSet::EMPTY;
        let mut loaded = RegSet::EMPTY;
        let mut indices = RegSet::EMPTY;
        for i in entry..=back {
            if i >= top && !active[i - top] {
                continue;
            }
            let op = fa.insts[i].op;
            let (mut uses, defs) = op_use_def(op, fa.meta.num_regs);
            match op {
                GetByVal { dst, obj, key } => {
                    if obj == key {
                        return None;
                    }
                    arrays.insert(obj);
                    uses.remove(obj);
                    if i >= top {
                        loop_arrays.insert(obj);
                        loaded.insert(dst);
                        indices.insert(key);
                    }
                }
                PutByVal { obj, key, val } => {
                    if obj == key || obj == val {
                        return None;
                    }
                    arrays.insert(obj);
                    loop_arrays.insert(obj);
                    indices.insert(key);
                    uses.remove(obj);
                }
                // A copied subscript is a selection hint. Entry and backedge
                // guards still establish its numeric representation.
                Mov { dst, src } if !stores.is_empty() && loaded.contains(src) => {
                    loaded.insert(dst);
                }
                Call2 { callee, a0, a1, .. } => {
                    if callee == a0 || callee == a1 {
                        return None;
                    }
                    pow.insert(callee);
                    uses.remove(callee);
                }
                _ => {}
            }
            reads.union_with(uses);
            written.union_with(defs);
            if i < top {
                initial.union_with(defs);
            } else {
                loop_written.union_with(defs);
            }
        }
        let numbers = reads.union(written);
        let live = fa.live_in[top];
        // The next iteration must use a loaded index. Ordinary strided loops
        // already have cheaper bounds and induction specializations.
        if (stores.is_empty() && loop_arrays.len() < 2)
            || (!stores.is_empty() && !pow.is_empty())
            || loaded.intersect(indices).intersect(live).is_empty()
            || !arrays.union(pow).intersect(numbers).is_empty()
            || !arrays.intersect(pow).is_empty()
        {
            return None;
        }
        Some(Self {
            stores,
            index_regs: loaded.intersect(indices).intersect(live),
            entry,
            initial: initial.intersect(live),
            loop_arrays,
            top,
            back,
            active,
            arrays,
            pow,
            numbers,
            inputs: numbers.intersect(fa.live_in[entry]),
            carried: loop_written.intersect(live),
        })
    }

    // Follow each subscript back through arithmetic, copies and loop-carried
    // registers. The hint only selects a layout to guard at region entry.
    fn index_arrays(&self, fa: &FuncAnalysis) -> RegSet {
        let mut before = vec![RegSet::EMPTY; self.active.len()];
        let mut result = RegSet::EMPTY;
        loop {
            let mut changed = false;
            for i in (self.top..=self.back)
                .rev()
                .filter(|i| self.active[i - self.top])
            {
                let op = fa.insts[i].op;
                let mut needed = RegSet::EMPTY;
                for j in op_normal_succs(op, i, fa.insts.len(), &fa.pc_to_idx)
                    .into_iter()
                    .flatten()
                {
                    if (i == self.back && j == self.top)
                        || (i < j && j <= self.back && self.active[j - self.top])
                    {
                        needed.union_with(before[j - self.top]);
                    }
                }
                let (uses, defs) = op_use_def(op, fa.meta.num_regs);
                let used = !needed.intersect(defs).is_empty();
                needed = needed.difference(defs);
                if let GetByVal { obj, key, .. } = op {
                    if used {
                        result.insert(obj);
                    }
                    needed.insert(key);
                } else if let PutByVal { key, .. } = op {
                    needed.insert(key);
                } else if used && !matches!(op, Call2 { .. }) {
                    needed.union_with(uses);
                }
                let slot = &mut before[i - self.top];
                changed |= *slot != needed;
                *slot = needed;
            }
            if !changed {
                return result;
            }
        }
    }

    // Prove integer inputs afresh each turn. Forward edges intersect facts,
    // while the single backedge has to re-establish the header contract.
    fn integer_plan(&self, fa: &FuncAnalysis, index_arrays: RegSet) -> IntegerPlan {
        let mut plan = IntegerPlan::default();
        let mut before = vec![None; self.active.len()];
        before[0] = Some(self.index_regs.iter().map(|r| (r, Bounds::WORD)).collect());
        for i in self.top..=self.back {
            let Some(mut facts) = before[i - self.top].take() else {
                continue;
            };
            let op = fa.insts[i].op;
            // An operand proof belongs to the incoming value. A load may
            // overwrite its own subscript, and a later move may reuse it.
            let (uses, defs) = op_use_def(op, fa.meta.num_regs);
            let mut expr = integer_expr(op, &facts);
            let mut exact = RegSet::EMPTY;
            for r in uses.iter().filter(|r| facts.contains_key(r)) {
                exact.insert(r);
            }
            plan.exact.insert(i, exact);
            if let GetByVal { obj, key, dst } = op {
                let integer_key = facts.contains_key(&key);
                if integer_key {
                    // The load succeeds only for an in-bounds subscript.
                    facts.insert(
                        key,
                        Bounds {
                            lo: 0,
                            hi: u32::MAX as i128,
                        },
                    );
                }
                if index_arrays.contains(obj) {
                    let idx = if integer_key {
                        format!("low{key}")
                    } else {
                        format!("(uint32_t)w{key}")
                    };
                    let p = format!("data{obj} + (size_t)({idx}) * 4u");
                    expr = Some((dst, Bounds::WORD, format!("rd_i32({p})")));
                }
            }
            if let Some((dst, range, text)) = expr {
                facts.insert(dst, range);
                plan.writes.insert(i, (dst, text));
            } else {
                for dst in defs.iter() {
                    facts.remove(&dst);
                }
            }
            if i == self.back {
                for r in self.index_regs.iter() {
                    if !facts
                        .get(&r)
                        .is_some_and(|v| v.lo >= Bounds::WORD.lo && v.hi <= Bounds::WORD.hi)
                    {
                        plan.recheck.insert(r);
                    }
                }
            }
            for j in op_normal_succs(op, i, fa.insts.len(), &fa.pc_to_idx)
                .into_iter()
                .flatten()
            {
                if i < j && j <= self.back && self.active[j - self.top] {
                    merge(&mut before[j - self.top], &facts);
                }
            }
        }
        plan
    }

    fn edge(
        &self,
        ctx: &EmitCtx<'_>,
        fa: &FuncAnalysis,
        top: usize,
        from: usize,
        to: usize,
    ) -> String {
        if from == self.back && to == self.top {
            return format!("goto walk_commit_{top};");
        }
        if from < to && to <= self.back && self.active[to - self.top] {
            return format!("goto walk_{top}_{to};");
        }
        // A conditional backedge can fall through to Ret after staging
        // stores. Replay that unpaid final turn before returning.
        if self.stores.first().is_some_and(|&(i, _)| from >= i) {
            return format!("goto walk_restore_{top};");
        }
        // A forward return can use the current shadow registers. Other exits
        // replay from the last paid header with its original boxed values.
        if let Some(inst) = fa.insts.get(to).filter(|_| to > from) {
            let mut op = inst.op;
            if let Jmp { target } | Jmp32 { target } = op
                && target > inst.pc
                && let Some(&index) = fa.pc_to_idx.get(&target)
            {
                op = fa.insts[index].op;
            }
            if top != self.top {
                if let Ret(r) = op
                    && self.numbers.contains(r)
                {
                    return format!(
                        "budget -= turns; walk_answer = f64_to_u64(w{r}); goto walk_return_{top};"
                    );
                }
                return format!("goto walk_restore_{top};");
            }
            // An exit-only capture may first be decoded at the ordinary Ret.
            // Replay the final turn so that decode runs before reading it.
            if let Ret(r) = op
                && !ctx.lazy.contains_key(&r)
            {
                let val = if self.numbers.contains(r) {
                    format!("f64_to_u64(w{r})")
                } else {
                    format!("r{r}")
                };
                return format!(
                    "budget -= turns; SAVE_BUDGET(); *out_ret = {val}; return DISPATCH_OK;"
                );
            }
        }
        format!("goto walk_restore_{top};")
    }

    pub(crate) fn emit(&self, out: &mut String, ctx: &EmitCtx<'_>) {
        let fa = ctx.fa;
        // A capture used only by the prefix may be absent from entry liveness.
        // Leave its first use and decode together on the ordinary path.
        if (self.entry != self.top || !self.stores.is_empty())
            && ctx.lazy.keys().any(|&r| {
                self.numbers.contains(r) || self.arrays.contains(r) || self.pow.contains(r)
            })
        {
            return;
        }
        let top = self.top;
        let mode = if self.stores.is_empty() {
            "read-only"
        } else {
            "staged"
        };
        let _ = writeln!(
            out,
            "    {{ /* {mode} indexed buffer walk */\n      if (vm->gc_stress || budget < 2u) goto walk_end_{top};"
        );
        for r in self.inputs.iter() {
            let _ = writeln!(
                out,
                "      if (r{r} >= FIRST_TAG_BITS) goto walk_end_{top};"
            );
        }
        for r in self.pow.iter() {
            let _ = writeln!(
                out,
                "      if ((r{r} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)r{r}] != CELL_NATIVE_FN || rd_u32(cage + (uint32_t)r{r} + OFF_HDR_EXTRA) != BID_MATH_POW) goto walk_end_{top};"
            );
        }
        let index_arrays = self.index_arrays(fa);
        self.emit_views(out, ctx.prefix, top, index_arrays, "r");
        self.emit_turns(out, ctx, fa, top, index_arrays, None);
        let _ = writeln!(out, "      walk_end_{top}: ;\n    }}");
    }

    fn emit_views(
        &self,
        out: &mut String,
        prefix: &str,
        top: usize,
        index_arrays: RegSet,
        args: &str,
    ) {
        for r in self.arrays.iter() {
            let rw = u8::from(self.stores.iter().any(|&(_, obj)| obj == r));
            let _ = writeln!(
                out,
                "      uint8_t *data{r}; uint32_t len{r}; uint16_t kind{r};\n      if (!{prefix}_ta_hoist_resolve(vm, cage, {args}{r}, {rw}, &data{r}, &len{r}, &kind{r})) goto walk_end_{top};"
            );
            if !self.loop_arrays.contains(r) {
                continue;
            }
            if index_arrays.contains(r) {
                let _ = writeln!(
                    out,
                    "      if (kind{r} != 5u && kind{r} != 6u) goto walk_end_{top};"
                );
            } else {
                let _ = writeln!(out, "      if (kind{r} != 8u) goto walk_end_{top};");
            }
        }
    }

    // Nested walks use a label outside the caller's instruction range.
    fn emit_turns(
        &self,
        out: &mut String,
        ctx: &EmitCtx<'_>,
        fa: &FuncAnalysis,
        top: usize,
        index_arrays: RegSet,
        known_index: Option<u8>,
    ) {
        let prefix = ctx.prefix;
        let integers = self.integer_plan(fa, index_arrays);
        let mut shadows = self.index_regs;
        for (dst, _) in integers.writes.values() {
            shadows.insert(*dst);
        }
        for r in shadows.iter() {
            let _ = writeln!(out, "      int64_t wi{r}; uint32_t low{r};");
        }
        for r in self.numbers.iter() {
            if self.inputs.contains(r) {
                let _ = writeln!(out, "      double w{r} = u64_to_f64(r{r});");
            } else {
                let _ = writeln!(out, "      double w{r};");
            }
        }
        for i in self.entry..=self.back {
            if i == self.top {
                for r in self.initial.iter() {
                    let _ = writeln!(out, "      r{r} = f64_to_u64(w{r});");
                }
                if self.entry != self.top {
                    for n in 0..ctx.cse.num_slots {
                        let _ = writeln!(out, "      _cse_hdr_{n} = 0u;");
                    }
                }
                for r in self.carried.iter() {
                    let _ = writeln!(out, "      double saved{r} = w{r};");
                }
                let _ = writeln!(
                    out,
                    "      unsigned turns = 0u, limit = budget-1u < 256u ? budget-1u : 256u;"
                );
                for r in self.index_regs.iter() {
                    if known_index == Some(r) {
                        let _ = writeln!(out, "      wi{r} = next_slot; low{r} = (uint32_t)wi{r};");
                    } else {
                        guard_word(out, r, top);
                    }
                }
                let _ = writeln!(out, "      for (; turns < limit; ++turns) {{");
            }
            if i >= self.top && !self.active[i - self.top] {
                continue;
            }
            let op = fa.insts[i].op;
            let _ = writeln!(out, "      walk_{top}_{i}: ;");
            let miss = if i < self.top { "end" } else { "restore" };
            let exact = integers.exact.get(&i).copied().unwrap_or_default();
            let mut index = String::new();
            if let GetByVal { obj, key, .. } | PutByVal { obj, key, .. } = op {
                if exact.contains(key) {
                    let _ = writeln!(
                        out,
                        "        if ((uint64_t)wi{key} >= len{obj}) goto walk_{miss}_{top};"
                    );
                    index = format!("(uint32_t)wi{key}");
                } else {
                    let _ = writeln!(
                        out,
                        "        if (!(w{key} >= 0.0 && w{key} < len{obj}) || (uint32_t)w{key} != w{key}) goto walk_{miss}_{top};"
                    );
                    index = format!("(uint32_t)w{key}");
                }
            }
            if let PutByVal { obj, val, .. } = op {
                // Both guest registers can be reused before the backedge.
                let value = if index_arrays.contains(obj) {
                    if exact.contains(val) {
                        format!("uint32_t value{i} = (uint32_t)wi{val}")
                    } else {
                        format!("uint32_t value{i} = (uint32_t)js_to_i32(w{val})")
                    }
                } else {
                    format!("double value{i} = u64_to_f64(f64_to_u64(w{val}))")
                };
                let _ = writeln!(out, "        uint32_t at{i} = {index}; {value};");
                continue;
            }
            if let Some((dst, expr)) = integers.writes.get(&i) {
                // @ref LLP 0004#indexed-buffer-walks — the next address needs
                // only the raw word. Bounds still depend on the full integer.
                match op {
                    GetByVal { obj, .. } => {
                        let _ = writeln!(
                            out,
                            "        int32_t word{i} = {expr}; low{dst} = (uint32_t)word{i}; wi{dst} = (int64_t)word{i} & (kind{obj} == 5u ? INT64_C(-1) : UINT32_MAX);"
                        );
                    }
                    Mov { src, .. } => {
                        let _ = writeln!(out, "        low{dst} = low{src}; wi{dst} = {expr};");
                    }
                    _ => {
                        let _ = writeln!(
                            out,
                            "        wi{dst} = {expr}; low{dst} = (uint32_t)wi{dst};"
                        );
                    }
                }
                let _ = writeln!(out, "        w{dst} = (double)wi{dst};");
                continue;
            }
            let expr = match op {
                LoadZero(dst) => (dst, "0.0".to_string()),
                LoadI8 { dst, imm } => (dst, imm.to_string()),
                LoadI32 { dst, imm } => (dst, imm.to_string()),
                Mov { dst, src } => (dst, format!("w{src}")),
                AddI8N { dst, src, imm } => (dst, format!("w{src} + ({imm})")),
                Add { dst, a, b } | AddN { dst, a, b } => (dst, format!("w{a} + w{b}")),
                Sub { dst, a, b } => (dst, format!("w{a} - w{b}")),
                Mul { dst, a, b } => (dst, format!("w{a} * w{b}")),
                Mod { dst, a, b } => (dst, format!("aot_fmod(w{a}, w{b})")),
                GetByVal { dst, obj, .. }
                    if !self.stores.is_empty()
                        && self.loop_arrays.contains(obj)
                        && !index_arrays.contains(obj) =>
                {
                    // Private doubles never enter a tagged slot. Stores, exits
                    // and returns still canonicalize NaNs before publication.
                    let _ = writeln!(
                        out,
                        "        memcpy(&w{dst}, data{obj} + (size_t)({index}) * 8u, 8);"
                    );
                    continue;
                }
                GetByVal { dst, obj, .. } => {
                    let kind = if self.loop_arrays.contains(obj) && !index_arrays.contains(obj) {
                        "8u".to_string()
                    } else {
                        format!("kind{obj}")
                    };
                    (
                        dst,
                        format!("u64_to_f64({prefix}_ta_hoist_load(data{obj}, {kind}, {index}))"),
                    )
                }
                Call2 { dst, a0, a1, .. } => {
                    let _ = writeln!(out, "        if (w{a1} != 2.0) goto walk_{miss}_{top};");
                    (dst, format!("w{a0} * w{a0}"))
                }
                branch => {
                    let target = fa.pc_to_idx[&branch.jump_target().unwrap()];
                    let then = self.edge(ctx, fa, top, i, target);
                    let reg = if op_use_def(op, fa.meta.num_regs).0 == exact {
                        "wi"
                    } else {
                        "w"
                    };
                    let cond = match branch {
                        Jmp { .. } | Jmp32 { .. } => {
                            let _ = writeln!(out, "        {then}");
                            continue;
                        }
                        JLess { a, b, .. } | JLessN { a, b, .. } => format!("{reg}{a} < {reg}{b}"),
                        JStrictEq { a, b, .. } => format!("{reg}{a} == {reg}{b}"),
                        JStrictNeq { a, b, .. } => format!("{reg}{a} != {reg}{b}"),
                        JStrictEqI8 { a, imm, .. } => format!("{reg}{a} == {imm}"),
                        JStrictNeqI8 { a, imm, .. } => format!("{reg}{a} != {imm}"),
                        _ => unreachable!(),
                    };
                    let otherwise = self.edge(ctx, fa, top, i, i + 1);
                    let _ = writeln!(
                        out,
                        "        if ({cond}) {{ {then} }} else {{ {otherwise} }}"
                    );
                    continue;
                }
            };
            let _ = writeln!(out, "        w{} = {};", expr.0, expr.1);
        }
        let _ = writeln!(out, "      walk_commit_{top}: ;");
        for r in integers.recheck.iter() {
            guard_word(out, r, top);
        }
        for &(i, obj) in &self.stores {
            if index_arrays.contains(obj) {
                let _ = writeln!(
                    out,
                    "        memcpy(data{obj} + (size_t)at{i} * 4u, &value{i}, 4);"
                );
            } else {
                let _ = writeln!(
                    out,
                    "        {prefix}_ta_hoist_store(data{obj}, 8u, at{i}, value{i});"
                );
            }
        }
        for r in self.carried.iter() {
            let _ = writeln!(out, "        saved{r} = w{r};");
        }
        let _ = writeln!(
            out,
            "      }}\n      walk_restore_{top}: if (turns) {{\n        budget -= turns;"
        );
        for r in self.carried.iter() {
            let _ = writeln!(out, "        r{r} = f64_to_u64(saved{r});");
        }
        for n in 0..ctx.cse.num_slots {
            let _ = writeln!(out, "        _cse_hdr_{n} = 0u;");
        }
        out.push_str("      }\n");
        if self.entry != self.top {
            let _ = writeln!(out, "      goto L_pc_{};", fa.insts[top].pc);
        }
    }
}

pub(crate) fn plan(fa: &FuncAnalysis) -> BTreeMap<usize, Walk> {
    if !fa.has_loops {
        return BTreeMap::new();
    }
    // A short continue arm can close early at the same header as a larger
    // loop. Count all backedges before deciding where to insert a guard.
    let mut backs = BTreeMap::new();
    for (i, inst) in fa.insts.iter().enumerate() {
        if let Some(pc) = inst.op.jump_target().filter(|pc| *pc < inst.pc)
            && let Some(&top) = fa.pc_to_idx.get(&pc)
        {
            backs
                .entry(top)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
    }
    backs
        .into_iter()
        .filter_map(|(top, back)| {
            let walk = Walk::plan(fa, top, back?)?;
            Some((walk.entry, walk))
        })
        .collect()
}
