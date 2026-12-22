//! @ref LLP 0037.000.000#3 — a private entry for a dynamically selected
//! leaf. Until the final operation, rejection leaves the original call
//! untouched, including its grant and its unspilled operands.
use super::*;
use crate::analyze::op_normal_succs;

fn native(view: &ModuleView<'_>, site: &CallSite, bid: u32, terminal: bool) -> Option<String> {
    let n = site.args.len();
    if n > 4 {
        return None;
    }
    let recv = receiver(site, "v");
    let lookup = if let Some(r) = site.target {
        format!("uint64_t cv=v{r};")
    } else {
        let (atom, ic) = site.lookup?;
        if view.string_to_rust(atom.into()).as_deref() == Some("fill") {
            return None;
        }
        format!("uint64_t cv; if(!aot_profiled_method(vm,c,{recv},{atom}u,ics+{ic},&cv)) MISS;")
    };
    let values = if n == 0 {
        "NULL".to_string()
    } else {
        format!("(const uint64_t[]){{{}}}", &args(site, "v")[2..])
    };
    let apply = if bid == 131 && n == 2 {
        format!(
            "ib4_native_id(c,cv,BID_FUNCTION_CALL) && ib4_native_id(c,{recv},BID_OBJECT_PROTO_HAS_OWN) && ibex_try_call_native_fast(vm,c,BID_OBJECT_PROTO_HAS_OWN,v{},&v{},1u,&tmp)",
            site.args[0], site.args[1]
        )
    } else if matches!(
        (bid, n),
        (37 | 38, 1) | (65..=67, 1..=2) | (19, 2) | (20, 1)
    ) || (terminal && matches!((bid, n), (70, 0) | (62 | 63, 1..=2)))
    {
        format!(
            "ib4_native_id(c,cv,{bid}u) && ibex_try_call_native_fast(vm,c,{bid}u,{recv},{values},{n}u,&tmp)"
        )
    } else if sites::primitive(bid, n, true) {
        format!("ib4_builtin(vm,c,cv,{recv},{bid}u,{values},{n}u,&tmp)")
    } else if terminal && sites::changes_array(bid, n) {
        let first = site
            .args
            .first()
            .map_or("ETAG_UNDEFINED".into(), |r| format!("v{r}"));
        format!("ib4_array_change(vm,c,cv,{recv},{bid}u,{first},&tmp)")
    } else if terminal {
        format!("ib4_native(vm,cv,{recv},{values},{n}u,{bid}u,&tmp)")
    } else {
        return None;
    };
    Some(format!(
        "{{ {lookup} if (!({apply})) MISS; v{}=tmp; }}",
        site.dst
    ))
}

// @ref LLP 0004#literal-initialization-and-string-addition — reserve and
// publish a new result only after checking all SmallValue conversions.
fn record(flow: &Flow<'_>, i: usize) -> Option<String> {
    let f = flow.body();
    let Op::NewObjectWithBuffer { dst, tid } = f.insts[i].op else {
        return None;
    };
    let mut pack = String::new();
    for k in 0..=8 {
        let inst = f.insts.get(i + k + 1)?;
        checked(flow, i + k + 1, Phase::Before)?;
        match inst.op {
            Op::PutOwnBySlot { obj, slot, val }
                if obj == dst && val != dst && usize::from(slot) == k =>
            {
                write!(
                    pack,
                    "if(!pack_sv_noalloc(v{val},&fields[{k}])) return (AotRes){{0,0}}; "
                )
                .unwrap();
            }
            Op::Ret(r) if r == dst && k > 0 => {
                return Some(format!(
                    "{{ uint32_t fields[{k}]; {pack} if (!inline_new_object_buf_prefix(vm,c,{tid}u,fields,{k}u,&tmp)) return (AotRes){{0,0}}; return (AotRes){{tmp,1}}; }}"
                ));
            }
            _ => return None,
        }
    }
    None
}

// @ref LLP 0037.000#169 — only the nonreentrant query can
// continue in a private entry. A miss has no committed effect.
fn query(op: Op) -> Option<String> {
    match op {
        Op::InstanceOf { dst, lhs, rhs } => Some(format!(
            "{{ uint32_t hit; if (!ibex_rt_instanceof_fast(vm,c,v{lhs},v{rhs},&hit)) MISS; v{dst}=ETAG_BOOL|hit; }}"
        )),
        Op::In { dst, key, obj } => Some(format!(
            "if (!ibex_try_in_obj_str_fast(vm,c,v{key},v{obj},&tmp)) MISS; v{dst}=tmp;"
        )),
        Op::CallBuiltin {
            dst,
            bid: 402,
            base,
            argc: 2,
        } => Some(format!(
            "if (!ibex_try_private_brand_get(vm,c,v{base},v{},&tmp)) MISS; v{dst}=tmp;",
            base.checked_add(1)?
        )),
        _ => None,
    }
}

fn body(
    flow: &Flow<'_>,
    view: &ModuleView<'_>,
    profile: &PgoFeedback,
    prefix: &str,
    name: &str,
    queries: bool,
    setter: bool,
) -> Option<String> {
    let f = flow.body();
    if !ordinary(f.meta.flags)
        || f.start != Start::Entry
        || f.meta.num_params > 4
        || f.meta.num_regs > 48
        || f.insts.len() > 200
        || !flow.verify()
    {
        return None;
    }
    let id = f.fn_id;
    let regs = f.meta.num_regs;
    let mut out = format!(
        "static inline __attribute__((always_inline)) AotRes {name}(VmState *vm, CallFrame *fp, uint64_t fn, uint64_t tv, uint64_t v0, uint64_t v1, uint64_t v2, uint64_t v3) {{
    if (!ib4_closure(vm,fn,{id}u,{prefix}_fn_{id}) ||
        (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs)) < {}u) return (AotRes){{0,0}};
    uint8_t *c=vm->cage_base;
    const Pic4 *ics=vm->funcs[{id}u].ics;
    uint64_t tmp;
",
        regs.max(4)
    );
    for r in 4..regs {
        writeln!(out, "    uint64_t v{r}=ETAG_UNDEFINED;").unwrap();
    }
    let mut reachable = BTreeSet::from([0usize]);
    let mut returns = false;
    for (i, inst) in f.insts.iter().enumerate() {
        if !reachable.contains(&i) {
            continue;
        }
        let pc = inst.pc;
        checked(flow, i, Phase::Before)?;
        // At a commit there must be no further test, even on a cold
        // successor. A pure miss discards all locals before retrying.
        let terminal = f
            .insts
            .get(i + 1)
            .is_some_and(|x| matches!(x.op, Op::Ret(_) | Op::RetUndef))
            || (setter && matches!(inst.op, Op::PutById { .. }) && setters::exits(flow, i));
        if f.label_pcs.contains(&pc) {
            writeln!(out, "at_{pc}: ;").unwrap();
        }
        if let Some(record) = record(flow, i) {
            returns = true;
            writeln!(out, "    {record}").unwrap();
            continue;
        }
        let line = if queries && let Some(line) = query(inst.op) {
            Some(line)
        } else if let Some(site) = CallSite::at(inst) {
            let bid = profile
                .values
                .get(&(id, (pc + inst.len - 1) as u32))
                .map_or(0, |v| v.native);
            native(view, &site, bid, terminal)
        } else if let Op::Ret(r) = inst.op {
            returns = true;
            Some(format!("return (AotRes){{v{r},1}};"))
        } else if matches!(inst.op, Op::RetUndef) {
            returns = true;
            Some("return (AotRes){ETAG_UNDEFINED,1};".to_string())
        } else if inst.op.jump_target().is_some_and(|p| p <= pc)
            || (restart::commits(inst) && !terminal)
        {
            None
        } else {
            ops::emit(view, inst).or_else(|| restart::compare(inst.op))
        };
        if let Some(line) = line {
            writeln!(out, "    {}", line.replace("MISS", "return (AotRes){0,0}")).unwrap();
            reachable.extend(
                op_normal_succs(inst.op, i, f.insts.len(), &f.pc_to_idx)
                    .into_iter()
                    .flatten(),
            );
        } else {
            out.push_str("    return (AotRes){0,0};\n");
        }
    }
    out.push_str("    return (AotRes){0,0};\n}\n");
    returns.then_some(out)
}

pub(crate) struct Private<'a> {
    plan: &'a Plan,
    parent: Flow<'a>,
    policy: &'a trials::Policy,
    declared: bool,
    remaining: usize,
}

impl Plan {
    pub(crate) fn private(&self, ctx: &EmitCtx<'_>) -> Option<Private<'_>> {
        let policy = self.private.as_ref()?;
        let f = ctx.fa;
        if !f.needs_budget
            || !f.needs_cage
            || f.start != Start::Entry
            || !f.needs_fm
            || f.fn_id == ctx.view.header.entry_func
        {
            return None;
        }
        let parent = Flow::new(&self.graph, f.fn_id).filter(Flow::verify)?;
        Some(Private {
            plan: self,
            parent,
            policy,
            declared: false,
            remaining: 480,
        })
    }
}

impl Private<'_> {
    pub(crate) fn open(
        &mut self,
        out: &mut String,
        helpers: &mut String,
        ctx: &EmitCtx<'_>,
        i: usize,
    ) -> Option<()> {
        let f = ctx.fa;
        let caller = f.fn_id;
        let inst = &f.insts[i];
        let pc = inst.pc;
        let fb = ctx.feedback?;
        let eligible = |id, hits| {
            if hits < 10000 || !ctx.hints.compiled_fns.contains(&id) {
                return None;
            }
            let child = Flow::new(&self.plan.graph, id)?;
            (child.body().insts.len() <= self.remaining).then_some(child)
        };
        let (child, recv, lookup, args, dst) = if let Op::PutById { obj, val, ic, atom } = inst.op {
            let id = self.plan.setters.target(atom)?;
            if f.meta.num_regs > 254
                || ctx.ic_kind(ic) != Some(crate::pgo_feedback::IcFeedbackKind::NonObjOrOther)
            {
                return None;
            }
            let hits = fb.values.get(&(caller, pc as u32))?.hits;
            checked(&self.parent, i, Phase::Before)?;
            (
                eligible(id, hits)?,
                format!("r{obj}"),
                format!("ib4_setter(vm,cage,r{obj},fm->ics+{ic},&_target)"),
                vec![val],
                None,
            )
        } else {
            let site = CallSite::at(inst)?;
            let &(id, hits) = fb.mono_calls.get(&(caller, (pc + inst.len - 1) as u32))?;
            if site.args.len() > 4 {
                return None;
            }
            let child = eligible(id, hits)?;
            let pending = checked(&self.parent, i, Phase::Pending)?;
            checked(&self.parent, i, Phase::Returned)?;
            let entry = Checkpoint {
                index: 0,
                phase: Phase::Before,
            };
            if pending.call.as_ref()?.site != site
                || !self
                    .parent
                    .check_child(i, &pending, id, &child, entry, &child.frame(entry)?)
            {
                return None;
            }
            let recv = receiver(&site, "r");
            let lookup = if let Some(r) = site.target {
                format!("(_target=r{r},1)")
            } else {
                let (atom, ic) = site.lookup?;
                if ctx.view.string_to_rust(atom.into()).as_deref() == Some("fill") {
                    return None;
                }
                format!("aot_profiled_method(vm,cage,{recv},{atom}u,fm->ics+{ic},&_target)")
            };

            (child, recv, lookup, site.args, Some(site.dst))
        };
        let id = child.body().fn_id;
        let size = child.body().insts.len();
        let name = format!("{}_private_{id}_{caller}_{pc}", ctx.prefix);
        let code = body(
            &child,
            ctx.view,
            fb,
            ctx.prefix,
            &name,
            self.plan.queries,
            dst.is_none(),
        )?;
        self.remaining -= size;
        let record = self
            .policy
            .observe(helpers, &name, self.plan.graph.digest, caller, pc)?;
        if !self.declared {
            helpers.push_str(include_str!("../paths.c"));
            helpers.push_str(include_str!("sites.c"));
            helpers.push_str(include_str!("change.c"));
            self.declared = true;
        }
        if dst.is_none() {
            helpers.push_str(setters::LOOKUP);
        }
        helpers.push_str(&code);
        let args = (0..4)
            .map(|j| {
                args.get(j)
                    .map_or("ETAG_UNDEFINED".into(), |r| format!("r{r}"))
            })
            .collect::<Vec<String>>()
            .join(",");
        let store = dst
            .map(|r| format!(" r{r}=_leaf.value;"))
            .unwrap_or_default();
        writeln!(out,
            "    {{ AotRes _leaf={{0,0}}; uint64_t _target;
    if (budget>1u && !vm->gc_stress && vm->frames_end-fp>2 && vm->aot_depth<IBEX_AOT_MAX_DEPTH-1u && {lookup})
        _leaf={name}(vm,fp,_target,{recv},{args});
    unsigned _path_status=_leaf.status; {record}
    if (_path_status) {{ --budget;{store}").unwrap();
        ctx.reset_after_region(out);
        out.push_str("    } else {\n");
        Some(())
    }
}
