//! @ref LLP 0037.000#111 — Extend an existing guarded comparison tree with a
//! checked byte-to-string collector and nondestructive inlining of callers.
use crate::byte_proof as collector;
mod peek;
mod routes;
mod slices;
use crate::{
    PreparedModule,
    analyze::{DecodedOp::*, FuncAnalysis, Start},
    emit::EmitCtx,
    fast_leaf::region::Site,
    pgo_feedback::PgoFeedback,
};
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
type Key = (u32, usize);

#[derive(Default)]
pub(crate) struct Plan {
    sites: BTreeMap<Key, u32>,
    bytes: BTreeMap<u32, ByteLeaf>,
    edges: BTreeMap<Key, u32>,
    order: Vec<u32>,
    slices: BTreeMap<u32, slices::Slices>,
    peeks: BTreeMap<u32, peek::Peek>,
    hops: BTreeMap<Key, usize>,
}

struct ByteLeaf {
    layout: u64,
    names: u64,
    empty: Option<(u8, u8, u32)>,
}

fn byte_leaf(view: &ModuleView, f: &FuncAnalysis) -> Option<ByteLeaf> {
    if f.meta.flags != 0
        || f.meta.num_params != 3
        || !f.handlers.is_empty()
        || !collector::candidate(&f.insts)
    {
        return None;
    }
    let mode = std::env::var("IBEX_AOT_IBEX4_BYTES").ok();
    let wide = matches!(mode.as_deref(), Some("utf8" | "utf8-empty"));
    let (c, verified, empty) = collector::select_with_units(view, &f.meta, &f.insts, wide)?;
    if c.apply.is_some()
        || [c.push, c.method, c.global]
            .iter()
            .any(|x| u16::from(x.ic) >= f.meta.num_ics)
    {
        return None;
    }
    let (slot, kind) = match c.limit {
        None => (0, 0),
        Some((idx, cell)) => (idx, 1 + u8::from(cell)),
    };
    Some(ByteLeaf {
        layout: u64::from_le_bytes([
            c.source,
            c.start,
            c.count,
            slot,
            kind,
            if verified { 2 } else { u8::from(c.ascii) },
            0,
            0,
        ]),
        names: u64::from(c.push.atom)
            | u64::from(c.global.atom) << 16
            | u64::from(c.method.atom) << 32,
        empty: empty
            .filter(|_| mode.as_deref() == Some("utf8-empty"))
            .map(|sid| (c.start, c.count, sid)),
    })
}

impl Plan {
    /// @ref LLP 0037.000#135 — a transaction leaf may run after an
    /// already committed outer effect. It cannot invoke a guest callee.
    pub(crate) fn atomic_leaf(&self, f: &FuncAnalysis) -> bool {
        let id = f.fn_id;
        f.meta.num_params == 3
            && self.order.contains(&id)
            && (self.bytes.contains_key(&id)
                || (f.has_loops
                    && !self.peeks.contains_key(&id)
                    && !self.edges.keys().any(|&(caller, _)| caller == id)
                    && !f
                        .insts
                        .iter()
                        .any(|i| crate::program::CallSite::at(i).is_some())))
    }

    pub(crate) fn target(&self, caller: u32, pc: usize) -> Option<u32> {
        self.sites.get(&(caller, pc)).copied()
    }

    /// @ref LLP 0037.000#135 — prepare only the two independent
    /// read-only leaves. There is no untrained transaction root.
    pub(crate) fn leaves(
        view: &ModuleView,
        fs: &[Option<FuncAnalysis>],
        compiled: &BTreeSet<u32>,
    ) -> Self {
        let mut plan = Self::default();
        if !enabled() {
            return plan;
        }
        for f in fs.iter().flatten().filter(|f| {
            compiled.contains(&f.fn_id)
                && f.start == Start::Entry
                && f.meta.num_params == 3
                && f.has_loops
                && f.insts.len() <= 128
                && (4..=32).contains(&f.meta.num_regs)
                && f.meta.flags
                    & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
                    == 0
                && crate::emit::loop_fast::distinct_sites(f)
        }) {
            if let Some(layout) = byte_leaf(view, f) {
                plan.bytes.insert(f.fn_id, layout);
            } else if !(0..f.insts.len()).any(|j| crate::ascii_decode::byte_compare(f, j).is_some())
                || f.insts.iter().any(|i| {
                    crate::program::CallSite::at(i).is_some()
                        || matches!(
                            i.op,
                            PutById { .. }
                                | PutByVal { .. }
                                | PutByIdx { .. }
                                | PutOwnBySlot { .. }
                                | StoreCell { .. }
                        )
                })
            {
                continue;
            }
            plan.order.push(f.fn_id);
            if plan.order.len() == 32 {
                break;
            }
        }
        plan
    }

    pub(crate) fn has_code(&self) -> bool {
        !self.order.is_empty()
    }

    pub(crate) fn new(
        view: &ModuleView,
        fs: &[Option<FuncAnalysis>],
        compiled: &BTreeSet<u32>,
        fb: &PgoFeedback,
        floor: u64,
        writers: &[u32],
    ) -> Self {
        let mut plan = Self::default();
        if !enabled() || writers.is_empty() {
            return plan;
        }
        let hot = fb.hot_callees();
        let eligible = |f: &FuncAnalysis| {
            compiled.contains(&f.fn_id)
                && f.start == Start::Entry
                && (f.has_loops || hot.get(&f.fn_id).is_some_and(|n| *n >= floor))
                && crate::emit::loop_fast::distinct_sites(f)
        };
        let mut candidates = BTreeSet::new();
        for f in fs.iter().flatten().filter(|f| eligible(f)) {
            if let Some(layout) = byte_leaf(view, f) {
                plan.bytes.insert(f.fn_id, layout);
                continue;
            }
            if f.insts.len() <= 96
                && f.handlers.is_empty()
                && !f.has_loops
                && f.meta.flags
                    & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
                    == 0
                && (4..=32).contains(&f.meta.num_regs)
                && f.meta.num_params <= 3
            {
                candidates.insert(f.fn_id);
            }
            for i in &f.insts {
                if let Some(&(kid, hits)) = fb.mono_calls.get(&(f.fn_id, (i.pc + i.len - 1) as u32))
                    && hits >= floor
                    && compiled.contains(&kid)
                {
                    plan.edges.insert((f.fn_id, i.pc), kid);
                }
            }
        }
        if plan.bytes.is_empty() {
            return Self::default();
        }
        let mut route: Vec<u32> = plan.bytes.keys().copied().collect();
        for _ in 0..4 {
            let mut parents = BTreeSet::new();
            for (&(caller, _), kid) in &plan.edges {
                if candidates.contains(&caller) && route.contains(kid) && !route.contains(&caller) {
                    parents.insert(caller);
                }
            }
            if parents.is_empty() {
                break;
            }
            route.extend(parents);
        }
        let mut connected = BTreeSet::new();
        for id in &route {
            if writers.contains(id)
                || plan
                    .edges
                    .iter()
                    .any(|(&(p, _), kid)| p == *id && connected.contains(kid))
            {
                connected.insert(*id);
            }
        }
        if connected.is_empty() {
            return Self::default();
        }
        let mut needed = BTreeSet::new();
        for (&(parent, pc), &kid) in &plan.edges {
            if !connected.contains(&kid) {
                continue;
            }
            let f = fs[parent as usize].as_ref().unwrap();
            if !f.has_loops
                || !f.handlers.is_empty()
                || !f.insts.iter().any(|i| {
                    i.pc == pc
                        && matches!(i.op, CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. })
                })
            {
                continue;
            }
            plan.sites.insert((parent, pc), kid);
            needed.insert(kid);
        }
        if needed.is_empty() {
            return Self::default();
        }
        let mut order: Vec<u32> = writers
            .iter()
            .filter(|id| !route.contains(id))
            .copied()
            .collect();
        order.extend(route);
        for id in order.iter().rev() {
            if needed.contains(id) {
                for (&(parent, _), &kid) in &plan.edges {
                    if parent == *id {
                        needed.insert(kid);
                    }
                }
            }
        }
        {
            for &id in &needed {
                if !order.contains(&id)
                    && let Some(f) = fs[id as usize].as_ref()
                    && eligible(f)
                    && let Some(probe) = peek::peek(f, &plan.edges)
                {
                    plan.peeks.insert(id, probe);
                    order.insert(0, id);
                }
            }
            for &(id, pc) in plan.sites.keys() {
                if let Some((end, _)) =
                    peek::continuation(fs[id as usize].as_ref().unwrap(), pc, &plan.edges, "_")
                {
                    plan.hops.insert((id, pc), end);
                }
            }
        }
        plan.order = order.into_iter().filter(|id| needed.contains(id)).collect();
        if let Some(verify) = crate::paths::leaf_reads() {
            for &id in &plan.order {
                if let Some(f) = &fs[id as usize]
                    && plan.atomic_leaf(f)
                    && !plan.bytes.contains_key(&id)
                    && !f.insts.iter().any(|i| {
                        matches!(
                            i.op,
                            PutById { .. }
                                | PutByVal { .. }
                                | PutByIdx { .. }
                                | PutOwnBySlot { .. }
                        )
                    })
                {
                    plan.slices
                        .insert(id, slices::Slices::analyze(f, fb, verify));
                }
            }
        }
        plan
    }

    pub(crate) fn emit(&self, out: &mut String, m: &PreparedModule<'_>, p: &str) {
        if !self.has_code() {
            return;
        }
        out.push_str(include_str!("activation.c"));
        out.push_str(include_str!("transactions/journal.c"));
        out.push_str("static __attribute__((unused)) int tx_getter(const VmState *vm,uint32_t id) {switch(id) {\n");
        for g in m.analyses.iter().flatten().filter(|g| {
            m.compiled_fns.contains(&g.fn_id)
                && crate::activation::index_getter(g)
                && g.meta.num_regs <= 8
                && crate::emit::loop_fast::distinct_sites(g)
        }) {
            let id = g.fn_id;
            writeln!(
                out,
                "case {id}u: return vm->funcs[{id}].aot_fn=={p}_fn_{id};"
            )
            .unwrap();
        }
        out.push_str("default: return 0;}}\n");
        let mut ready = BTreeMap::<u32, (usize, usize)>::new();
        for &id in &self.order {
            let f = m.analyses[id as usize].as_ref().unwrap();
            let mut depth = 0;
            let mut slots = 0;
            let mut calls = BTreeMap::new();
            for i in &f.insts {
                let Some(&kid) = self.edges.get(&(id, i.pc)) else {
                    continue;
                };
                let Some(k) = m.analyses[kid as usize].as_ref() else {
                    continue;
                };
                let (d, n, pure) = if let Some(&(d, n)) = ready.get(&kid) {
                    (d, n, false)
                } else if let Some(Site::Pure {
                    kid: target,
                    depth,
                    slots,
                }) = m.regions.at(id, i.pc)
                    && *target == kid
                {
                    (*depth, *slots, true)
                } else {
                    continue;
                };
                depth = depth.max(d);
                slots = slots.max(n);
                calls.insert(i.pc, (kid, k.meta.num_params, pure, false));
            }
            if self.peeks.contains_key(&id) {
                let probe = &self.peeks[&id];
                let child = m.analyses[probe.child as usize].as_ref().unwrap();
                depth = depth.max(1);
                slots = slots.max(8).max(usize::from(child.meta.num_regs));
            }
            let n = f.meta.num_regs;
            depth += 1;
            slots += usize::from(n);
            ready.insert(id, (depth, slots));
            writeln!(
                out,
                r#"
static inline __attribute__((unused)) uint32_t {p}_tx_{id}(VmState *vm, CallFrame *fp,
    uint64_t closure, uint64_t self, uint64_t a0, uint64_t a1, uint64_t a2,
    uint32_t *left, uint64_t *result, TxJournal *journal) {{
    uint8_t *cage=vm->cage_base;
    const FuncExecMeta *meta=vm->funcs+{id}u;
    if (*left<=1u || (closure & PTAG_MASK)!=PTAG_OBJECT || !meta->code ||
        meta->aot_fn!={p}_fn_{id} || vm->gc_stress) return 0;
    const uint8_t *cl=cage+(uint32_t)closure;
    if (*cl!=CELL_CLOSURE || rd_u32(cl+OFF_HDR_EXTRA)!={id}u ||
         rd_u32(cl+OFF_CL_MOD_ID)!=vm->cur_module_id) return 0;
    const Pic4 *ic=meta->ics; unsigned committed=0;
    uint64_t prior=ETAG_UNDEFINED; uint8_t *bytes=NULL; uint32_t extent=0;
    --*left;"#
            )
            .unwrap();
            if let Some(probe) = self.peeks.get(&id) {
                probe.emit(out, p, id);
                continue;
            }
            if let Some(&ByteLeaf {
                layout,
                names,
                empty,
            }) = self.bytes.get(&id)
            {
                // @ref LLP 0037.000.000#4 — the call tick is paid. With
                // numeric start and either zero, no addition can coerce,
                // no backedge executes and the spread is unreachable.
                // Keep the private allocation. The verified empty literal
                // has the same four-double backing as alloc_array. The
                // fast allocator declines before collection or failure.
                if let Some((start, count, sid)) = empty {
                    writeln!(out, r#"    if ((a{count}<<1)==0 && a{start}<FIRST_TAG_BITS && {sid}u<vm->num_mod_strings) {{
        uint32_t literal=vm->mod_strings[{sid}u];
        uint64_t array;
        if (literal && ibex_aot_try_new_array(vm,cage,4u,&array)) {{
            *result=PTAG_STRING|literal; return 1;
        }}
    }}"#).unwrap();
                }
                writeln!(out,r#"    return tx_collect(vm,closure,a0,a1,a2,{layout}ULL,{names}ULL,left,result);
}}"#).unwrap();
                continue;
            }
            for r in 0..n {
                let init = if r < f.meta.num_params {
                    format!("a{r}")
                } else {
                    "ETAG_UNDEFINED".to_owned()
                };
                writeln!(out, "    uint64_t v{r}={init};").unwrap();
            }
            let routes = routes::Routes::emit(out, f);
            let slices = self.slices.get(&id);
            if let Some(s) = slices {
                s.emit(out);
            }
            for (idx, i) in f.insts.iter().enumerate() {
                let pc = i.pc;
                if f.cfg_label_pcs.contains(&pc) {
                    writeln!(out, "V{pc}: ;").unwrap();
                }
                let step = routes
                    .read(i)
                    .or_else(|| slices.and_then(|s| s.at(pc)))
                    .unwrap_or_else(|| {
                        crate::virtual_frames::lower(
                            f,
                            idx,
                            p,
                            calls.get(&pc).copied(),
                            "return 0;",
                            true,
                        )
                    });
                writeln!(out, "    {{ {step} }}").unwrap();
            }
            out.push_str("    return 0;\n}\n");
            if self.sites.values().any(|x| *x == id) {
                writeln!(
                    out,
                    r#"
static inline __attribute__((unused)) int {p}_tx_root_{id}(VmState *vm, CallFrame *fp,
    uint64_t closure, uint64_t self, uint64_t a0, uint64_t a1, uint64_t a2,
    uint32_t *budget, uint64_t *answer, TxCache *cache) {{
    if (vm->frames_end-fp<={depth} || vm->aot_depth+{depth}>IBEX_AOT_MAX_DEPTH ||
        vm->reg_stack_end-(fp->regs+fp->num_regs)<{slots}) return 0;
    uint64_t reserve=vm->fuel_remaining_u64,spent=vm->fuel_spent;
    uint32_t nursery=vm->nursery_ptr,left=*budget;
    TxJournal journal; journal.count=0; journal.cache=cache; cache->stack=0;
#ifdef IBEX_BORROW_BYTES
    journal.loans=NULL;
#endif
    int ok={p}_tx_{id}(vm,fp,closure,self,a0,a1,a2,&left,answer,&journal);
    if (ok) {{ *budget=left; return 1; }}
    tx_rollback(&journal); vm->fuel_remaining_u64=reserve; vm->fuel_spent=spent;
    vm->nursery_ptr=nursery; return 0;
}}"#
                )
                .unwrap();
            }
        }
    }
}

pub(crate) fn open(out: &mut String, ctx: &EmitCtx<'_>, pc: usize, dst: u8, args: &[u8]) -> bool {
    let Some(&id) = ctx
        .virtuals
        .and_then(|v| v.tx.sites.get(&(ctx.fa.fn_id, pc)))
    else {
        return false;
    };
    if ctx.frame_backed
        || !ctx.lazy.is_empty()
        || ctx
            .view
            .function_meta(id)
            .is_none_or(|m| usize::from(m.num_params) != args.len())
    {
        return false;
    }
    let params = (0..3)
        .map(|i| {
            args.get(i)
                .map_or_else(|| "ETAG_UNDEFINED".into(), |r| format!("r{r}"))
        })
        .collect::<Vec<_>>()
        .join(",");
    let p = ctx.prefix;
    writeln!(out,r#"    {{ uint64_t _tx_r;
    if ({p}_tx_root_{id}(vm,fp,_cp_cv,_cp_ov,{params},&budget,&_tx_r,&tx_cache_{pc})) {{ r{dst}=_tx_r;"#).unwrap();
    let plan = &ctx.virtuals.unwrap().tx;
    if plan.hops.contains_key(&(ctx.fa.fn_id, pc))
        && let Some((_, code)) = peek::continuation(ctx.fa, pc, &plan.edges, p)
    {
        ctx.reset_after_region(out);
        out.push_str(&code);
    }
    out.push_str("    } else {\n");
    true
}

pub(crate) fn declare(out: &mut String, ctx: &EmitCtx<'_>) {
    if let Some(v) = ctx.virtuals
        && !ctx.frame_backed
    {
        for &(id, pc) in v.tx.sites.keys() {
            if id == ctx.fa.fn_id {
                writeln!(out, "    TxCache tx_cache_{pc}={{0}};").unwrap()
            }
        }
    }
}
pub(crate) fn resume(out: &mut String, ctx: &EmitCtx<'_>, idx: usize) {
    if let Some(v) = ctx.virtuals
        && !ctx.frame_backed
        && v.tx
            .hops
            .iter()
            .any(|(&(id, _), &end)| id == ctx.fa.fn_id && end == idx)
    {
        writeln!(out, "tx_resume_{idx}: ;").unwrap()
    }
}

pub(crate) fn enabled() -> bool {
    std::env::var("IBEX_AOT_TRANSACTIONS").as_deref() == Ok("1")
}
