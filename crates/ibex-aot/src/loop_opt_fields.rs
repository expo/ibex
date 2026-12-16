//! @ref LLP 0004#property-loops-2026-12-12 — hoist two sets of own slots,
//! keeping each write committed when a later instruction misses.
use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(crate) struct FieldLoop<'a> {
    pub(crate) body: &'a [Inst],
    pub(crate) backedge: usize,
    /// The test of a rotated loop. `None` if the backedge is unconditional.
    test: Option<&'a Inst>,
    pub(crate) exit: &'a [Inst],
    pub(crate) writes: BTreeSet<u16>,
    pub(crate) seed: u8,
    pub(crate) slots: BTreeMap<u16, u8>,
}

fn op_regs(op: crate::analyze::DecodedOp, out: &mut BTreeSet<u8>) {
    match op {
        GetById { obj, dst, .. } => {
            out.insert(obj);
            out.insert(dst);
        }
        PutById { obj, val, .. } => {
            out.insert(obj);
            out.insert(val);
        }
        Mov { dst, src } => {
            out.insert(dst);
            out.insert(src);
        }
        JTrue { cond, .. } | JFalse { cond, .. } => {
            out.insert(cond);
        }
        JLess { a, b, .. } => {
            out.insert(a);
            out.insert(b);
        }
        Lt { dst, a, b } | Gt { dst, a, b } => {
            out.insert(dst);
            out.insert(a);
            out.insert(b);
        }
        _ => {}
    }
}

fn op_dst(op: crate::analyze::DecodedOp) -> Option<u8> {
    match op {
        GetById { dst, .. } | Mov { dst, .. } | Lt { dst, .. } | Gt { dst, .. } => Some(dst),
        _ => None,
    }
}

/// The first loop with an unconditional backedge, which the traversal entries extend.
pub(crate) fn find(fa: &FuncAnalysis) -> Option<FieldLoop<'_>> {
    find_all(fa).into_iter().find(|fl| fl.test.is_none())
}

pub(crate) fn find_all(fa: &FuncAnalysis) -> Vec<FieldLoop<'_>> {
    if !fa.has_loops || !fa.handlers.is_empty() {
        return Vec::new();
    }
    let mut free = 0;
    fa.insts.iter().enumerate().filter_map(|(end, inst)| {
        let test = match inst.op {
            Jmp { .. } | Jmp32 { .. } => None,
            JTrue { .. } | JFalse { .. } | JLess { .. } => Some(inst),
            _ => return None,
        };
        let target = inst.op.jump_target()?;
        if target < free {
            return None;
        }
        let start = *fa.pc_to_idx.get(&target)?;
        if start >= end || end - start > 64 || fa.counted_loops.contains_key(&target) {
            return None;
        }
        let body = &fa.insts[start..end];
        let mut seed = None;
        let mut slots = BTreeMap::new();
        let mut reads = BTreeMap::new();
        let mut accesses = 0;
        for i in body {
            if i.op.jump_target().is_some_and(|t| t <= i.pc) {
                return None;
            }
            match i.op {
                GetById { atom, ic, .. } | PutById { atom, ic, .. } => {
                    let write = matches!(i.op, PutById { .. });
                    if write {
                        seed.get_or_insert(ic);
                        slots.entry(atom).or_insert(ic);
                    } else {
                        reads.entry(atom).or_insert(ic);
                    }
                    accesses += 1;
                }
                Mov { .. }
                | JTrue { .. }
                | JFalse { .. }
                | Jmp { .. }
                | Jmp32 { .. }
                | JLess { .. }
                | Gt { .. }
                | Lt { .. } => (),
                _ => return None,
            }
        }
        // A writable own data slot is readable, but a read cache alone
        // never authorizes a write. Prefer the first put for each key.
        let writes: BTreeSet<u16> = slots.keys().copied().collect();
        for (atom, ic) in reads {
            slots.entry(atom).or_insert(ic);
        }
        if slots.len() > 8 || accesses < 2 * slots.len() {
            return None;
        }
        // Continue past a break through a straight-line run of link
        // rewrites. Every store must already have a write proof in the loop.
        let tail = &fa.insts[end + 1..];
        let n = tail
            .iter()
            .take(12)
            .take_while(|i| {
                matches!(i.op,
                    GetById { atom, .. } | PutById { atom, .. } if writes.contains(&atom)
                )
            })
            .count();
        let exit = if test.is_none()
            && n >= 2
            && n < tail.len()
            && !tail[1..=n].iter().any(|i| fa.label_pcs.contains(&i.pc))
            && body.iter().any(|i| i.op.jump_target() == Some(tail[0].pc))
        {
            &tail[..n]
        } else {
            &[]
        };
        let fl = FieldLoop {
            exit,
            body,
            backedge: inst.pc,
            test,
            writes,
            seed: seed?,
            slots,
        };
        free = fl.last() + 1;
        Some(fl)
    })
    .take(2)
    .collect()
}

// Facts hold only on paths through the guarded copy of the loop. Its
// Stores to an already checked receiver cannot change shape. A transition
// only applies to a shape outside the two checked shapes, so it cannot
// alias a checked receiver. Any store may invalidate a previous read.
#[derive(Clone, Default)]
pub(crate) struct Facts {
    pub(crate) checked: BTreeMap<u8, usize>,
    pub(crate) reads: BTreeMap<(u8, u16), u8>,
    // A shadow link survives reuse of the destination register. Every
    // incoming path must have populated the same local for this receiver.
    pub(crate) links: BTreeSet<(u8, u16)>,
    // Each name identifies a dominating native double, not a mutable slot.
    pub(crate) doubles: BTreeMap<u8, String>,
    // Each name identifies a dominating 28-bit fraction SmallValue local (frac mode).
    pub(crate) fracs: BTreeMap<u8, String>,
}

impl Facts {
    pub(crate) fn join(&mut self, other: &Self) {
        self.links.retain(|pair| other.links.contains(pair));
        self.doubles
            .retain(|r, name| other.doubles.get(r) == Some(name));
        self.fracs
            .retain(|r, name| other.fracs.get(r) == Some(name));
        self.checked.retain(|r, p| other.checked.get(r) == Some(p));
        self.reads.retain(|k, v| other.reads.get(k) == Some(v));
    }

    fn kill(&mut self, dst: u8) {
        self.links.retain(|&(r, _)| r != dst);
        self.doubles.remove(&dst);
        self.fracs.remove(&dst);
        self.checked.remove(&dst);
        self.reads.retain(|&(obj, _), v| obj != dst && *v != dst);
    }

    pub(crate) fn advance(&mut self, inst: &Inst) {
        match inst.op {
            GetById { obj, dst, atom, .. } => {
                self.checked.entry(obj).or_insert(inst.pc);
                let number = self
                    .reads
                    .get(&(obj, atom))
                    .and_then(|r| self.doubles.get(r))
                    .cloned();
                let frac = self
                    .reads
                    .get(&(obj, atom))
                    .and_then(|r| self.fracs.get(r))
                    .cloned();
                let proof = self
                    .reads
                    .get(&(obj, atom))
                    .and_then(|r| self.checked.get(r))
                    .copied();
                self.kill(dst);
                if let Some(name) = number {
                    self.doubles.insert(dst, name);
                }
                if let Some(name) = frac {
                    self.fracs.insert(dst, name);
                }
                if let Some(pc) = proof {
                    self.checked.insert(dst, pc);
                }
                if obj != dst {
                    self.reads.insert((obj, atom), dst);
                }
            }
            PutById { .. } => {
                // A previously unchecked receiver can gain an own slot.
                // Its post-store shape is not proven until the next access.
                self.reads.clear();
            }
            Mov { dst, src } => {
                let proof = self.checked.get(&src).copied();
                let number = self.doubles.get(&src).cloned();
                let frac = self.fracs.get(&src).cloned();
                self.kill(dst);
                if let Some(name) = number {
                    self.doubles.insert(dst, name);
                }
                if let Some(name) = frac {
                    self.fracs.insert(dst, name);
                }
                if let Some(pc) = proof {
                    self.checked.insert(dst, pc);
                }
            }
            Gt { dst, .. } | Lt { dst, .. } => self.kill(dst),
            _ => (),
        }
    }
}

/// Declare the probe counters and return the resets to run before each traversal.
pub(crate) fn declare(
    out: &mut String,
    loops: &[FieldLoop<'_>],
    ctx: &crate::emit::EmitCtx<'_>,
) -> String {
    // A cold cache needs one ordinary iteration. After two misses in a row,
    // stop probing this loop for the rest of the activation.
    for fl in loops {
        let _ = writeln!(out, "    unsigned _field_tries_{} = 2u;", fl.body[0].pc);
    }
    let mut resets = String::new();
    for id in 0..ctx.cse.num_slots {
        let _ = writeln!(resets, "        _cse_hdr_{id} = 0u;");
    }
    for id in 0..ctx.glicm_plan.loops.len() {
        let _ = writeln!(resets, "        _glicm_ok_{id} = 0u;");
    }
    for id in 0..ctx.ta_plan.loops.len() {
        let _ = writeln!(resets, "        _tah_ok_{id} = 0u;");
    }
    for id in 0..ctx.dv_plan.loops.len() {
        let _ = writeln!(resets, "        _dvh_ok_{id} = 0u; _dvh_ret_{id} = 4u;");
    }
    resets
}

impl FieldLoop<'_> {
    /// The last instruction with a continuation in ordinary code.
    fn last(&self) -> usize {
        self.exit.last().or(self.test).unwrap_or_else(|| self.body.last().unwrap()).pc
    }

    // @ref LLP 0004#property-loops-2026-12-12 — execute a pure predicate
    // and a private record constructor before entering the traversal.
    // Keep the original entry as a continuation for every failed guard.
    pub(crate) fn entry(&self, out: &mut String, ctx: &crate::emit::EmitCtx<'_>) {
        if let Some(code) = self.bound_entry(ctx) {
            out.push_str(&code);
        }
    }

    fn bound_entry(&self, ctx: &crate::emit::EmitCtx<'_>) -> Option<String> {
        let f = ctx.fa;
        if ctx.frame_backed || !ctx.hints.has_pair || f.meta.flags != 0 || f.meta.num_regs > 32 {
            return None;
        }
        let start = self.body[0].pc;
        let hi = *f.pc_to_idx.get(&start)?;
        if !(4..=24).contains(&hi) {
            return None;
        }
        let LoadThis(tv) = f.insts[0].op else {
            return None;
        };
        let CallProp0 { obj, atom, ic, dst } = f.insts[1].op else {
            return None;
        };
        let JFalse { cond, target } = f.insts[2].op else {
            return None;
        };
        if obj != tv || dst == tv || cond != dst || target <= f.insts[2].pc || target >= start {
            return None;
        }
        let (id, field, slot) = ctx
            .hints
            .method_targets
            .get(&atom)?
            .iter()
            .find_map(|&id| {
                let g = ctx.hints.analyses[id as usize].as_ref()?;
                if !ctx.hints.compiled_fns.contains(&id)
                    || g.meta.flags != 0
                    || g.meta.num_params != 0
                    || g.meta.num_regs > 24
                    || !g.handlers.is_empty()
                    || g.insts.len() != 4
                {
                    return None;
                }
                let ops: [_; 4] = std::array::from_fn(|i| g.insts[i].op);
                match ops {
                    [
                        LoadThis(t),
                        GetById { obj, atom, ic, dst },
                        Not { dst: d, src },
                        Ret(r),
                    ] if t == obj && dst == src && r == d => Some((id, atom, ic)),
                    _ => None,
                }
            })?;
        // The helper accepts any live pair constructor. Reserve enough
        // register space for all candidates, including a rebound constructor.
        let space = ctx
            .hints
            .analyses
            .iter()
            .flatten()
            .filter(|g| crate::capture_group::pair(g))
            .map(|g| g.meta.num_regs)
            .max()?
            .max(24);
        let prefix = ctx.prefix;
        let mut used_v = BTreeSet::new();
        for r in f.live_in[0].iter() {
            used_v.insert(r);
        }
        used_v.insert(tv);
        used_v.insert(dst);
        for inst in &f.insts[*f.pc_to_idx.get(&target)?..hi] {
            match inst.op {
                GetGlobalById { dst, .. } | LoadNull(dst) | LoadUndef(dst) => {
                    used_v.insert(dst);
                }
                GetById { obj, dst, .. } => {
                    used_v.insert(obj);
                    used_v.insert(dst);
                }
                Mov { dst, src } => {
                    used_v.insert(dst);
                    used_v.insert(src);
                }
                Construct { dst, base, argc: 2 } => {
                    used_v.insert(dst);
                    used_v.insert(base);
                    used_v.insert(base + 2);
                    used_v.insert(base + 3);
                }
                _ => return None,
            }
        }
        let mut code = format!("    do {{ /* bound traversal entry */
        uint64_t tv=fp->this_val,root; uint32_t method;
        if ((tv&PTAG_MASK)!=PTAG_OBJECT || budget<=2u || vm->gc_stress ||
            vm->fuel_remaining_u64!=UINT64_MAX || fp+1>=vm->frames_end ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<{space} || vm->aot_depth>=IBEX_AOT_MAX_DEPTH) break;
        if (!aot_proto_method(vm,cage,(uint32_t)tv,&ics[{ic}],&method) ||
            cage[method]!=CELL_CLOSURE || rd_u32(cage+method+4)!={id}u ||
            rd_u32(cage+method+20)!=vm->cur_module_id || vm->funcs[{id}].aot_fn!={prefix}_fn_{id} ||
            !vm->funcs[{id}].ics || !inline_pic_get_own_props(cage,(uint32_t)tv,&vm->funcs[{id}].ics[{slot}],&root) ||
            (root&PTAG_MASK)!=PTAG_OBJECT) break;
");
        for &r in &used_v {
            if f.live_in[0].contains(r) {
                writeln!(code, "        uint64_t v_{r}=r{r};").ok()?;
            } else {
                writeln!(code, "        uint64_t v_{r}=ETAG_UNDEFINED;").ok()?;
            }
        }
        writeln!(code, "        v_{tv}=tv;v_{dst}=ETAG_FALSE;").ok()?;
        let mut allocated = false;
        let mut reused = false;
        for inst in &f.insts[*f.pc_to_idx.get(&target)?..hi] {
            let d = match inst.op {
                GetGlobalById { dst, ic, .. } if !allocated => {
                    writeln!(code,"        if(!inline_pic_get_own_props(cage,vm->global_obj,&ics[{ic}],&v_{dst}))break;").ok()?;
                    dst
                }
                GetById { obj, atom, dst, .. } if obj == tv && atom == field => {
                    writeln!(code, "        v_{dst}=root;").ok()?;
                    reused = true;
                    dst
                }
                GetById { dst, obj, ic, .. } if !allocated => {
                    writeln!(code,"        {{
            if((v_{obj}&PTAG_MASK)!=PTAG_OBJECT)break;
            uint32_t p=(uint32_t)v_{obj};
            if(cage[p]==CELL_CLOSURE)p=rd_u32(cage+p+16);
            if(!p||cage[p]!=CELL_OBJECT||!inline_pic_get_own_props(cage,p,&ics[{ic}],&v_{dst}))break;
        }}").ok()?;
                    dst
                }
                LoadNull(dst) => {
                    writeln!(code, "        v_{dst}=ETAG_NULL;").ok()?;
                    dst
                }
                LoadUndef(dst) => {
                    writeln!(code, "        v_{dst}=ETAG_UNDEFINED;").ok()?;
                    dst
                }
                Mov { dst, src } => {
                    writeln!(code, "        v_{dst}=v_{src};").ok()?;
                    dst
                }
                Construct { dst, base, argc: 2 } if !allocated => {
                    // Only infallible moves and a proven root read follow
                    // publication. The pair helper rolls back its own miss.
                    let b = usize::from(base);
                    writeln!(
                        code,
                        "        if(!{prefix}_pair(vm,cage,v_{b},v_{},v_{},&v_{dst}))break;",
                        b + 2,
                        b + 3
                    )
                    .ok()?;
                    allocated = true;
                    dst
                }
                _ => return None,
            };
            if d == tv {
                return None;
            }
        }
        if !allocated || !reused {
            return None;
        }
        for r in f.live_in[hi].iter() {
            writeln!(code, "        r{r}=v_{r};").ok()?;
        }
        writeln!(
            code,
            "        budget-=2u; goto L_pc_{start};
    }} while(0);"
        )
        .ok()?;
        Some(code)
    }

    /// Rotated loops are mostly list walks over one shape. Their homogeneous
    /// path admits only that shape, so every access has a fixed slot. Their
    /// written fields can hold any value that fits a slot, not only links.
    fn one_shape(&self) -> bool {
        self.test.is_some()
    }

    pub(crate) fn layout_root(&self) -> Option<u8> {
        if let GetById { obj, atom, .. } = self.body[0].op
            && (self.one_shape()
                || !self.writes.contains(&atom)
                    && self
                        .body
                        .iter()
                        .filter(|i| matches!(i.op, GetById { atom: a, .. } if a == atom))
                        .count()
                        >= 2)
        {
            Some(obj)
        } else {
            None
        }
    }

    pub(crate) fn inv_inputs(&self) -> Vec<u8> {
        let mut inputs = BTreeSet::new();
        let mut defs = BTreeSet::new();
        for op in self.body {
            match op.op {
                JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } => inputs.extend([a, b]),
                _ => (),
            }
            if let Some(d) = op_dst(op.op) {
                defs.insert(d);
            }
        }
        inputs.difference(&defs).copied().collect()
    }

    pub(crate) fn used_regs(&self) -> Vec<u8> {
        let mut regs = BTreeSet::new();
        for op in self.body.iter().chain(self.exit).chain(self.test) {
            op_regs(op.op, &mut regs);
        }
        regs.into_iter().collect()
    }

    pub(crate) fn can_frac(&self, fa: &FuncAnalysis, inv_inputs: &[u8]) -> bool {
        if inv_inputs.is_empty() {
            return false;
        }
        let mut facts = Facts::default();
        for &r in inv_inputs {
            facts.fracs.insert(r, format!("field_frac_{r}"));
        }
        let mut incoming = BTreeMap::<usize, Facts>::new();
        let mut fallthrough = true;
        let mut frac_dsts = BTreeSet::new();
        for (i, op) in self.body.iter().enumerate() {
            if let Some(from) = incoming.remove(&op.pc) {
                if fallthrough {
                    facts.join(&from);
                } else {
                    facts = from;
                }
            } else if !fallthrough {
                facts = Facts::default();
                for &r in inv_inputs {
                    facts.fracs.insert(r, format!("field_frac_{r}"));
                }
            }
            let numeric = match op.op {
                GetById { dst, obj, atom, .. }
                    if !self.writes.contains(&atom)
                        && !facts.reads.contains_key(&(obj, atom))
                        && self.body.get(i + 1).is_some_and(|next| {
                            matches!(next.op, JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } if a == dst || b == dst)
                        }) =>
                {
                    Some(dst)
                }
                _ => None,
            };
            match op.op {
                JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. }
                    if !facts.fracs.contains_key(&a) || !facts.fracs.contains_key(&b) =>
                {
                    return false;
                }
                _ => {}
            }
            facts.advance(op);
            if let Some(dst) = numeric {
                frac_dsts.insert(dst);
                facts.fracs.insert(dst, format!("field_fsv_{}", op.pc));
            }
            if let Some(t) = op.op.jump_target() {
                incoming
                    .entry(t)
                    .and_modify(|f| f.join(&facts))
                    .or_insert_with(|| facts.clone());
            }
            fallthrough = !matches!(op.op, Jmp { .. } | Jmp32 { .. });
        }
        if frac_dsts.is_empty() {
            return false;
        }
        // Verify no register in `frac_dsts` is read by a non-comparison op or live at any
        // bailout (`GetById`/`PutById`) or exit target outside the loop.
        for op in self.body.iter().chain(self.exit.iter()) {
            match op.op {
                GetById { obj, .. } if frac_dsts.contains(&obj) => return false,
                PutById { obj, val, .. } if frac_dsts.contains(&obj) || frac_dsts.contains(&val) => {
                    return false;
                }
                Mov { src, .. } if frac_dsts.contains(&src) => return false,
                JTrue { cond, .. } | JFalse { cond, .. } if frac_dsts.contains(&cond) => {
                    return false;
                }
                _ => {}
            }
            if matches!(op.op, GetById { .. } | PutById { .. })
                && let Some(&idx) = fa.pc_to_idx.get(&op.pc)
                && frac_dsts.iter().any(|&r| fa.live_in[idx].contains(r))
            {
                return false;
            }
            if let Some(t) = op.op.jump_target()
                && t > self.backedge
                && let Some(&idx) = fa.pc_to_idx.get(&t)
                && frac_dsts.iter().any(|&r| fa.live_in[idx].contains(r))
            {
                return false;
            }
        }
        if let Some(after) = self.exit.first().or(self.test)
            && let Some(&idx) = fa.pc_to_idx.get(&after.pc)
            && frac_dsts.iter().any(|&r| fa.live_in[idx].contains(r))
        {
            return false;
        }
        true
    }

    pub(crate) fn collect_targets(&self) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let start = self.body[0].pc;
        let mut miss_pcs = BTreeSet::new();
        let mut ext_pcs = BTreeSet::new();
        miss_pcs.insert(start);
        miss_pcs.extend(self.test.map(|i| i.pc));
        for op in self.body.iter().chain(self.exit.iter()) {
            if matches!(
                op.op,
                GetById { .. } | PutById { .. } | JLess { .. } | Gt { .. } | Lt { .. }
            ) {
                miss_pcs.insert(op.pc);
            }
            if let Some(t) = op.op.jump_target()
                && t > self.backedge
                && !self.exit.first().is_some_and(|i| i.pc == t)
            {
                ext_pcs.insert(t);
            }
        }
        (miss_pcs, ext_pcs)
    }

    /// Emit an outlined `noinline` helper for the homogeneous `layout` path so LLVM allocates
    /// every loop variable in registers without interference from fallback slow paths.
    pub(crate) fn emit_helper(
        &self,
        out: &mut String,
        fa: &FuncAnalysis,
        prefix: &str,
        fn_id: u32,
        frame_backed: bool,
    ) {
        if frame_backed || self.layout_root().is_none() {
            return;
        }
        let start = self.body[0].pc;
        let used = self.used_regs();
        let inv_inputs = self.inv_inputs();
        let use_frac = self.can_frac(fa, &inv_inputs);
        let (miss_pcs, ext_pcs) = self.collect_targets();
        let start_idx = fa.pc_to_idx[&start];

        let _ = writeln!(out, "typedef struct {{");
        for &r in &used {
            let _ = writeln!(out, "    uint64_t r{r};");
        }
        let _ = writeln!(out, "    uint32_t budget, sh0, sh1, maxslot;");
        for &atom in self.slots.keys() {
            let _ = writeln!(out, "    uint32_t s{atom}a;");
            if self.writes.contains(&atom) {
                let _ = writeln!(out, "    uint32_t s{atom}b;");
            }
        }
        let _ = writeln!(
            out,
            "}} {prefix}_floop_st_{fn_id}_{start};
static __attribute__((noinline)) int32_t {prefix}_floop_{fn_id}_{start}(
    VmState *vm, uint8_t *cage, const Pic4 *ics, {prefix}_floop_st_{fn_id}_{start} *st,
    uint64_t field_mask, uint64_t field_expected) {{
    uint32_t budget = st->budget, sh0 = st->sh0, sh1 = st->sh1, maxslot = st->maxslot;
    uint32_t field_young = vm->nursery_start, field_span = vm->nursery_size;
    int32_t _floop_ret = 0;"
        );
        for &atom in self.slots.keys() {
            let _ = writeln!(out, "    uint32_t s{atom}a = st->s{atom}a;");
            if self.writes.contains(&atom) {
                let _ = writeln!(out, "    uint32_t s{atom}b = st->s{atom}b;");
            }
        }
        for &r in &used {
            if fa.live_in[start_idx].contains(r) {
                let _ = writeln!(out, "    uint64_t r{r} = st->r{r};");
            } else {
                let _ = writeln!(out, "    uint64_t r{r} = ETAG_UNDEFINED;");
            }
        }
        let mut facts = Facts::default();
        for &r in &inv_inputs {
            let _ = writeln!(out, "    double field_input_{r} = u64_to_f64(r{r});");
            facts.doubles.insert(r, format!("field_input_{r}"));
        }
        if use_frac {
            let mut frac_facts = Facts::default();
            let mut cond = String::new();
            for &r in &inv_inputs {
                let _ = writeln!(
                    out,
                    "    uint32_t field_frac_{r} = 0u;
    if ((r{r} & 0x1ffffffu) == 0u && r{r} < UINT64_C(0x3ff0000000000000)) {{
        double _sc = field_input_{r} * 0x1p28;
        uint32_t _fn = (uint32_t)_sc;
        if (_fn && (double)_fn == _sc) field_frac_{r} = (_fn << 3) | 0x80000007u;
    }}"
                );
                if !cond.is_empty() {
                    cond.push_str(" && ");
                }
                let _ = write!(cond, "field_frac_{r}");
                frac_facts.fracs.insert(r, format!("field_frac_{r}"));
            }
            let _ = writeln!(out, "    if (__builtin_expect({cond}, 1)) {{");
            self.emit_body(out, frac_facts, true, true, true);
            out.push_str("    } else {\n");
            self.emit_body(out, facts, true, false, true);
            out.push_str("    }\n");
        } else {
            self.emit_body(out, facts, true, false, true);
        }
        if !self.exit.is_empty() {
            out.push_str("    /* cached property loop exit */\n");
            let mut e_facts = Facts::default();
            for op in self.exit {
                self.emit_op(out, op, &e_facts, 0, false, false, false, true);
                e_facts.advance(op);
            }
            out.push_str("    _floop_ret = 0; goto floop_bail;\n");
        }
        for &pc in &ext_pcs {
            let _ = writeln!(
                out,
                "floop_ext_{pc}: _floop_ret = -(int32_t){pc}; goto floop_bail;"
            );
        }
        for &pc in &miss_pcs {
            let _ = writeln!(
                out,
                "field_miss_{pc}: _floop_ret = (int32_t){pc}; goto floop_bail;"
            );
        }
        out.push_str("floop_bail:\n    st->budget = budget;\n");
        for &r in &used {
            let _ = writeln!(out, "    st->r{r} = r{r};");
        }
        out.push_str("    return _floop_ret;\n}\n");
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_at(
        &self,
        out: &mut String,
        fa: &FuncAnalysis,
        prefix: &str,
        fn_id: u32,
        frame_backed: bool,
        inst: &Inst,
        resets: &str,
    ) {
        let start = self.body[0].pc;
        if let Some(last) = self.exit.last()
            && inst.pc == last.pc + last.len
        {
            let _ = writeln!(out, "field_exit_done_{start}: ;");
        }
        if inst.pc < start || inst.pc > self.last() {
            return;
        }
        if inst.pc == start {
            let seed = self.seed;
            let _ = writeln!(
                out,
                "    {{ /* cached property loop */
        uint32_t sh0 = ics[{seed}].entries[0].shape_id, sh1 = ics[{seed}].entries[1].shape_id;
        if (!sh0 || budget <= 1u || vm->gc_stress || !_field_tries_{start}) goto field_miss_{start};
        --_field_tries_{start};
        if (!sh1) sh1 = sh0;"
            );
            for (atom, ic) in &self.slots {
                let _ = writeln!(
                    out,
                    "        uint32_t s{atom}a = aot_loop_slot(&ics[{ic}],sh0), s{atom}b = aot_loop_slot(&ics[{ic}],sh1);"
                );
            }
            // Interior exits skip the producers and the jump-site resets that
            // ordinary code has for cached headers and adjacent loops.
            out.push_str(resets);
            out.push_str("        uint32_t maxslot = 0;\n");
            for atom in self.slots.keys() {
                for side in ['a', 'b'] {
                    let _ = writeln!(
                        out,
                        "        if (s{atom}{side} > maxslot) maxslot = s{atom}{side};"
                    );
                }
            }
            let mut facts = Facts::default();
            // Keep stable comparison operands in FP registers across backedges.
            // A non-number resumes before the first operation, without coercion.
            let inv_inputs = self.inv_inputs();
            for &r in &inv_inputs {
                let _ = writeln!(
                    out,
                    "        if (r{r}>=FIRST_TAG_BITS) goto field_miss_{start};
        double field_input_{r}=u64_to_f64(r{r});"
                );
                facts.doubles.insert(r, format!("field_input_{r}"));
            }
            out.push_str(
                "        uint32_t field_young = vm->nursery_start, field_span = vm->nursery_size;\n",
            );
            // @ref LLP 0004#property-loops-2026-12-12 — version homogeneous
            // object traversals. Two IDs differing in one bit form exactly
            // the set selected by one masked comparison. Do not mask more
            // bits: that would admit unverified intermediate shapes.
            if let Some(obj) = self.layout_root() {
                let homogeneous = if self.one_shape() { "!delta" } else { "!(delta & (delta-1u))" };
                let _ = writeln!(
                    out,
                    "        uint32_t delta=sh0^sh1;
        if ({homogeneous} && (r{obj} & PTAG_MASK)==PTAG_OBJECT"
                );
                for key in self.slots.keys().filter(|a| !self.writes.contains(a)) {
                    let _ = writeln!(out, "            && s{key}a==s{key}b");
                }
                out.push_str("        ) {\n");
                let _ = writeln!(
                    out,
                    "        uint32_t cap=rd_u32(cage+(uint32_t)r{obj})>>16;
        if (maxslot < cap) {{
        uint64_t field_mask=~(((uint64_t)delta<<32)|FLAG_REMEMBERED);
        uint64_t field_expected=(((uint64_t)sh0<<32)|(cap<<16)|CELL_OBJECT)&field_mask;"
                );
                if !frame_backed {
                    let used = self.used_regs();
                    let start_idx = fa.pc_to_idx[&start];
                    let (miss_pcs, ext_pcs) = self.collect_targets();
                    let _ = writeln!(
                        out,
                        "        {prefix}_floop_st_{fn_id}_{start} _fl_st;"
                    );
                    for &r in &used {
                        if fa.live_in[start_idx].contains(r) {
                            let _ = writeln!(out, "        _fl_st.r{r} = r{r};");
                        }
                    }
                    out.push_str(
                        "        _fl_st.budget = budget; _fl_st.sh0 = sh0; _fl_st.sh1 = sh1; _fl_st.maxslot = maxslot;\n",
                    );
                    for &atom in self.slots.keys() {
                        let _ = writeln!(out, "        _fl_st.s{atom}a = s{atom}a;");
                        if self.writes.contains(&atom) {
                            let _ = writeln!(out, "        _fl_st.s{atom}b = s{atom}b;");
                        }
                    }
                    let _ = writeln!(
                        out,
                        "        int32_t _fl_res = {prefix}_floop_{fn_id}_{start}(vm, cage, ics, &_fl_st, field_mask, field_expected);
        if (budget != _fl_st.budget) _field_tries_{start} = 2u;
        budget = _fl_st.budget;"
                    );
                    for &r in &used {
                        let _ = writeln!(out, "        r{r} = _fl_st.r{r};");
                    }
                    out.push_str("        switch (_fl_res) {\n");
                    if !self.exit.is_empty() {
                        let _ = writeln!(out, "        case 0: goto field_exit_done_{start};");
                    }
                    for &pc in &ext_pcs {
                        let _ = writeln!(out, "        case -{pc}: goto L_pc_{pc};");
                    }
                    for &pc in &miss_pcs {
                        let _ = writeln!(out, "        case {pc}: goto field_miss_{pc};");
                    }
                    let _ = writeln!(out, "        default: goto field_miss_{start};\n        }}");
                } else {
                    self.emit_body(out, facts.clone(), true, false, false);
                }
                out.push_str("        }\n        }\n");
            }
            self.emit_body(out, facts, false, false, false);
            if !self.exit.is_empty() {
                out.push_str("        /* cached property loop exit */\n");
                let mut facts = Facts::default();
                for op in self.exit {
                    self.emit_op(out, op, &facts, 0, false, false, false, false);
                    facts.advance(op);
                }
                let _ = writeln!(out, "        goto field_exit_done_{start};");
            }
            out.push_str("    }\n");
        }
        if inst.pc == start
            || self.test.is_some_and(|i| i.pc == inst.pc)
            || matches!(
                inst.op,
                GetById { .. } | PutById { .. } | JLess { .. } | Gt { .. } | Lt { .. }
            )
        {
            let _ = writeln!(out, "field_miss_{}: ;", inst.pc);
        }
    }

    fn emit_body(
        &self,
        out: &mut String,
        mut facts: Facts,
        layout: bool,
        frac: bool,
        in_helper: bool,
    ) {
        let start = self.body[0].pc;
        let path = if frac {
            "frac"
        } else if layout {
            "layout"
        } else {
            "hot"
        };
        // @ref LLP 0004#property-loops-2026-12-12 — promote links that
        // feed a destructive traversal step. The shadow has no live-in.
        let links: BTreeSet<_> = self
            .body
            .iter()
            .filter_map(|inst| match inst.op {
                GetById { obj, dst, atom, .. } if obj == dst && self.writes.contains(&atom) => {
                    Some((obj, atom))
                }
                _ => None,
            })
            .collect();
        for &(obj, atom) in &links {
            let _ = writeln!(out, "        uint64_t link_{path}_{obj}_{atom};");
        }
        // Every branch points forward. The backedge discards all proofs.
        let mut incoming = BTreeMap::<usize, Facts>::new();
        let mut fallthrough = true;
        for (i, op) in self.body.iter().enumerate() {
            if let Some(from) = incoming.remove(&op.pc) {
                if fallthrough {
                    facts.join(&from);
                } else {
                    facts = from;
                }
            } else if !fallthrough {
                facts = Facts::default();
            }
            let numeric = match op.op {
                GetById { dst, obj, atom, .. }
                    if !self.writes.contains(&atom)
                        && !facts.reads.contains_key(&(obj, atom))
                        && self.body.get(i + 1).is_some_and(|next| {
                            matches!(next.op,
                            JLess{a,b,..}|Lt{a,b,..}|Gt{a,b,..} if a==dst || b==dst)
                        }) =>
                {
                    Some(dst)
                }
                _ => None,
            };
            self.emit_op(out, op, &facts, i, numeric.is_some(), layout, frac, in_helper);
            facts.advance(op);
            match op.op {
                GetById { obj, dst, atom, .. } if obj != dst && links.contains(&(obj, atom)) => {
                    let _ = writeln!(out, "        link_{path}_{obj}_{atom}=r{dst};");
                    facts.links.insert((obj, atom));
                }
                PutById { obj, atom, val, .. } => {
                    // Ignore writes to other names only when the names are
                    // proved distinct. Here we conservatively forget them.
                    facts.links.retain(|&(_, key)| key == atom);
                    for &(base, _) in &facts.links {
                        if obj != base {
                            let _ = write!(out, "        if (r{obj}==r{base}) ");
                        }
                        let _ = writeln!(out, "        link_{path}_{base}_{atom}=r{val};");
                    }
                }
                _ => (),
            }
            if let Some(dst) = numeric {
                if frac {
                    facts.fracs.insert(dst, format!("field_fsv_{}", op.pc));
                } else {
                    facts.doubles.insert(dst, format!("field_num_{}", op.pc));
                }
            }
            if let Some(t) = op.op.jump_target() {
                incoming
                    .entry(t)
                    .and_modify(|f| f.join(&facts))
                    .or_insert_with(|| facts.clone());
            }
            fallthrough = !matches!(op.op, Jmp { .. } | Jmp32 { .. });
        }
        // A continue can target the backedge itself. Route it through
        // the same debit without repeating PIC setup on every iteration.
        let _ = writeln!(out, "field_{path}_{}: ;", self.backedge);
        // A rotated loop tests its condition here. If it is false or needs
        // coercion, ordinary code repeats the test and leaves without a debit.
        let test = self.test.map(|i| match i.op {
            JTrue { cond, .. } => format!("inline_truthy(vm,cage,r{cond})"),
            JFalse { cond, .. } => format!("!inline_truthy(vm,cage,r{cond})"),
            JLess { a, b, .. } => format!(
                "r{a} < FIRST_TAG_BITS && r{b} < FIRST_TAG_BITS && u64_to_f64(r{a}) < u64_to_f64(r{b})"
            ),
            _ => unreachable!(),
        });
        if let Some(test) = test {
            let _ = writeln!(out, "        if (!({test})) goto field_miss_{};", self.backedge);
        }
        if !in_helper {
            let _ = writeln!(out, "        _field_tries_{start} = 2u;");
        }
        let _ = writeln!(out, "        if (--budget > 1u) goto field_{path}_{start};");
        // With one unit remaining, start the next iteration in ordinary
        // code. Its backedge handles the next refill or pause.
        let _ = writeln!(out, "        goto field_miss_{start};");
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_op(
        &self,
        out: &mut String,
        inst: &Inst,
        facts: &Facts,
        index: usize,
        numeric: bool,
        layout: bool,
        frac: bool,
        in_helper: bool,
    ) {
        let path = if frac {
            "frac"
        } else if layout {
            "layout"
        } else {
            "hot"
        };
        let pc = inst.pc;
        let _ = writeln!(out, "field_{path}_{pc}: ;");
        let target = inst
            .op
            .jump_target()
            .map(|t| {
                if t <= self.backedge {
                    format!("field_{path}_{t}")
                } else if self.exit.first().is_some_and(|i| i.pc == t) {
                    format!("field_hot_{t}")
                } else if in_helper {
                    format!("floop_ext_{t}")
                } else {
                    format!("L_pc_{t}")
                }
            })
            .unwrap_or_default();
        match inst.op {
            GetById { obj, atom, .. } | PutById { obj, atom, .. } => {
                if let GetById { dst, .. } = inst.op
                    && dst == obj
                    && facts.links.contains(&(obj, atom))
                {
                    let _ = writeln!(
                        out,
                        "        r{dst}=link_{path}_{obj}_{atom}; /* forwarded link */"
                    );
                    return;
                }
                if let GetById { dst, .. } = inst.op
                    && let Some(&r) = facts.reads.get(&(obj, atom))
                {
                    if dst != r {
                        let _ = writeln!(out, "        r{dst} = r{r}; /* proven own read */");
                    }
                    return;
                }
                if numeric {
                    if frac {
                        let _ = writeln!(out, "        uint32_t field_fsv_{pc};");
                    } else {
                        let _ = writeln!(out, "        double field_num_{pc};");
                    }
                }
                let proof = facts.checked.get(&obj).copied().unwrap_or(pc);
                if proof == pc {
                    let _ = writeln!(out, "        uint32_t shape_{pc};");
                }
                out.push_str("        {\n");
                if proof == pc {
                    let _ = writeln!(
                        out,
                        "            if ((r{obj} & PTAG_MASK) != PTAG_OBJECT) goto field_miss_{pc};"
                    );
                }
                let _ = writeln!(out, "            uint8_t *o = cage + (uint32_t)r{obj};");
                if proof == pc {
                    let _ = writeln!(
                        out,
                        "            uint64_t h; memcpy(&h,o,8);
            shape_{pc} = h >> 32;"
                    );
                    if layout && (self.one_shape() || matches!(inst.op, GetById { .. })) {
                        let _ = writeln!(
                            out,
                            "            if ((h & field_mask) != field_expected) goto field_miss_{pc};"
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "            if ((h & (0xffffu & ~FLAG_REMEMBERED)) != CELL_OBJECT) goto field_miss_{pc};"
                        );
                    }
                }
                if layout && (self.one_shape() || !self.writes.contains(&atom)) {
                    let _ = writeln!(out, "            uint32_t slot = s{atom}a;");
                } else {
                    let _ = writeln!(
                        out,
                        "            uint32_t slot = shape_{proof} == sh0 ? s{atom}a : s{atom}b;"
                    );
                }
                if proof == pc {
                    if let PutById { ic, val, .. } = inst.op
                        && !(layout && self.one_shape())
                    {
                        // @ref LLP 0004#property-loops-2026-12-12 — an initial
                        // link write often adds a field before joining the tree.
                        // Validate the value before changing the shape. The
                        // remaining store and barrier cannot deopt or collect.
                        let _ = writeln!(
                            out,
                            "            if (shape_{pc} != sh0 && shape_{pc} != sh1) {{
                const PicEntry *e = ics[{ic}].entries;
                if (e->shape_id != shape_{pc}) {{
                    if (e[1].shape_id == shape_{pc}) e++;
                    else if (e[2].shape_id == shape_{pc}) e += 2;
                    else if (e[3].shape_id == shape_{pc}) e += 3;
                    else goto field_miss_{pc};
                }}
                if (!shape_{pc} || e->kind_epoch != (PIC_ADD_INLINE | (vm->proto_epoch << 8)) ||
                    ((r{val} & PTAG_MASK) != PTAG_OBJECT && r{val} != ETAG_NULL) || !e->aux_u32 ||
                    e->slot >= (uint16_t)(h >> 16)) goto field_miss_{pc};
                slot = e->slot; memcpy(o + OFF_HDR_EXTRA, &e->aux_u32, 4);
            }} else if (maxslot >= (uint16_t)(h >> 16)) goto field_miss_{pc};"
                        );
                    } else if !layout {
                        let _ = writeln!(
                            out,
                            "            if ((shape_{pc} != sh0 && shape_{pc} != sh1) ||
                maxslot >= (uint16_t)(h >> 16)) goto field_miss_{pc};"
                        );
                    }
                }
                out.push_str(
                    "            uint8_t *addr = o + OFF_OBJ_SLOTS + slot * 4u;
            uint32_t sv;\n",
                );
                match inst.op {
                    GetById { dst, .. } if self.one_shape() && !numeric => {
                        let _ = writeln!(out, "            memcpy(&sv,addr,4); r{dst} = unpack_sv(cage,sv);");
                    }
                    PutById { val, .. } if self.one_shape() => {
                        let _ = writeln!(
                            out,
                            "            if (!aot_store_slot(vm,cage,(uint32_t)r{obj},OFF_OBJ_SLOTS+slot*4u,r{val})) goto field_miss_{pc};"
                        );
                    }
                    GetById { dst, .. } if self.writes.contains(&atom) => {
                        let _ = writeln!(
                            out,
                            "            memcpy(&sv,addr,4);
            if ((sv & STAG_MASK) == STAG_OBJECT) r{dst} = PTAG_OBJECT | sv;
            else if (sv == SV_NULL) r{dst} = ETAG_NULL;
            else goto field_miss_{pc};"
                        );
                    }
                    GetById { .. } if numeric && frac => {
                        let _ = writeln!(
                            out,
                            "            memcpy(&sv,addr,4);
            if (__builtin_expect(!sv_is_fraction(sv), 0)) goto field_miss_{pc};
            field_fsv_{pc} = sv;"
                        );
                    }
                    GetById { dst, .. } if numeric => {
                        // Canonicalize only the VM representation. The native
                        // double is valid for ordered comparisons even on NaN.
                        let _ = writeln!(
                            out,
                            "            memcpy(&sv,addr,4);
            if (sv_is_fraction(sv)) field_num_{pc} = sv_fraction(sv);
            else if ((sv & STAG_MASK) == STAG_BOXED_DOUBLE) {{
                memcpy(&field_num_{pc},cage + (sv & ~STAG_MASK) + OFF_BD_VALUE,8);
            }} else if ((sv & STAG_MASK) == STAG_SMI) field_num_{pc} = (double)((int32_t)sv >> 3);
            else goto field_miss_{pc};
            r{dst} = f64_to_u64(field_num_{pc});"
                        );
                    }
                    GetById { dst, .. } => {
                        let _ = writeln!(
                            out,
                            "            memcpy(&sv,addr,4);
            if ((sv & STAG_MASK) == STAG_OBJECT) r{dst} = PTAG_OBJECT | sv;
            else if ((sv & STAG_MASK) == STAG_BOXED_DOUBLE) {{
                double d; memcpy(&d,cage + (sv & ~STAG_MASK) + OFF_BD_VALUE,8);
                r{dst} = f64_to_u64(d);
            }} else r{dst} = unpack_sv(cage,sv);"
                        );
                    }
                    PutById { val, .. } => {
                        let _ = writeln!(out,"            if ((r{val} & PTAG_MASK) == PTAG_OBJECT) sv = (uint32_t)r{val};
            else if (r{val} == ETAG_NULL) sv = SV_NULL;
            else goto field_miss_{pc};
            memcpy(addr,&sv,4);
            /* The stored value is a direct object offset or null. */
            if (__builtin_expect(((sv - field_young) < field_span) & (((uint32_t)r{obj} - field_young) >= field_span), 0)) {{
                if (sv != SV_NULL && !(rd_u32(o) & FLAG_REMEMBERED))
                    ibex_slow_write_barrier(vm,(uint32_t)r{obj});
            }}");
                    }
                    _ => unreachable!(),
                }
                out.push_str("        }\n");
            }
            Mov { dst, src } => {
                let _ = writeln!(out, "        r{dst} = r{src};");
            }
            JTrue { cond, .. } | JFalse { cond, .. } => {
                let neg = if matches!(inst.op, JFalse { .. }) {
                    "!"
                } else {
                    ""
                };
                // Only a unique fallthrough predecessor proves the register type.
                let previous = index.checked_sub(1).map(|i| self.body[i].op);
                let test = match previous
                    .filter(|_| !self.body.iter().any(|i| i.op.jump_target() == Some(pc)))
                {
                    Some(GetById { dst, atom, .. })
                        if dst == cond && self.writes.contains(&atom) && !self.one_shape() =>
                    {
                        format!("(r{cond}!=ETAG_NULL)")
                    }
                    Some(Gt { dst, .. } | Lt { dst, .. }) if dst == cond => {
                        format!("(r{cond}!=ETAG_BOOL)")
                    }
                    _ => format!("inline_truthy(vm,cage,r{cond})"),
                };
                let _ = writeln!(out, "        if ({neg}{test}) goto {target};");
            }
            Jmp { .. } | Jmp32 { .. } => {
                let _ = writeln!(out, "        goto {target};");
            }
            JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } => {
                let [lhs, rhs] = if frac
                    && let (Some(fa), Some(fb)) = (facts.fracs.get(&a), facts.fracs.get(&b))
                {
                    [fa.clone(), fb.clone()]
                } else {
                    [a, b].map(|r| {
                        if let Some(name) = facts.doubles.get(&r) {
                            return name.clone();
                        }
                        let _ = writeln!(
                            out,
                            "        if (r{r} >= FIRST_TAG_BITS) goto field_miss_{pc};"
                        );
                        format!("u64_to_f64(r{r})")
                    })
                };
                if let Lt { dst, .. } | Gt { dst, .. } = inst.op {
                    let cmp = if matches!(inst.op, Gt { .. }) {
                        ">"
                    } else {
                        "<"
                    };
                    let _ = writeln!(out, "        r{dst} = ETAG_BOOL | ({lhs} {cmp} {rhs});");
                } else {
                    let _ = writeln!(out, "        if ({lhs} < {rhs}) goto {target};");
                }
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliased_store_kills_reads_but_keeps_receiver_proofs() {
        let mut f = Facts::default();
        f.advance(&Inst {
            pc: 7,
            len: 5,
            op: GetById {
                obj: 1,
                dst: 2,
                atom: 3,
                ic: 0,
            },
        });
        f.advance(&Inst {
            pc: 12,
            len: 3,
            op: Mov { dst: 4, src: 1 },
        });
        assert_eq!(f.reads.get(&(1, 3)), Some(&2));
        assert_eq!(f.checked.get(&4), Some(&7));
        let mut branch = f.clone();
        branch.advance(&Inst {
            pc: 15,
            len: 5,
            op: PutById {
                obj: 4,
                val: 5,
                atom: 3,
                ic: 1,
            },
        });
        f.join(&branch);
        assert!(f.reads.is_empty());
        assert_eq!(f.checked.get(&1), Some(&7));
        assert_eq!(f.checked.get(&4), Some(&7));
    }

    #[test]
    fn native_double_proofs_require_a_common_definition() {
        let mut f = Facts::default();
        f.doubles.insert(1, "field_num_3".into());
        f.advance(&Inst {
            pc: 7,
            len: 3,
            op: Mov { dst: 2, src: 1 },
        });
        let mut branch = f.clone();
        branch.doubles.insert(1, "field_num_7".into());
        f.join(&branch);
        assert!(!f.doubles.contains_key(&1));
        assert_eq!(f.doubles[&2], "field_num_3");
        f.advance(&Inst {
            pc: 11,
            len: 4,
            op: Gt { dst: 2, a: 1, b: 2 },
        });
        assert!(f.doubles.is_empty());
    }

    #[test]
    fn first_store_cannot_prove_a_transition_target() {
        let mut f = Facts::default();
        f.advance(&Inst {
            pc: 12,
            len: 5,
            op: PutById {
                obj: 1,
                val: 2,
                atom: 3,
                ic: 0,
            },
        });
        assert!(!f.checked.contains_key(&1));
    }

    #[test]
    fn join_forgets_a_replaced_receiver_or_result() {
        let mut f = Facts::default();
        f.advance(&Inst {
            pc: 0,
            len: 5,
            op: GetById {
                obj: 1,
                dst: 2,
                atom: 3,
                ic: 0,
            },
        });
        for dst in [1, 2] {
            let mut merged = f.clone();
            let mut branch = f.clone();
            branch.advance(&Inst {
                pc: 5,
                len: 3,
                op: Mov { dst, src: 6 },
            });
            merged.join(&branch);
            assert!(merged.reads.is_empty());
            assert_eq!(merged.checked.contains_key(&1), dst == 2);
        }
    }
}
