//! Compile either a read-only call tree or a verified method with a final commit.
//! Each branch that cannot compute the entire return retries the original call.
//! @ref LLP 0037.000#45 — nested calls commit their results and fuel together.

use super::{emit_fast_leaf_inner, is_fast_leaf_op, op_allocates_in_fast_leaf};
use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst};
use crate::pgo_feedback::PgoFeedback;
use crate::program::short_call as call;
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

// Reserve enough slots for any candidate. A length getter's identity
// is only known once the caller probes the live accessor pair.
const GETTER_REGS: u16 = 8;

#[derive(Clone, Copy)]
enum Step {
    Exit,
    Scalar,
    PolyRead,
    Length,
    Require(u8),
    Guest(u32),
    Builtin,
}

pub(crate) struct Body {
    steps: Vec<Step>,
    depth: usize,
    slots: usize,
    cost: usize,
}

#[derive(Default)]
pub(crate) struct Regions {
    pub(crate) min_site_hits: u64,
    bodies: BTreeMap<u32, Body>,
    sites: BTreeMap<(u32, usize), Site>,
    order: Vec<u32>,
    getters: Vec<u32>,
}

impl Regions {
    pub(crate) fn plan(
        view: &ModuleView<'_>,
        functions: &[Option<FuncAnalysis>],
        feedback: Option<&PgoFeedback>,
        leaves: &BTreeSet<u32>,
    ) -> Self {
        let mut plan = Self::default();
        let Some(fb) = feedback else { return plan };
        // @ref LLP 0037.000#52 — a read-only accessor can contribute one
        // entry tick to a speculative caller without making an inner frame.
        for &id in leaves {
            let Some(f) = functions[id as usize].as_ref() else {
                continue;
            };
            if f.meta.num_params == 0
                && f.meta.num_regs <= GETTER_REGS
                && f.meta.flags
                    & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
                    == 0
                && f.meta.code_len <= 24
                && !f.insts.iter().any(|inst| {
                    op_allocates_in_fast_leaf(&inst.op)
                        || matches!(inst.op, Eq { .. } | Neq { .. } | GetGlobalById { .. })
                })
                && f.insts.iter().any(|i| matches!(i.op, LoadThis(_)))
                && crate::emit::loop_fast::distinct_sites(f)
            {
                plan.getters.push(id);
            }
        }
        let hot = fb.hot_callees();
        let total = hot.values().fold(0u64, |n, x| n.saturating_add(*x));
        // Bound code growth by relative frequency. A large profile should
        // not expand every cold invocation, even when all are monomorphic.
        let floor = (total / 1024).max(1);
        plan.min_site_hits = floor;
        let mut pending: BTreeSet<_> = hot
            .into_iter()
            .filter_map(|(id, n)| (n >= floor).then_some(id))
            .collect();
        // Only the previous rounds can supply children. Recursive edges
        // cannot pick themselves and emitted definitions precede their uses.
        for _ in 0..3 {
            let mut batch = Vec::new();
            for &id in &pending {
                let Some(Some(f)) = functions.get(id as usize) else {
                    continue;
                };
                if let Some(b) = plan.analyze(view, f, fb) {
                    batch.push((id, b));
                }
            }
            if batch.is_empty() {
                break;
            }
            for (id, b) in batch {
                pending.remove(&id);
                plan.order.push(id);
                plan.bodies.insert(id, b);
            }
        }
        for f in functions.iter().flatten() {
            if !crate::emit::loop_fast::distinct_sites(f) {
                continue;
            }
            for inst in &f.insts {
                let Some(&(kid, hits)) = fb
                    .mono_calls
                    .get(&(f.fn_id, (inst.pc + inst.len - 1) as u32))
                else {
                    continue;
                };
                if hits < floor {
                    continue;
                }
                let Some(c) = call(inst) else { continue };
                let Some(Some(child)) = functions.get(kid as usize) else {
                    continue;
                };
                if method(child)
                    && usize::from(child.meta.num_params) == c.args.len()
                    && c.receiver.is_some()
                {
                    // @ref LLP 0037.000#72 — profile for profitability only.
                    // Both bytecode proofs are checked again at execution.
                    let memo = child.meta.num_ics == 4
                        && child.meta.num_params == 0
                        && [0, 2].into_iter().all(|ic| {
                            fb.ic_kind(kid, ic)
                                == Some(crate::pgo_feedback::IcFeedbackKind::MonoOwnOverflow)
                        });
                    plan.sites
                        .insert((f.fn_id, inst.pc), Site::Method { kid, memo });
                } else if !child.is_fast_leaf
                    && let Some(b) = plan.bodies.get(&kid)
                {
                    plan.sites.insert(
                        (f.fn_id, inst.pc),
                        Site::Pure {
                            kid,
                            depth: b.depth,
                            slots: b.slots,
                        },
                    );
                }
            }
        }
        // Do not parse unused candidates in every Clang shard.
        let mut needed = BTreeSet::new();
        for site in plan.sites.values() {
            if let Site::Pure { kid, .. } = site {
                needed.insert(*kid);
            }
        }
        for id in plan.order.iter().rev() {
            if needed.contains(id) {
                for step in &plan.bodies[id].steps {
                    if let Step::Guest(child) = step {
                        needed.insert(*child);
                    }
                }
            }
        }
        plan.order.retain(|id| needed.contains(id));
        plan
    }

    fn analyze(&self, view: &ModuleView<'_>, f: &FuncAnalysis, fb: &PgoFeedback) -> Option<Body> {
        use ibex_bc::{FUNC_FLAG_NO_PROTOTYPE, FUNC_FLAG_NON_CONSTRUCTOR};
        if f.has_loops
            || !f.handlers.is_empty()
            || f.meta.flags & !(FUNC_FLAG_NON_CONSTRUCTOR | FUNC_FLAG_NO_PROTOTYPE) != 0
            || f.meta.num_params > 3
            || f.meta.num_regs > 24
            || f.insts.len() > 36
            || !crate::emit::loop_fast::distinct_sites(f)
        {
            return None;
        }
        let mut steps = vec![Step::Exit; f.insts.len() + 1];
        let mut depth = 0usize;
        let mut slots = 0;
        let mut cost = 0;
        // Traverse the forward CFG backwards. An unsupported path can
        // still leave a sibling that runs through a complete return.
        for (i, inst) in f.insts.iter().enumerate().rev() {
            let fall = !matches!(steps[i + 1], Step::Exit);
            let jump = if let Some(t) = inst.op.jump_target() {
                if t <= inst.pc {
                    return None;
                }
                !matches!(steps[*f.pc_to_idx.get(&t)?], Step::Exit)
            } else {
                false
            };
            steps[i] = match inst.op {
                Ret(_) | RetUndef => Step::Scalar,
                Jmp { .. } | Jmp32 { .. } if !jump => Step::Exit,
                _ if !fall && !jump => Step::Exit,
                RequireObject { src } => Step::Require(src),
                GetLength { .. } if self.has_getter() => {
                    depth = depth.max(1);
                    slots = slots.max(usize::from(GETTER_REGS));
                    Step::Length
                }
                _ if is_fast_leaf_op(&inst.op, inst.pc) && !op_allocates_in_fast_leaf(&inst.op) => {
                    // @ref LLP 0037.000#70 — spend the extra miss path only
                    // on observed polymorphism. Always check the live cache.
                    if let GetById { ic, .. } = inst.op
                        && fb.ic_kind(f.fn_id, ic)
                            == Some(crate::pgo_feedback::IcFeedbackKind::PolyOwnInline)
                    {
                        Step::PolyRead
                    } else {
                        Step::Scalar
                    }
                }
                _ => {
                    if matches!(inst.op, ThrowError { .. } | Throw(_)) {
                        continue;
                    }
                    let c = call(inst)?;
                    if let Some(kid) = fb.mono_callee(f.fn_id, inst.pc, inst.len) {
                        let b = self.bodies.get(&kid)?;
                        depth = depth.max(b.depth);
                        slots = slots.max(b.slots);
                        cost += b.cost;
                        Step::Guest(kid)
                    } else if c.args.len() == 1
                        && c.lookup.is_some_and(|(atom, _)| {
                            matches!(
                                view.string_to_rust(atom.into()).as_deref(),
                                Some("isArray" | "has" | "get")
                            )
                        })
                    {
                        Step::Builtin
                    } else {
                        return None;
                    }
                }
            };
            if !matches!(steps[i], Step::Exit) {
                cost += 1;
            }
        }
        if matches!(steps[0], Step::Exit) || cost > 72 {
            return None;
        }
        if f.insts
            .iter()
            .any(|inst| matches!(inst.op, Eq { .. } | Neq { .. }))
        {
            return None;
        }
        Some(Body {
            steps,
            depth: depth + 1,
            slots: slots + usize::from(f.meta.num_regs.max(3)),
            cost,
        })
    }

    pub(crate) fn emit_getter_guard(
        &self,
        out: &mut String,
        ctx: &crate::emit::EmitCtx<'_>,
        obj: u8,
    ) {
        if self.has_getter() {
            let left = if ctx.fa.needs_budget {
                "budget"
            } else {
                "vm->fuel_budget_left"
            };
            let _ = write!(
                out,
                " && !(vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp+1 < vm->frames_end && vm->reg_stack_end-(fp->regs+fp->num_regs)>={GETTER_REGS} && {}_length_getter(vm,cage,r{obj},&{left},&_lv))",
                ctx.prefix
            );
        }
    }

    fn has_getter(&self) -> bool {
        !self.getters.is_empty()
    }

    pub(crate) fn emit(
        &self,
        out: &mut String,
        view: &ModuleView<'_>,
        fs: &[Option<FuncAnalysis>],
        prefix: &str,
    ) {
        if self.has_getter() {
            // A type-2 hit resolves the current getter, including prototype
            // epoch validation. The dispatcher checks the linked AOT entry.
            let _ = writeln!(
                out,
                "static inline __attribute__((unused)) int {prefix}_length_getter(
    VmState *vm, uint8_t *cage, uint64_t obj, uint32_t *left, uint64_t *out) {{
    if ((obj & PTAG_MASK) != PTAG_OBJECT || *left <= 1u || vm->gc_stress) return 0;
    const uint8_t *o = cage + (uint32_t)obj;
    if (*o != CELL_OBJECT) return 0;
    uint64_t getter;
    if (ibex_aot_try_mega_get_key(vm,cage,o,rd_u32(o+OFF_HDR_EXTRA),
            rd_u32(o)>>16,UINT32_MAX,&getter) != 2) return 0;
    const uint8_t *cl = cage + (uint32_t)getter;
    if (*cl != CELL_CLOSURE || rd_u32(cl+OFF_CL_MOD_ID) != vm->cur_module_id) return 0;
    uint32_t id = rd_u32(cl+OFF_HDR_EXTRA);
    switch (id) {{"
            );
            for id in &self.getters {
                let _ = writeln!(out, "    case {id}u:");
            }
            let _ = writeln!(
                out,
                "        if (!vm->funcs[id].code || !{prefix}_dispatch_fast_leaf(vm,cage,id,
            (uint32_t)getter,obj,ETAG_UNDEFINED,ETAG_UNDEFINED,ETAG_UNDEFINED,out)) return 0;
        --*left;
        return 1;
    default: return 0;
    }}
}}"
            );
        }
        if self.sites.is_empty() {
            return;
        }
        if self
            .sites
            .values()
            .any(|s| matches!(s, Site::Method { memo: true, .. }))
        {
            out.push_str(include_str!("region/memo.c"));
        }
        for id in &self.order {
            let f = fs[*id as usize].as_ref().unwrap();
            emit_fast_leaf_inner(out, view, f, prefix, super::LeafKind::Ordinary, Some(&self.bodies[id]));
        }
    }

    pub(crate) fn at(&self, fid: u32, pc: usize) -> Option<&Site> {
        self.sites.get(&(fid, pc))
    }
}

fn arguments(args: &[u8]) -> String {
    (0..3)
        .map(|i| {
            args.get(i)
                .map_or_else(|| "ETAG_UNDEFINED".to_string(), |r| format!("r{r}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl Body {
    pub(super) fn poly_read(&self, index: usize) -> bool {
        matches!(self.steps[index], Step::PolyRead)
    }

    pub(super) fn step(&self, out: &mut String, prefix: &str, i: usize, inst: &Inst) -> bool {
        match self.steps[i] {
            Step::Scalar | Step::PolyRead => return false,
            Step::Length => {
                let GetLength { dst, obj } = inst.op else {
                    unreachable!()
                };
                // A failed data lookup may populate its output with a getter.
                // Keep the receiver intact when dst and obj name the same register.
                let _ = writeln!(
                    out,
                    "    if ((r{obj}&PTAG_MASK) == PTAG_STRING ||
        ((r{obj}&PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)r{obj}] == CELL_ARRAY))
        r{dst}=f64_to_u64((double)rd_u32(cage+(uint32_t)r{obj}+4));
    else {{ uint64_t lv;
        if (!ibex_aot_get_length(vm,cage,r{obj},&lv) &&
             !{prefix}_length_getter(vm,cage,r{obj},left,&lv)) FL_BAIL();
        r{dst}=lv;
    }}"
                );
            }
            Step::Exit => out.push_str("    FL_BAIL();\n"),
            Step::Require(src) => {
                let _ = writeln!(
                    out,
                    "    if (r{src} == ETAG_UNDEFINED || r{src} == ETAG_NULL) FL_BAIL();"
                );
            }
            step => {
                let c = call(inst).unwrap();
                let tv = c
                    .receiver
                    .map_or_else(|| "ETAG_UNDEFINED".to_string(), |r| format!("r{r}"));
                let dst = c.dst;
                out.push_str("    { uint64_t cv;\n");
                if let Some(reg) = c.target {
                    let _ = writeln!(out, "      cv=r{reg};");
                } else {
                    let (atom, ic) = c.lookup.unwrap();
                    let _ = writeln!(
                        out,
                        "      if (!aot_get_callee(vm,cage,{tv},{atom},&ics[{ic}],&cv)) FL_BAIL();"
                    );
                }
                if let Step::Guest(kid) = step {
                    let args = arguments(&c.args);
                    let _ = writeln!(
                        out,
                        "      if (!{prefix}_region_{kid}(vm,cage,cv,{tv},{args},left,&r{dst})) FL_BAIL();"
                    );
                } else {
                    let arg = c.args[0];
                    let _=writeln!(out,"      if ((cv & PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)cv]!=CELL_NATIVE_FN || rd_u32(cage+(uint32_t)cv+OFF_NF_BOUND_CAP)) FL_BAIL();
      uint32_t bid=rd_u32(cage+(uint32_t)cv+4);
      if (bid==BID_ARRAY_IS_ARRAY) {{
          if (!inline_try_array_is_array(vm,cage,r{arg},&r{dst})) FL_BAIL();
      }} else if ((bid==BID_SET_HAS || bid==BID_MAP_GET || bid==BID_MAP_HAS) && (r{arg}&PTAG_MASK)==PTAG_STRING) {{
          uint64_t key=r{arg};
          if (!ibex_try_coll_lookup_fast(vm,cage,{tv},&key,(bid<<16)|1u,&r{dst})) FL_BAIL();
      }} else FL_BAIL();");
                }
                out.push_str("    }\n");
            }
        }
        true
    }
}

// A cheap emission filter. The verified runtime proof is authoritative,
// including register dependencies, writable sites and instruction order.
fn method(f: &FuncAnalysis) -> bool {
    let ops = &f.insts;
    if f.meta.code_len > 192
        || f.has_loops
        || !f.handlers.is_empty()
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return false;
    }
    let op = |i: usize| ops.get(i).map(|x| x.op);
    match (f.meta.num_params, f.meta.num_ics, op(0)) {
        (0, 1, Some(GetUpval { .. })) => matches!(op(3), Some(PutById { .. })),
        (0, 4, Some(LoadThis(_))) => {
            matches!(op(1), Some(GetUpval { .. }))
                && matches!(op(5), Some(CallProp0 { .. }))
                && matches!(op(6), Some(PutById { .. }))
        }
        (0, 5, Some(LoadThis(_))) => {
            matches!(op(4), Some(CallThis1 { .. }))
                && ops.iter().any(|x| matches!(x.op, PutById { .. }))
        }
        (1, 6, Some(LoadThis(_))) if matches!(op(2), Some(CallProp1 { .. })) => {
            ops.iter().any(|x| matches!(x.op, CallThis2 { .. }))
        }
        (1, 3.., Some(LoadThis(_))) => {
            matches!(op(2), Some(Add { .. })) && matches!(op(5), Some(JLess { .. }))
        }
        _ => false,
    }
}

pub(crate) enum Site {
    Pure {
        kid: u32,
        depth: usize,
        slots: usize,
    },
    Method {
        kid: u32,
        memo: bool,
    },
}

impl Site {
    pub(crate) fn begin(
        &self,
        out: &mut String,
        caller: (&crate::emit::EmitCtx<'_>, usize),
        dst: u8,
        cv: &str,
        tv: &str,
        args: &[u8],
    ) {
        let (ctx, index) = caller;
        let prefix = ctx.prefix;
        match self {
            Site::Pure { kid, depth, slots } => {
                let supplied = arguments(args);
                let _ = writeln!(
                    out,
                    "    {{ uint32_t left=budget; uint64_t result;
    if (!vm->gc_stress && vm->aot_depth+{depth}u<=IBEX_AOT_MAX_DEPTH &&
        vm->frames_end-fp > {depth} && vm->reg_stack_end-(fp->regs+fp->num_regs) >= {slots} &&
        {prefix}_region_{kid}(vm,cage,{cv},{tv},{supplied},&left,&result)) {{
        r{dst}=result; budget=left;
    }} else {{"
                );
            }
            Site::Method { kid, memo } => {
                let fast = if *memo {
                    format!(
                        "(ticks = ibex_memo_read_byte(vm,fp,{cv},{tv},{kid}u,budget,&result)) || "
                    )
                } else {
                    String::new()
                };
                let arg = args
                    .first()
                    .map_or_else(|| "ETAG_UNDEFINED".to_string(), |r| format!("r{r}"));
                let _ = writeln!(
                    out,
                    "    {{ uint64_t result; uint32_t ticks;
    if (vm->funcs[{kid}].aot_fn == {prefix}_fn_{kid} &&
        ({fast}(ticks = ibex_aot_try_checked_method(vm,fp,{cv},{tv},{arg},{kid}u,budget,&result)))) {{
        r{dst}=result; budget-=ticks;"
                );
                // This path may write an ordinary field or a byte. Retire
                // any hoisted state that the original call would kill.
                crate::dataview_opt::emit_dv_invalidate(out, &ctx.dv_plan, index);
                crate::num_opt::emit_glicm_invalidate(out, &ctx.glicm_plan, index);
                crate::ta_opt::emit_ta_invalidate(out, &ctx.ta_plan, index);
                out.push_str("    } else {\n");
            }
        }
    }
}
