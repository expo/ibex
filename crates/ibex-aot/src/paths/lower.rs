//! @ref LLP 0037.000.000#4 — a decline (0) always precedes the first effect.
//! Success (1) returns a value. After entry, a miss returns depth plus
//! one and leaves the live chain in ordinary VM storage.
use super::*;

impl Builder<'_> {
    pub(super) fn callee(
        &mut self,
        parent: &Flow<'_>,
        edge: &Edge,
        name: &str,
        offset: usize,
        parameters: RegSet,
    ) -> Option<Space> {
        let (id, sibling) = if let Some(known) = edge.prediction {
            (known.id(), false)
        } else {
            (self.sibling(edge)?, true)
        };
        let f = self.graph.bodies.get(id as usize)?;
        let leaf = self.split()
            && edge.site.args.len() == 3
            && self.ctx.virtuals.is_some_and(|v| v.tx.atomic_leaf(f));
        if (self.restart && self.may_defer(&edge.site))
            || (!sibling && !self.ctx.hints.compiled_fns.contains(&id))
            || self.chain.contains(&id)
            || self.chain.len() > 4
            || !ordinary(f.meta.flags)
            || (!leaf && !f.handlers.is_empty())
            || f.insts.len() > self.allowance.min(128)
            || f.meta.num_regs > 40
            || f.meta.num_params > f.meta.num_regs
            || edge.site.args.len() > 6
            || edge.site.args.len() > usize::from(f.meta.num_params)
            || f.insts
                .iter()
                .any(|i| matches!(i.op, Op::NewRestArray { .. }))
        {
            return None;
        }
        let flow = Flow::new(self.graph, id).filter(Flow::verify)?;
        let pending = checked(parent, edge.index, Phase::Pending)?;
        checked(parent, edge.index, Phase::Returned)?;
        if pending.call.as_ref()?.site != edge.site {
            return None;
        }
        let checkpoint = Checkpoint {
            index: 0,
            phase: Phase::Before,
        };
        if !parent.check_child(
            edge.index,
            &pending,
            id,
            &flow,
            checkpoint,
            &flow.frame(checkpoint)?,
        ) {
            return None;
        }

        if let Some(l) = &mut self.layout {
            l.stable.observe(f);
            // The independent leaf emitter has no region effect summary.
            if leaf {
                l.stable.writes = true;
            }
        }
        if leaf {
            return Some(self.atomic_leaf(&flow, name));
        }
        let start = self.helpers.len();
        let before = self.allowance;
        self.chain.push(id);
        self.allowance -= f.insts.len();
        let owner = self.layout.as_mut().map(|layout| {
            let prior = (
                layout.owner,
                layout.slots.len(),
                layout.methods.len(),
                layout.roles.len(),
                layout.lengths.len(),
                layout.rows.len(),
                layout.extents.len(),
                layout.scale,
                layout.checked_this,
                layout.fixed.len(),
                layout.numeric,
                layout.stable.guards.len(),
                layout.alternate_sites.len(),
            );
            layout.owner = edge
                .site
                .receiver
                .and_then(|r| layout.predict(self.ctx, parent, edge.index, r));
            prior
        });
        let calls = self
            .layout
            .as_mut()
            .map_or(edge.hits, |l| l.enter(self.ctx.feedback, id, edge.hits));
        let result = self.body(&flow, parent, &pending, name, offset, (parameters, calls));
        if let (Some(layout), Some(owner)) = (&mut self.layout, owner) {
            layout.owner = owner.0;
            layout.scale = owner.7;
            layout.checked_this = owner.8;
            if result.is_none() {
                layout.slots.truncate(owner.1);
                layout.fields.truncate(owner.1);
                layout.methods.truncate(owner.2);
                layout.alternate_sites.truncate(owner.12);
                layout.roles.truncate(owner.3);
                layout.lengths.truncate(owner.4);
                layout.rows.truncate(owner.5);
                layout.extents.truncate(owner.6);
                layout.fixed.truncate(owner.9);
                layout.numeric = owner.10;
                layout.stable.guards.truncate(owner.11);
            }
        }
        self.chain.pop();
        if result.is_none() {
            self.helpers.truncate(start);
            self.allowance = before;
        }
        result
    }

    fn body(
        &mut self,
        flow: &Flow<'_>,
        parent: &Flow<'_>,
        pending: &FrameState,
        name: &str,
        offset: usize,
        (parameters, calls): (RegSet, u64),
    ) -> Option<Space> {
        let f = flow.body();
        let id = f.fn_id;
        let searches = self.restart
            && self.layout.is_none()
            && std::env::var("IBEX_AOT_IBEX4_INDEX").as_deref() == Ok("loops");
        let regs = usize::from(f.meta.num_regs);
        let prefix = self.ctx.prefix;
        let depth = self.chain.len() - 1;
        let site = &pending.call.as_ref()?.site;
        let argc = site.args.len();
        let params: String = (0..argc)
            .map(|r| {
                if parameters.contains(r as u8) {
                    format!(", int32_t n{r}")
                } else {
                    format!(", uint64_t v{r}")
                }
            })
            .collect();
        let layout = if self.restart {
            ", unsigned *committed"
        } else if self.layout.is_some() {
            ", const Ib4Layout *layout"
        } else {
            ""
        };
        let sibling = !self.ctx.hints.compiled_fns.contains(&id);
        let method = self.layout.as_mut().filter(|_| !sibling).and_then(|l| {
            let hot = l.level >= Level::Guarded
                && (calls >= 10_000 || (l.demand && self.ctx.feedback.is_none()));
            l.bind_method(parent, site, id, hot)
        });
        if let Some(layout) = self.layout.as_mut() {
            layout.checked_this = method.is_some();
        }
        let guard = if sibling {
            // The enclosing installed entry authenticates the entire module.
            // The sibling itself must have no installed native entry.
            format!(" || !ib4_closure(vm, fn, {id}u, NULL)")
        } else if method.is_some() {
            String::new()
        } else if depth == 1
            && let Some(l) = &mut self.layout
            && let Some(r) = site.target
            && l.stable.fixed.contains(r)
        {
            l.stable.guards.push((r, id));
            if l.stable.policy == invariant::Policy::Check {
                format!(" || (ib4_closure(vm, fn, {id}u, {prefix}_fn_{id})?0:(__builtin_trap(),0))")
            } else {
                String::new()
            }
        } else {
            format!(" || !ib4_closure(vm, fn, {id}u, {prefix}_fn_{id})")
        };
        // Keep large unoptimized diagnostic trees out of the recursive
        // caller's stack frame. Each root can still inline its children.
        let storage = if self.restart && depth == 1 {
            "IB4_ROOT"
        } else {
            "static inline __attribute__((always_inline))"
        };
        let mut out = format!(
            r#"{storage} unsigned {name}(
        VmState *vm, CallFrame *base, uint32_t *left, uint64_t *out, uint64_t fn,
        uint64_t tv{params}{layout}) {{
    if (*left <= 1u{guard}) return 0;
    --*left;
    uint8_t *c = vm->cage_base;
    const Pic4 *ics = vm->funcs[{id}u].ics;
    unsigned status = 0;
    uint64_t tmp;
"#
        );
        if parameters.is_empty()
            && let Some(layout) = &mut self.layout
            && let Some(profile) = self.ctx.feedback
            && let Some(fast) = numeric::lower(flow, profile, site, layout, depth == 1)
        {
            out.push_str(&fast);
        }
        for r in argc..regs {
            writeln!(out, "    uint64_t v{r} = ETAG_UNDEFINED;").unwrap();
        }
        let mut reuse = self.forwarding(&mut out, flow, 0, parameters);
        let insertion = out.len();
        let mut integer = reuse.carry;
        let mut children = Space::default();
        let mut returns = false;
        let mut labels = BTreeSet::new();
        let mut blocks = std::collections::BTreeMap::new();
        let mut next = vec![0];
        for b in flow.blocks() {
            blocks.insert(f.insts[b.range.start].pc, b);
        }
        'blocks: while let Some(pc) = next.pop() {
            let Some(block) = blocks.remove(&pc) else {
                continue;
            };
            writeln!(out, "at_{pc}: ;").unwrap();
            for i in block.range.clone() {
                let inst = &f.insts[i];
                let pc = inst.pc;
                let line = if let Some(site) = CallSite::at(inst) {
                    let edge = self.graph.functions[id as usize]
                        .calls
                        .iter()
                        .find(|e| e.index == i)?;
                    let child = format!("{name}_{pc}");
                    let nested =
                        self.callee(flow, edge, &child, offset + regs, reuse.arguments(i, &site));
                    if let Some(space) = &nested {
                        children.include(space);
                    }
                    let clear = if nested.is_some() {
                        self.recover(flow, i, Phase::Pending)?
                    } else {
                        String::new()
                    };
                    self.invoke(
                        flow,
                        &site,
                        pc,
                        nested.map(|s| (child, s)),
                        &mut reuse,
                        &format!("{{ {clear}goto publish; }}"),
                    )
                } else if self.restart
                    && let Some(compare) = restart::compare(inst.op)
                {
                    Some(compare)
                } else if let Op::Ret(r) = inst.op
                    && reuse.carry
                    && reuse.small.at(i)?.inputs.contains(r)
                {
                    let audit = if self.layout.as_ref()?.verify {
                        format!("if (ib4_box_i(n{r})!=v{r}) __builtin_trap(); ")
                    } else {
                        String::new()
                    };
                    Some(format!(
                        "{audit}*out=integer_return ? (uint32_t)n{r} : v{r}; return 1;"
                    ))
                } else {
                    if matches!(inst.op, Op::Ret(_) | Op::RetUndef) {
                        integer = false;
                    }
                    self.checked_op(flow, i, offset + regs, &mut reuse)
                };
                // Check the location assignment independently of which
                // emitted operations happen to need an exit label.
                checked(flow, i, Phase::Before)?;
                let Some(text) = line else {
                    labels.insert(pc);
                    writeln!(out, "goto exit_{pc};").unwrap();
                    continue 'blocks;
                };
                if searches
                    && matches!(inst.op, Op::JLess { target, .. } | Op::JLessN { target, .. } if target < pc)
                {
                    let _ = crate::interval_search::lower(&mut out, f, i);
                }
                let text = if self.restart && restart::commits(inst) {
                    format!("{text} *committed=1;")
                } else {
                    text
                };
                if text.contains("MISS") {
                    labels.insert(pc);
                }
                returns |= matches!(inst.op, Op::Ret(_) | Op::RetUndef);
                writeln!(
                    out,
                    "    {}",
                    text.replace("MISS", &format!("goto exit_{pc}"))
                )
                .unwrap();
            }
            for edge in &block.successors {
                if blocks.contains_key(&edge.target) {
                    next.push(edge.target);
                }
            }
            if let Some(fall) = f.insts.get(block.range.end)
                && block.successors.iter().any(|e| e.target == fall.pc)
            {
                writeln!(out, "    goto at_{};", fall.pc).unwrap();
            }
        }
        if !returns {
            return None;
        }
        // Share the materialization block after projecting live values.
        let retry = if self.restart {
            "if (!*committed) return 0; "
        } else {
            ""
        };
        for pc in labels {
            let clear = self.recover(flow, f.pc_to_idx[&pc], Phase::Before)?;
            writeln!(out,"exit_{pc}: {retry}{clear}vm->cur_ip = vm->funcs[{id}u].code + {pc}u; status = {}u; goto publish;",depth+1).unwrap();
        }
        let caller = pending.function;
        let post = pending.resume;
        let len = post - pending.pc;
        let dst = site.dst;
        let saved = if depth == 1 {
            "base->regs".to_owned()
        } else {
            format!("win - {}u", parent.body().meta.num_regs)
        };
        writeln!(
            out,
            r#"publish: {{
        CallFrame *fp = base + {depth};
        uint64_t *win = base->regs + base->num_regs + {offset};
        fp->saved_regs = {saved};
        fp->saved_ics = vm->funcs[{caller}u].ics;
        fp->saved_ip = vm->funcs[{caller}u].code + {post}u;
        fp->regs = win; fp->closure = fn; fp->this_val = tv;
        fp->fn_id = {id}u; fp->num_regs = {regs}u;
        fp->dst_reg = {dst}u; fp->call_len = {len}u;
        fp->argc = {argc}u; fp->mod_id = vm->cur_module_id;"#
        )
        .unwrap();
        for r in 0..regs {
            writeln!(out, "        win[{r}] = v{r};").unwrap();
        }
        out.push_str("        return status;\n    }\n}\n");
        if reuse.carry {
            out.insert_str(
                insertion,
                if integer {
                    "    enum { integer_return=1 };\n"
                } else {
                    "    enum { integer_return=0 };\n"
                },
            );
        }
        self.helpers.push_str(&out);
        Some(Space {
            method,
            params: parameters,
            integer,
            frames: 1 + children.frames,
            regs: regs + children.regs,
        })
    }

    pub(super) fn invoke(
        &mut self,
        flow: &Flow<'_>,
        site: &CallSite,
        pc: usize,
        child: Option<(String, Space)>,
        reuse: &mut forward::Forward,
        publish: &str,
    ) -> Option<String> {
        if self.restart && self.may_defer(site) {
            return None;
        }
        let receiver = receiver(site, "v");
        let load = if let Some(slot) = child.as_ref().and_then(|(_, s)| s.method) {
            let i = flow.body().pc_to_idx[&pc];
            let read = self
                .layout
                .as_ref()?
                .method_read(flow, i, site.receiver?, slot, "cv");
            let mut text = format!("uint64_t cv; {read}");
            if self.layout.as_ref()?.verify {
                let (atom, ic) = site.lookup?;
                write!(text,"if (!aot_profiled_method(vm,c,{receiver},{atom},ics+{ic},&tmp)) MISS; if(tmp!=cv) __builtin_trap();").unwrap();
            }
            text
        } else if let Some(callee) = site.target {
            format!("uint64_t cv = v{callee};")
        } else {
            let (atom, ic) = site.lookup?;
            format!(
                "uint64_t cv; if (!aot_profiled_method(vm,c,{receiver},{atom},ics+{ic},&cv)) MISS;"
            )
        };
        let dst = site.dst;
        let mut commit = format!("v{dst} = tmp;");
        let i = flow.body().pc_to_idx[&pc];
        let invoke = if let Some((target, space)) = child {
            let args: String = site
                .args
                .iter()
                .enumerate()
                .map(|(index, r)| {
                    if space.params.contains(index as u8) {
                        format!(", n{r}")
                    } else {
                        format!(", v{r}")
                    }
                })
                .collect();
            if space.integer {
                reuse.small.returned(flow, i, dst);
                commit = format!("n{dst}=(int32_t)(uint32_t)tmp; v{dst}=ib4_box_i(n{dst});");
            }
            let layout = if self.restart {
                ",committed"
            } else if self.layout.is_some() {
                ",layout"
            } else {
                ""
            };
            format!(
                "status = {target}(vm,base,left,&tmp,cv,{receiver}{args}{layout}); if (!status) MISS; if (status > 1u) {publish}"
            )
        } else if site.args.len() <= 3 {
            let argc = site.args.len();
            let values = if argc == 0 {
                "NULL".to_owned()
            } else {
                format!(
                    "(uint64_t[]){{{}}}",
                    args(site, "v").trim_start_matches(',')
                )
            };
            let expected = self.predicted_native(pc);
            #[cfg(feature = "linked-regions")]
            let expected = if self.ctx.feedback.is_none() && !self.restart && self.layout.is_some()
            {
                values::loop_native(self.ctx.view, flow, i, site)?
            } else {
                expected
            };
            // @ref LLP 0037.000#242 — the actual method is in cv.
            // A successful operation commits once before the next guard.
            let stack = !self.restart
                && self
                    .layout
                    .as_ref()
                    .is_some_and(|l| l.stable.policy != invariant::Policy::Off);
            let pop = stack && (expected, argc) == (34, 0);
            if (expected == 0 || expected == 33 || pop)
                && self
                    .layout
                    .as_ref()
                    .is_some_and(|l| l.level >= Level::Dense)
            {
                // Invalidate across any native arm that can push, or pop,
                // including a generic target resolved at the call itself.
                commit.insert_str(0, "*layout->dense=(Ib4Dense){0}; ");
            }
            // These exact native targets are read-only signed or unsigned
            // 8/16-bit loads. A refusal has no guest effect or fuel charge.
            if reuse.carry && argc == 1 && (424..=427).contains(&expected) {
                reuse.small.returned(flow, i, dst);
                commit = format!("if(!ib4_narrow(tmp,&n{dst})) MISS; v{dst}=tmp;");
            }
            let native = format!("ib4_native(vm,cv,{receiver},{values},{argc},{expected}u,&tmp)");
            if self.restart {
                self.native_trial(site, expected, &receiver, &values, &native)
            } else if pop {
                format!("if(!ib4_array_change(vm,c,cv,{receiver},34u,0,&tmp)) MISS;")
            } else if stack && (expected, argc) == (33, 1) {
                let arg = site.args[0];
                format!(
                    "if(!ib4_array_change(vm,c,cv,{receiver},33u,v{arg},&tmp) && !{native}) MISS;"
                )
            } else if argc == 1
                && (424..=429).contains(&expected)
                && let Some(obj) = site.receiver
                && let Some(layout) = self.layout.as_mut()
                && layout.level >= Level::Split
                && let Some(role) = layout.predict(self.ctx, flow, flow.body().pc_to_idx[&pc], obj)
            {
                layout.views = true;
                let off = site.args[0];
                let audit = if layout.verify {
                    let replay = native.replace("&tmp", "&again");
                    format!("uint64_t again; if(!{replay} || again!=tmp) __builtin_trap();")
                } else {
                    String::new()
                };
                if layout.level >= Level::Fixed
                    && reuse.carry
                    && expected <= 427
                    && let Some(k) = layout.fixed_load(flow, i, site, role, expected)
                {
                    let value = match expected {
                        424 => "(int8_t)b[0]",
                        425 => "b[0]",
                        426 => "(int16_t)(((uint32_t)b[0]<<8)|b[1])",
                        _ => "((uint32_t)b[0]<<8)|b[1]",
                    };
                    let index = if reuse.small.at(i)?.inputs.contains(off) {
                        format!("int32_t pos=n{off};")
                    } else {
                        format!("int32_t pos; if(!ib4_narrow(v{off},&pos)) MISS;")
                    };
                    let present = if layout.demand {
                        format!("!layout->methods[{k}].closure || ")
                    } else {
                        String::new()
                    };
                    let extra = u32::from(expected > 425);
                    commit = format!("n{dst}=result; v{dst}=tmp;");
                    format!(
                        "const Ib4Layout *view=layout+{role}; {index} if ({present}{receiver}!=view->owner || cv!=(PTAG_OBJECT|layout->methods[{k}].closure) || pos<0 || (uint32_t)pos+{extra}u>=view->extent) MISS; const uint8_t *b=view->bytes+pos; int32_t result={value}; tmp=ib4_box_i(result); {audit}"
                    )
                } else {
                    format!(
                        "if(ib4_view(c,layout+{role},cv,{receiver},{expected}u,v{off},&tmp)) {{ {audit} }} else if(!{native}) MISS;"
                    )
                }
            } else {
                format!("if (!{native}) MISS;")
            }
        } else {
            return None;
        };
        Some(format!("{{ /* call at {pc} */ {load} {invoke} {commit} }}"))
    }
}
