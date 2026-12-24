//! @ref LLP 0037.000.000#4 — run between two ordinary bytecode boundaries.
//! A root exit enters the existing compiled instruction, never the loop
//! preheader. A nested exit first completes all outstanding logical calls.
use super::*;
use crate::analyze::RegSet;
use std::collections::BTreeMap;

pub(crate) struct Region {
    start: usize,
    live: RegSet,
    cooldown: bool,
    name: String,
    resumes: BTreeSet<usize>,
}

impl Region {
    pub(crate) fn declare(&self, out: &mut String) {
        if self.cooldown {
            out.push_str("    unsigned ib4_skip=0;\n");
        }
    }

    pub(crate) fn enter(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) {
        if self.start != i {
            return;
        }
        let meta = &ctx.fa.meta;
        let name = &self.name;
        if self.cooldown {
            out.push_str("    if (ib4_skip) --ib4_skip; else ");
        }
        out.push_str("    if (!vm->gc_stress && budget > 1u) {\n");
        let mut local = self.live;
        for &r in ctx.lazy.keys() {
            local.remove(r);
        }
        ctx.spill_regs(out, local);
        crate::lazy_captures::publish(out, ctx.fa, ctx.lazy, self.live);
        writeln!(out," uint32_t _next; int32_t _st={name}(vm,fp,&_next); if (_st != DISPATCH_OK) return _st; RELOAD_BUDGET();").unwrap();
        if self.cooldown {
            writeln!(out, "    if (_next=={i}u) ib4_skip=15;").unwrap();
        }
        ctx.reload(out, RegSet::all_below(meta.num_regs as usize));
        ctx.reset_after_region(out);
        out.push_str("        switch (_next) {\n");
        for idx in &self.resumes {
            writeln!(out, "        case {idx}u: goto ib4_resume_{idx};").unwrap();
        }
        out.push_str("        default: __builtin_unreachable();\n        }\n    }\n");
    }

    pub(crate) fn resume(&self, out: &mut String, i: usize) {
        if self.resumes.contains(&i) {
            writeln!(out, "ib4_resume_{i}: ;").unwrap();
        }
    }
}

impl Plan {
    pub(crate) fn loop_region(
        &self,
        ctx: &EmitCtx<'_>,
        helpers: &mut String,
        occupied: Option<usize>,
    ) -> Option<Region> {
        let f = ctx.fa;
        let Variant::Loop { level, verify } = self.variant else {
            return None;
        };
        if !(self.trained || self.static_loops)
            || !f.has_loops
            || f.insts.len() > 600
            || f.meta.num_regs > 48
            || f.fn_id == ctx.view.header.entry_func
            || f.start != Start::Entry
            || !f.handlers.is_empty()
            || !f.needs_budget
            || !f.needs_fm
            || !f.needs_cage
            || !ordinary(f.meta.flags)
            || ctx.frame_backed
            || (!self.static_loops && !ctx.lazy.is_empty())
            || !ctx.cell_cache.cached_cells.is_empty()
            || f.insts
                .iter()
                .any(|x| matches!(x.op, Op::NewRestArray { .. }))
        {
            return None;
        }
        let summary = &self.graph.functions[f.fn_id as usize];
        // @ref LLP 0037.000#247 — prefer a compact loop that crosses
        // several eligible calls. This score never enters a profile.
        let (weight, _, start, peak_site) = f
            .insts
            .iter()
            .enumerate()
            .filter_map(|(i, inst)| {
                let target = inst.op.jump_target().filter(|&t| t <= inst.pc)?;
                let start = *f.pc_to_idx.get(&target)?;
                if !f.label_pcs.contains(&target) || f.counted_loops.contains_key(&target) {
                    return None;
                }
                if self.static_loops && crate::fast_leaf::projection::rows::claims(ctx, start) {
                    return None;
                }
                let mut hits = 0u64;
                let mut peak = 0;
                for edge in summary
                    .calls
                    .iter()
                    .filter(|e| (start..=i).contains(&e.index))
                {
                    let weight = if self.static_loops {
                        let Some(target) = edge.prediction else {
                            continue;
                        };
                        let callee = &self.graph.bodies[target.id() as usize];
                        if callee.fn_id == f.fn_id
                            || callee.insts.len() > 128
                            || !ordinary(callee.meta.flags)
                        {
                            continue;
                        }
                        1
                    } else {
                        edge.hits
                    };
                    hits = hits.saturating_add(weight);
                    peak = peak.max(weight);
                }
                Some((hits, std::cmp::Reverse(i - start), start, peak))
            })
            .max()?;
        // @ref LLP 0037.000#140 — avoid building a large frame of bindings
        // to cross a single call. Missing entry counts carry no evidence.
        let entries = self.entries.get(&f.fn_id).copied().unwrap_or(0);
        if weight == 0
            || (self.trained
                && (weight < 20_000
                    || (level >= Level::Grouped && peak_site < entries.saturating_mul(8))))
        {
            return None;
        }
        // @ref LLP 0037.000#242 — let a specialized visitor own the
        // header. Its exit already chose to execute a scalar iteration.
        let policy = invariant::Policy::for_level(level);
        if policy != invariant::Policy::Off && occupied == Some(f.insts[start].pc) {
            return None;
        }
        let flow = Flow::new(&self.graph, f.fn_id).filter(Flow::verify)?;
        let mut build = Builder {
            restart: false,
            graph: &self.graph,
            ctx,
            chain: vec![f.fn_id],
            allowance: if level >= Level::Split { 1100 } else { 768 },
            helpers: String::new(),
            length: None,
            layout: (level >= Level::Bound).then(|| layout::Layout::new(level, verify, f.fn_id)),
        };
        build.getters();
        let mut region = Region {
            cooldown: level >= Level::Guarded,
            start,
            live: flow.body().live_in[start],
            name: format!("{}_loop_path_{}", ctx.prefix, f.fn_id),
            resumes: BTreeSet::new(),
        };
        if let Some(layout) = &mut build.layout {
            layout.stable = invariant::Plan::new(f, start, policy);
        }
        let code = build.loop_body(&flow, &mut region)?;
        if let Some(layout) = &build.layout
            && layout.stable.projected
        {
            writeln!(
                helpers,
                "enum {{ ib4_hold_{}={} }};",
                f.fn_id,
                (!layout.stable.writes) as u8
            )
            .unwrap();
        }
        helpers.push_str(include_str!("../paths.c"));
        if level >= Level::Bound {
            if policy != invariant::Policy::Off {
                helpers.push_str(include_str!("change.c"));
            }
            helpers.push_str(include_str!("values.c"));
            if numeric::mode().is_some() {
                if policy.holds() {
                    helpers.push_str("#define IBEX_HOLD_FIELDS 1\n");
                }
                helpers.push_str(include_str!("numeric.c"));
            }
            helpers.push_str(include_str!("layout.c"));
            if level >= Level::Split {
                helpers.push_str(include_str!("views.c"));
                if level >= Level::Pinned {
                    helpers.push_str(include_str!("pinned.c"));
                    if level >= Level::Grouped {
                        if level >= Level::Stamp {
                            helpers.push_str("#define IBEX_AOT_ROW_STAMP 1\n");
                        }
                        helpers.push_str(include_str!("rows.c"));
                        if level >= Level::Integers {
                            helpers.push_str(include_str!("small.c"));
                            if level >= Level::Stores {
                                helpers.push_str(include_str!("stores.c"));
                            }
                        }
                    }
                }
            }
        }
        if let Some(layout) = &build.layout
            && level >= Level::Scalars
        {
            layout.integer_constants(helpers);
        }
        helpers.push_str(&build.helpers);
        helpers.push_str(&code);
        Some(region)
    }
}

impl Builder<'_> {
    /// @ref LLP 0037.000#137 — project the value map onto the slots
    /// visible at this particular side exit, including pending calls.
    pub(super) fn recover(&self, flow: &Flow<'_>, i: usize, phase: Phase) -> Option<String> {
        let mut clear = String::new();
        if self.layout.as_ref().is_some_and(|l| l.level >= Level::Live) {
            let state = checked(flow, i, phase)?;
            for r in 0..flow.body().meta.num_regs {
                if !state.roots.contains(r as u8) {
                    write!(clear, "v{r}=").unwrap();
                }
            }
            if !clear.is_empty() {
                clear.push_str("ETAG_UNDEFINED; ");
            }
        }
        Some(clear)
    }

    fn loop_body(&mut self, flow: &Flow<'_>, region: &mut Region) -> Option<String> {
        let f = flow.body();
        let id = f.fn_id;
        let start = region.start;
        let name = &region.name;
        let mut body = format!(
            r#"static __attribute__((noinline,unused)) int32_t {name}(VmState *vm, CallFrame *base, uint32_t *resume) {{
    uint8_t *c=vm->cage_base;
    uint64_t *win=base->regs, fn=base->closure, tv=base->this_val, tmp;
    const Pic4 *ics=vm->funcs[{id}u].ics;
    unsigned status=0, dst=0;
    uint32_t count=vm->fuel_budget_left, *left=&count;
"#
        );
        for r in 0..f.meta.num_regs {
            let arg = if f.live_in[start].contains(r as u8) {
                format!("win[{r}]")
            } else {
                "ETAG_UNDEFINED".into()
            };
            writeln!(body, "    uint64_t v{r}={arg};").unwrap();
        }
        crate::transactions::declare(&mut body, self.ctx);
        let mut reuse = self.forwarding(&mut body, flow, start, RegSet::EMPTY);
        let insertion = body.len();
        let mut blocks = BTreeMap::new();
        for b in flow.blocks() {
            blocks.insert(f.insts[b.range.start].pc, b);
        }
        let header = f.insts[start].pc;
        let mut next = std::collections::VecDeque::from([header]);
        let mut exits = BTreeSet::new();
        let mut back = false;
        let mut routes = BTreeMap::new();
        let demand = self.layout.as_ref().is_some_and(|l| l.demand);
        let mut inlined = false;
        let mut peak = Space::default();
        'blocks: while let Some(pc) = next.pop_back() {
            let Some(block) = blocks.remove(&pc) else {
                continue;
            };
            writeln!(body, "at_{pc}: ;").unwrap();
            let mut covered = true;
            for i in block.range.clone() {
                let inst = &f.insts[i];
                let pc = inst.pc;
                checked(flow, i, Phase::Before)?;
                let line = if let Some(site) = CallSite::at(inst) {
                    let edge = self.graph.functions[id as usize]
                        .calls
                        .iter()
                        .find(|e| e.index == i)?;
                    let child = format!("{name}_{pc}");
                    if !self.split()
                        && let Some(call) = self.transaction(&site, pc)
                    {
                        checked(flow, i, Phase::Pending)?;
                        checked(flow, i, Phase::Returned)?;
                        inlined = true;
                        Some(call)
                    } else if (self.ctx.feedback.is_none()
                        || edge.hits >= 500
                        || (edge.hits == 0 && edge.prediction.is_none()))
                        && let Some(space) =
                            self.callee(flow, edge, &child, 0, reuse.arguments(i, &site))
                    {
                        let post = checked(flow, i, Phase::Returned)?.resume;
                        let after = *f.pc_to_idx.get(&post)?;
                        let dst = site.dst;
                        peak.include(&space);
                        inlined = true;
                        region.resumes.insert(after);
                        let clear = self.recover(flow, i, Phase::Pending)?;
                        self.invoke(
                            flow,
                            &site,
                            pc,
                            Some((child, space)),
                            &mut reuse,
                            &format!("{{ {clear}dst={dst}; *resume={after}u; goto spill; }}"),
                        )
                    } else {
                        // A native-only arm cannot carry the predicted guest
                        // call. Keep emitting it for alternative targets.
                        covered &= edge.prediction.is_none();
                        self.invoke(flow, &site, pc, None, &mut reuse, "")
                    }
                } else if matches!(inst.op, Op::Ret(_) | Op::RetUndef) {
                    None
                } else {
                    self.checked_op(flow, i, 0, &mut reuse)
                };
                let Some(line) = line else {
                    exits.insert(i);
                    writeln!(body, "    goto leave_{i};").unwrap();
                    continue 'blocks;
                };
                if line.contains("MISS") {
                    exits.insert(i);
                }
                writeln!(
                    body,
                    "    {}",
                    line.replace("MISS", &format!("goto leave_{i}"))
                )
                .unwrap();
            }
            if demand && covered {
                routes.insert(pc, block);
            }
            for e in &block.successors {
                back |= e.charge && e.target == header;
                if blocks.contains_key(&e.target) {
                    // Without counts, spend the finite inlining budget on
                    // the shortest routes through a branch first.
                    if self.ctx.feedback.is_none() {
                        next.push_front(e.target);
                    } else {
                        next.push_back(e.target);
                    }
                }
            }
            if let Some(fall) = f.insts.get(block.range.end)
                && block.successors.iter().any(|e| e.target == fall.pc)
            {
                writeln!(body, "    goto at_{};", fall.pc).unwrap();
            }
        }
        if !back || !inlined || exits.is_empty() || (demand && !reaches_header(routes, header)) {
            return None;
        }
        for i in exits {
            region.resumes.insert(i);
            let clear = self.recover(flow, i, Phase::Before)?;
            writeln!(
                body,
                "leave_{i}: {clear}status=0; *resume={i}u; goto spill;"
            )
            .unwrap();
        }
        body.push_str("spill:\n    vm->fuel_budget_left=count;\n");
        for r in 0..f.meta.num_regs {
            writeln!(body, "    win[{r}]=v{r};").unwrap();
        }
        body.push_str(
            r#"    if (status > 1u) {
        int32_t st=ib4_resume(vm,base,status-1u,&tmp);
        if (st!=DISPATCH_OK) return st;
        win[dst]=tmp;
    }
    return DISPATCH_OK;
}
"#,
        );
        if let Some(layout) = &self.layout {
            let mut pre = layout.declaration(self.ctx.prefix, self.length.as_deref());
            if layout.level >= Level::Pinned {
                region.resumes.insert(start);
                layout.pin(&mut pre, start);
            }
            for &(r, id) in &layout.stable.guards {
                region.resumes.insert(start);
                let prefix = self.ctx.prefix;
                writeln!(pre,"    if (!ib4_closure(vm, v{r}, {id}u, {prefix}_fn_{id})) {{ *resume={start}u; return DISPATCH_OK; }}").unwrap();
            }
            body.insert_str(insertion, &pre);
        }
        if peak.frames > 0 {
            // Returning from a successful child cannot change the VM's
            // activation storage. Any reentry leaves the region entirely.
            let Space { frames, regs, .. } = peak;
            region.resumes.insert(start);
            body.insert_str(insertion, &format!(
                "    if(vm->aot_depth > IBEX_AOT_MAX_DEPTH-{frames}u || vm->frames_end-base <= {frames} || vm->reg_stack_end-(win+base->num_regs)<{regs}) {{ *resume={start}u; return DISPATCH_OK; }}\n"
            ));
        }
        Some(body)
    }
}

// @ref LLP 0037.000#259 — deferring a method guard can expose a
// second miss in the body. Enter only if at least one predicted path
// can complete an iteration. Do not require coverage on cold arms.
fn reaches_header(
    mut routes: BTreeMap<usize, &crate::program::flow::Block>,
    header: usize,
) -> bool {
    let mut pending = vec![header];
    while let Some(pc) = pending.pop() {
        let Some(block) = routes.remove(&pc) else {
            continue;
        };
        for e in &block.successors {
            if e.charge && e.target == header {
                return true;
            }
            pending.push(e.target);
        }
    }
    false
}
