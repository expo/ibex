//! @ref LLP 0037.000.000#3 — guarded region operations with no
//! collection or reentry. A failed probe leaves the bytecode effect pending.
use super::*;

// @ref LLP 0037.000.000#3 — a profiled field can suggest the receiver
// at an unobserved length operation. Never treat the unique producer
// as a proof that the receiver is unchanged across the backedge.
fn length_guard(
    layout: &layout::Layout,
    ctx: &EmitCtx<'_>,
    flow: &Flow<'_>,
    i: usize,
    obj: u8,
) -> Option<bool> {
    use crate::pgo_feedback::ValueFeedback as V;
    let f = flow.body();
    let hot = |hits| layout.level >= Level::Getters && layout.traffic(hits) >= 10_000;
    if cfg!(feature = "linked-regions") && ctx.feedback.is_none() {
        // @ref LLP 0037.000#251 — without samples, keep the
        // ordinary checked lookup available at the point of use.
        if std::env::var("IBEX_AOT_IBEX4_LENGTHS").as_deref() != Ok("static") {
            return None;
        }
        return matches!(f.insts[flow.producer(i, obj)?].op, Op::GetById { .. }).then_some(false);
    }
    let values = &ctx.feedback?.values;
    if let Some(v) = values.get(&(f.fn_id, f.insts[i].pc as u32)) {
        return (v.first == V::PLAIN).then(|| hot(v.hits));
    }
    if !cfg!(feature = "linked-regions")
        || std::env::var("IBEX_AOT_IBEX4_LENGTHS").as_deref() != Ok("producer")
    {
        return None;
    }
    let load = &f.insts[flow.producer(i, obj)?];
    if !matches!(load.op, Op::GetById { .. }) {
        return None;
    }
    let v = values.get(&(f.fn_id, load.pc as u32))?;
    (v.first == V::PLAIN && matches!(v.result, V::PLAIN | V::OBJECT) && v.hits >= 10_000)
        .then(|| hot(v.hits))
}

impl Builder<'_> {
    pub(super) fn operation(&mut self, flow: &Flow<'_>, i: usize, offset: usize) -> Option<String> {
        let inst = &flow.body().insts[i];
        if let Some(layout) = self.layout.as_mut() {
            if layout.level >= Level::Derived
                && let Op::PutOwnBySlot { obj, .. } = inst.op
                && !flow.producer(i, obj).is_some_and(|j| {
                    j < i
                        && flow
                            .blocks()
                            .iter()
                            .any(|b| b.range.contains(&j) && b.range.contains(&i))
                        && matches!(
                            flow.body().insts[j].op,
                            Op::NewObject { .. } | Op::NewObjectWithBuffer { .. }
                        )
                })
            {
                // Only initialization of an allocation in this activation
                // can bypass the normal descriptor and writability check.
                return None;
            }
            if layout.siblings
                && !self.ctx.hints.compiled_fns.contains(&flow.body().fn_id)
                && let Some(code) = layout.sibling_field(flow, i)
            {
                return Some(code);
            }
            if layout.level >= Level::Guarded
                && let Some(code) = layout.inherited(self.ctx, flow, i)
            {
                return Some(code);
            }
            if layout.level >= Level::Elements
                && let Some(action) = layout.element(self.ctx, flow, i)
            {
                return Some(action);
            }
            if let Some(code) = layout.access(self.ctx, flow, i) {
                return Some(code);
            }
            if layout.level >= Level::Grouped
                && let Some(code) = layout.row(self.ctx, flow, i)
            {
                return Some(code);
            }
            if let Some(code) = layout.value_op(self.ctx, flow, i, false, None) {
                if layout.level >= Level::Pinned
                    && let Op::PutById { obj, .. } = inst.op
                {
                    return Some(format!("{}{code}", layout.guard_write(obj)));
                }
                return Some(code);
            }
            if layout.facts.load {
                if layout.level >= Level::Extent
                    && let Some(action) = layout.extent(self.ctx, flow, i)
                {
                    return Some(action);
                }
                let Op::GetById { obj, dst, atom, ic } = inst.op else {
                    return None;
                };
                return Some(format!(
                    "if(!ib4_read(vm,v{obj},{atom},ics+{ic},&tmp) || !ib4_narrow(tmp,&n{dst})) MISS; v{dst}=tmp;"
                ));
            }
            // Direct slots never change layout. Arbitrary property writes
            // have to rule out an alias before executing the potentially
            // shape-changing fallback. Calls either obey the same rule or
            // leave the region. The transaction can only edit existing slots.
            if let Op::PutById { obj, .. } | Op::PutByVal { obj, .. } | Op::PutByIdx { obj, .. } =
                inst.op
            {
                let op = layout
                    .store(self.ctx, flow, i)
                    .or_else(|| ops::emit(self.ctx.view, inst))?;
                let invalidate = if layout.level >= Level::Dense {
                    format!("if(layout->dense->owner==v{obj}) *layout->dense=(Ib4Dense){{0}}; ")
                } else {
                    String::new()
                };
                return Some(format!("{}{invalidate}{op}", layout.guard_write(obj)));
            }
            if layout.level >= Level::Dense && matches!(inst.op, Op::ArrayPush { .. }) {
                let op = ops::emit(self.ctx.view, inst)?;
                return Some(format!("*layout->dense=(Ib4Dense){{0}}; {op}"));
            }
        }
        let Op::GetLength { dst, obj } = inst.op else {
            return ops::emit(self.ctx.view, inst);
        };
        let Some(length) = self.length.as_ref() else {
            if self
                .layout
                .as_ref()
                .is_some_and(|l| l.level >= Level::Guarded)
            {
                return Some(format!(
                    "if(!ib4_length(c,v{obj},&tmp) && !ibex_aot_get_length(vm,c,v{obj},&tmp)) MISS; v{dst}=tmp;"
                ));
            }
            return ops::emit(self.ctx.view, inst);
        };
        // The getter only runs to completion. If either read or the
        // numeric guard fails, no value or tick has been committed.
        checked(flow, i, Phase::Pending)?;
        checked(flow, i, Phase::Returned)?;
        let frames = self.chain.len();
        if let Some(layout) = self.layout.as_mut()
            && layout.level >= Level::Derived
            && let Some(hot) = length_guard(layout, self.ctx, flow, i, obj)
            && let Some(role) = layout.predict(self.ctx, flow, i, obj)
        {
            layout.lengths.push((role, frames, offset, hot));
            let p = layout::member(role);
            let audit = if layout.verify {
                format!(
                    "uint32_t grant=*left+1; uint64_t answer; if(!{length}(vm,base,&grant,{frames}u,{offset}u,v{obj},&answer)||grant!=*left||answer!=tmp) __builtin_trap();"
                )
            } else {
                String::new()
            };
            if hot {
                // @ref LLP 0037.000.000#3 — verify stack capacity once.
                // The index itself can change. Read it and charge just
                // this call before publishing the returned value.
                let owner = if layout.known_receiver(flow, i, obj, role) {
                    String::new()
                } else {
                    format!("v{obj}!={p}->owner || ")
                };
                if layout.level >= Level::Index {
                    layout.length_result = Some(dst);
                    let index = layout.index_name(role);
                    return Some(format!(
                        "{{ if ({owner}*left<=1u) MISS; int32_t pos; \
                        if ({index}) {{ pos=layout->numbers[{index}?{index}-1:0]; }} else {{ \
                        Ib4Slot idx={p}->index; if(!ib4_smi_load(c+idx.storage+idx.offset,&pos,0,c)) MISS; }} \
                        if(pos==268435455) MISS; --*left; n{dst}=pos+1; tmp=ib4_box_i(n{dst}); {audit} v{dst}=tmp; }}"
                    ));
                }
                return Some(format!(
                    "{{ if ({owner}*left<=1u) MISS; Ib4Slot idx={p}->index; uint32_t sv=rd_u32(c+idx.storage+idx.offset); if((sv&STAG_MASK)!=STAG_SMI) MISS; --*left; tmp=f64_to_u64((double)(((int32_t)sv>>3)+1)); {audit} v{dst}=tmp; }}"
                ));
            }
            return Some(format!(
                "if(ib4_bound_length(vm,base,left,{frames}u,{offset}u,v{obj},{p},&tmp)) {{ {audit} }} else if(!{length}(vm,base,left,{frames}u,{offset}u,v{obj},&tmp)) MISS; v{dst}=tmp;"
            ));
        }
        Some(format!(
            "if(!{length}(vm,base,left,{frames}u,{offset}u,v{obj},&tmp)) MISS; v{dst}=tmp;"
        ))
    }

    pub(super) fn getters(&mut self) {
        let p = self.ctx.prefix;
        let entry = self.ctx.fa.fn_id;
        let name = format!("{p}_checked_length_{entry}");
        let cases=self.graph.bodies.iter().filter(|f|self.ctx.hints.compiled_fns.contains(&f.fn_id))
            .filter(|f|crate::activation::index_getter(f))
            .filter_map(|f|{
                let id=f.fn_id;
                let Op::GetById{atom,..}=f.insts[1].op else{return None;};
                let flow=Flow::new(self.graph,id).filter(Flow::verify)?;
                checked(&flow,0,Phase::Before)?;
                Some(format!("    case {id}u: if (!ib4_closure(vm,method,{id}u,{p}_fn_{id})) return 0; atom={atom}u; break;\n"))
            }).take(12).collect::<String>();
        if cases.is_empty() {
            return;
        }
        writeln!(self.helpers,r#"IBEX_ALWAYS_INLINE int {name}(VmState *vm, CallFrame *base, uint32_t *left,
    unsigned depth, unsigned regs, uint64_t obj, uint64_t *out) {{
    const uint8_t *c=vm->cage_base;
    if (ib4_length(c,obj,out)) return 1;
    if ((obj & PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *o=c+(uint32_t)obj;
    if (*o!=CELL_OBJECT) return ibex_aot_get_length(vm,c,obj,out);
    uint64_t method;
    int hit=ibex_aot_try_mega_get_key(vm,c,o,rd_u32(o+OFF_HDR_EXTRA),rd_u32(o)>>16,UINT32_MAX,&method);
    if (hit==1) {{ *out=method; return 1; }}
    if (hit!=2 || *left<=1u || vm->aot_depth>IBEX_AOT_MAX_DEPTH-depth ||
        vm->frames_end-base<=depth || (method&PTAG_MASK)!=PTAG_OBJECT ||
        !(uint32_t)method || c[(uint32_t)method]!=CELL_CLOSURE) return 0;
    uint32_t id=rd_u32(c+(uint32_t)method+OFF_HDR_EXTRA);
    uint16_t atom;
    switch (id) {{
{cases}    default: return 0;
    }}
    const FuncExecMeta *g=vm->funcs+id;
    uint64_t x;
    if (vm->reg_stack_end-(base->regs+base->num_regs)<regs+g->num_regs ||
        !ib4_read(vm,obj,atom,g->ics,&x) || x>=FIRST_TAG_BITS) return 0;
    --*left;
    *out=f64_to_u64(u64_to_f64(x)+1.);
    return 1;
}}"#).unwrap();
        if self
            .layout
            .as_ref()
            .is_some_and(|l| l.level >= Level::Derived)
        {
            // Use the same exact code and module test in both callers.
            writeln!(self.helpers,r#"static __attribute__((noinline,unused)) int {name}_bind(VmState *vm, Ib4Layout *item) {{
    if (!item->header) return 0;
    const uint8_t *c=vm->cage_base, *o=c+(uint32_t)item->owner;
    uint64_t method;
    if (ibex_aot_try_mega_get_key(vm,c,o,rd_u32(o+OFF_HDR_EXTRA),rd_u32(o)>>16,UINT32_MAX,&method)!=2 ||
        (method&PTAG_MASK)!=PTAG_OBJECT || !(uint32_t)method || c[(uint32_t)method]!=CELL_CLOSURE) return 0;
    uint32_t id=rd_u32(c+(uint32_t)method+OFF_HDR_EXTRA);
    uint16_t atom;
    switch (id) {{
{cases}    default: return 0;
    }}
    (void)atom;
    item->index=ib4_bind_field(vm,item,id,0u);
    item->getter_regs=vm->funcs[id].num_regs;
    return 1;
}}"#).unwrap();
        }
        self.length = Some(name);
    }

    /// Reuse the verified group when an entire nested call can roll back.
    /// Do not consume any of its speculative cross-operation cache here.
    pub(super) fn transaction(&self, site: &CallSite, pc: usize) -> Option<String> {
        let tx = &self.ctx.virtuals?.tx;
        let id = tx.target(self.ctx.fa.fn_id, pc)?;
        if site.args.len() > 3
            || self.ctx.view.function_meta(id)?.num_params as usize != site.args.len()
        {
            return None;
        }
        let (atom, ic) = site.lookup?;
        let obj = site.receiver?;
        let dst = site.dst;
        let p = self.ctx.prefix;
        let args = (0..3)
            .map(|j| {
                site.args
                    .get(j)
                    .map_or_else(|| "ETAG_UNDEFINED".into(), |r| format!("v{r}"))
            })
            .collect::<Vec<_>>()
            .join(",");
        Some(format!(
            "{{ uint64_t cv; if (!aot_profiled_method(vm,c,v{obj},{atom},ics+{ic},&cv) || !{p}_tx_root_{id}(vm,base,cv,v{obj},{args},left,&tmp,&tx_cache_{pc})) MISS; v{dst}=tmp; }}"
        ))
    }
}
