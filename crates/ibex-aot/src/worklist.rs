//! @ref LLP 0037.000#48 — speculative worklist regions with entry recovery.
use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst, op_use_def};
use crate::program::Predictions;
use std::fmt::Write;
mod batch;
mod records;
mod resume;
pub(crate) mod reverse;
mod transition;

// Native stack space is fixed. The compiler emits no recursive calls.
const MAX_WORK: usize = 512;
const MAX_PREDICATES: usize = 6;

fn ordinary(f: &FuncAnalysis) -> bool {
    f.handlers.is_empty()
        && f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            == 0
        && f.meta.num_regs <= 64
        && crate::emit::loop_fast::distinct_sites(f)
}

// A forward prelude can exit or reach the one array allocation. No edge
// may skip the definition or re-enter it. The array cannot be
// aliased, passed as a value, or reassigned. All other uses must be lowered
// by the stack emitter, never the ordinary instruction emitter.
fn local_worklist(f: &FuncAnalysis) -> Option<u8> {
    if !f.has_loops || !ordinary(f) || f.insts.len() > 256 {
        return None;
    }
    let first = f.insts.iter().find(|i| matches!(i.op, NewArray { .. }))?;
    let NewArray { dst: stack, .. } = first.op else {
        return None;
    };
    let mut pop = false;
    let mut push = false;
    for i in &f.insts {
        if i.op.jump_target().is_some_and(|target| {
            if i.pc < first.pc {
                target <= i.pc || target > first.pc
            } else {
                target <= first.pc
            }
        }) {
            return None;
        }
        if i.pc <= first.pc {
            if i.pc < first.pc && op_use_def(i.op, f.meta.num_regs).0.contains(stack) {
                return None;
            }
            continue;
        }
        // One allocation also gives the invariant loads a unique declaration site.
        // IterNext has a conditional destination omitted from ordinary liveness defs.
        if matches!(i.op, NewArray { .. } | IterNext { .. }) {
            return None;
        }
        let (reads, writes) = op_use_def(i.op, f.meta.num_regs);
        if writes.contains(stack) {
            return None;
        }
        if !reads.contains(stack) {
            continue;
        }
        match i.op {
            ArrayPush { arr, val } if arr == stack && val != stack => (),
            CallProp0 { obj, .. } if obj == stack => pop = true,
            GetLength { obj, .. } | GetById { obj, .. } if obj == stack => (),
            CallThis1 {
                callee, this_r, a0, ..
            } if this_r == stack && callee != stack && a0 != stack => push = true,
            CallThis2 {
                callee,
                this_r,
                a0,
                a1,
                ..
            } if this_r == stack && callee != stack && a0 != stack && a1 != stack => push = true,
            _ => return None,
        }
    }
    (pop && push).then_some(stack)
}

// A callback's own call may be polymorphic. Collect bounded candidates
// for read-only predicates. Presence in this list never proves the target.
fn predicate(f: &FuncAnalysis, feedback: Predictions<'_>) -> bool {
    if !ordinary(f) || f.has_loops || f.meta.num_params != 1 || f.insts.len() > 40 {
        return false;
    }
    let mut saw_read = false;
    for i in &f.insts {
        match i.op {
            GetById { ic, .. } => {
                saw_read |= match feedback {
                    Predictions::Observed(p) => p.ic_kinds.contains_key(&(f.fn_id, ic)),
                    Predictions::Static(_) => true,
                }
            }
            GetUpval { .. }
            | GetUpvals { .. }
            | GetByIdx { .. }
            | LoadCell { .. }
            | JTrue { .. }
            | JFalse { .. }
            | JStrictEq { .. }
            | JStrictNeq { .. }
            | Ret(_)
            | RetUndef
            | LoadTrue(_)
            | LoadFalse(_)
            | LoadUndef(_) => (),
            _ => return false,
        }
    }
    saw_read
}

struct Plan<'a> {
    specialize_cases: bool,
    journal: bool,
    header: Option<usize>,
    functions: &'a [Option<FuncAnalysis>],
    records: Option<records::Records>,
    fb: Predictions<'a>,
    view: &'a ibex_bc::ModuleView<'a>,
    tracing: Option<usize>,
    decisions: bool,
    prefix: &'a str,
    root: u32,
    children: String,
    candidates: Vec<u32>,
    calls: usize,
    facts: usize,
    slots: [u16; 2],
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &crate::emit::EmitCtx<'_>,
    module: Option<&crate::PreparedModule<'_>>,
) -> Option<(usize, String)> {
    if ctx.fa.start != crate::analyze::Start::Entry || !ctx.fa.has_loops {
        return None;
    }
    let module = module?;
    let fb = if let Some(feedback) = ctx.feedback {
        Predictions::Observed(feedback)
    } else {
        let plan = module.paths.as_ref().filter(|p| p.static_traversals)?;
        Predictions::Static(&plan.graph)
    };
    let f = module.analyses[ctx.fa.fn_id as usize].as_ref()?;
    let (code, hook, header) = generate(&module.analyses, f, fb, ctx.prefix, ctx.view)?;
    helpers.push_str(&code);
    if let Some(pc) = header {
        out.push_str("    uint32_t wl_epoch = vm->proto_mutation_epoch;\n");
        return Some((pc, hook));
    }
    out.push_str(&hook);
    None
}

fn generate(
    functions: &[Option<FuncAnalysis>],
    f: &FuncAnalysis,
    feedback: Predictions<'_>,
    prefix: &str,
    view: &ibex_bc::ModuleView<'_>,
) -> Option<(String, String, Option<usize>)> {
    let stack = local_worklist(f)?;
    // @ref LLP 0037.000#51 — project private records at their one consumption site.
    let records = if f
        .insts
        .iter()
        .any(|i| matches!(i.op, NewObjectWithBuffer { .. }))
    {
        Some(records::plan(f, stack, view)?)
    } else {
        None
    };
    if !f
        .insts
        .iter()
        .any(|i| matches!(i.op, Call1 { .. }) && !feedback.targets(f, i).is_empty())
    {
        return None;
    }
    let mut candidates: Vec<_> = functions
        .iter()
        .flatten()
        .filter(|g| predicate(g, feedback))
        .map(|g| g.fn_id)
        .collect();
    candidates.sort_by_key(|&id| {
        std::cmp::Reverse(
            functions[id as usize]
                .as_ref()
                .unwrap()
                .insts
                .iter()
                .filter(|i| matches!(i.op, GetById { .. }))
                .count(),
        )
    });
    candidates.truncate(MAX_PREDICATES);
    let id = f.fn_id;
    let traversal = std::env::var("IBEX_AOT_IBEX4_TRAVERSAL");
    let mut plan = Plan {
        specialize_cases: matches!(traversal.as_deref(), Ok("decide" | "delay")),
        journal: false,
        header: None,
        functions,
        records,
        fb: feedback,
        view,
        tracing: None,
        decisions: false,
        prefix,
        root: id,
        children: String::new(),
        candidates,
        calls: 0,
        facts: 0,
        slots: [0; 2],
    };
    plan.header = resume::header(&plan, f, stack);
    plan.journal = plan.header.is_some() && traversal.as_deref() == Ok("delay");
    let params = if plan.journal {
        "uint64_t arr, WlJournal *journal"
    } else if plan.header.is_some() {
        "uint64_t arr, uint32_t *used"
    } else {
        "uint64_t *out_ret"
    };
    let body = plan.body(f, Some(stack), 0, None)?;
    let facts = plan.facts.max(1);
    if plan.calls == 0 {
        return None;
    }
    let depth = 1 + usize::from(plan.slots[1] != 0);
    let slots = plan.slots.iter().sum::<u16>();
    let mut code = String::from(include_str!("worklist.c"));
    if plan.decisions {
        code.push_str(include_str!("worklist/transition.c"));
    }
    code.push_str(&plan.children);
    let (signature, storage) = if plan.journal {
        code.push_str(resume::JOURNAL);
        (
            "static inline __attribute__((always_inline)) uint32_t wl_attempt",
            "uint64_t *pending=journal->pending;".to_owned(),
        )
    } else {
        (
            "static __attribute__((noinline)) uint32_t wl_run",
            format!("uint64_t pending[{MAX_WORK}];"),
        )
    };
    writeln!(code,"{signature}_{id}(VmState *vm, CallFrame *fp, uint32_t fuel, const uint64_t *args, {params}) {{
    WL_REQUIRE(!vm->gc_stress && vm->array_push_clean_epoch == vm->proto_epoch &&
        vm->aot_depth + {depth}u <= IBEX_AOT_MAX_DEPTH && vm->frames_end - fp > {depth} &&
        vm->reg_stack_end - (fp->regs + fp->num_regs) >= {slots});
    if (fuel > 65536u) fuel = 65536u;
    uint32_t remain = fuel, n = 0;
    {storage}
    uint64_t bindings[{facts}] = {{0}};
    WlRead memo = {{0}}, *last = &memo;
    uint32_t *left = &remain;
    uint64_t fn = fp->closure;
{body}
}}").unwrap();
    if plan.journal {
        code.push_str(&resume::finish(id));
    }
    let args = if f.meta.num_params == 0 {
        "NULL".to_owned()
    } else {
        let params = (0..f.meta.num_params)
            .map(|p| format!("r{p}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("(uint64_t[]){{{params}}}")
    };
    if let Some(pc) = plan.header {
        return Some((code, resume::hook(id, stack, &args), Some(pc)));
    }
    let hook = format!(
        "    {{ uint32_t used = wl_run_{id}(vm, fp, budget, {args}, out_ret); if (used) {{ budget -= used; SAVE_BUDGET(); return DISPATCH_OK; }} }}\n"
    );
    Some((code, hook, None))
}

impl Plan<'_> {
    fn guest(&mut self, f: &FuncAnalysis, i: &Inst, level: usize) -> String {
        let Call1 { dst, callee, a0 } = i.op else {
            unreachable!()
        };
        if level >= 2 {
            return "return 0;".into();
        }
        let mut targets = self.fb.targets(f, i);
        if targets.is_empty() && level == 1 {
            targets.clone_from(&self.candidates);
        }
        let mut s = String::new();
        for id in targets {
            let Some(Some(g)) = self.functions.get(id as usize) else {
                continue;
            };
            if ((!ordinary(g) || g.has_loops || g.insts.len() > 64) && records::prefix(g).is_none())
                || g.meta.num_params != 1
                || self.calls >= 16
            {
                continue;
            }
            self.calls += 1;
            let name = format!("wl_inline_{}_{}", self.root, self.calls);
            self.slots[level] = self.slots[level].max(g.meta.num_regs);
            let mut guard = format!("wl_closure(vm, v{callee}, {id}u, {}_fn_{id})", self.prefix);
            let proofs = binding_plan(g, self.facts, self.header.is_some());
            if let Some(p) = &proofs {
                let key = self.facts;
                self.facts += 1 + p.values.len();
                guard = format!(
                    "(WL_TAG(v{callee},PTAG_OBJECT) && bindings[{key}] == v{callee}) || {guard}"
                );
            }
            let Some(body) = self.body(g, None, level + 1, proofs) else {
                continue;
            };
            writeln!(self.children,"static inline int {name}(VmState *vm, uint64_t fn, uint64_t arg, WlRead *last, uint32_t *left, uint64_t *ret, uint64_t *bindings) {{
    WL_REQUIRE(*left > 1u); --*left;
{body}
}}").unwrap();
            writeln!(s,"if ({guard}) {{ WL_REQUIRE({name}(vm, v{callee}, v{a0}, last, left, &v{dst}, bindings)); }} else ").unwrap();
        }
        s.push_str("{ return 0; }");
        s
    }

    fn body(
        &mut self,
        f: &FuncAnalysis,
        stack: Option<u8>,
        level: usize,
        proofs: Option<Bindings>,
    ) -> Option<String> {
        let mut s = format!(
            "    uint8_t *cage = vm->cage_base;\n    Pic4 *ics = vm->funcs[{}].ics;\n",
            f.fn_id
        );
        for r in 0..f.meta.num_regs {
            let init = if r >= f.meta.num_params {
                "ETAG_UNDEFINED".into()
            } else if level > 0 {
                "arg".into()
            } else {
                format!("args[{r}]")
            };
            writeln!(s, "    uint64_t v{r} = {init};").unwrap();
        }
        if level == 0 && self.header.is_some() {
            s.push_str("    last->avoid=arr;\n");
        }
        if let Some(p) = &proofs {
            s.push_str(&p.setup);
        }
        let segmented = stack.is_some() && self.header.is_some();
        // @ref LLP 0037.000#170 — reuse a decision or batch only inside
        // the segment. A callback can change keys and pending children.
        let widen = segmented && self.specialize_cases;
        let mut invariant = std::collections::BTreeMap::new();
        if let Some(worklist) = stack {
            let body = f
                .insts
                .iter()
                .skip_while(|i| !matches!(i.op, NewArray { .. }))
                .collect::<Vec<_>>();
            let mut writes = crate::analyze::RegSet::EMPTY;
            for i in &body {
                writes.union_with(op_use_def(i.op, f.meta.num_regs).1);
            }
            for i in body {
                let (src, dst) = match i.op {
                    LoadCell { cell, dst } => (cell, dst),
                    GetByIdx { obj, dst, .. } => (obj, dst),
                    _ => continue,
                };
                if src != dst && src != worklist && !writes.contains(src) {
                    invariant.insert(i.pc, (dst, scalar(i, level, self.header.is_some())?));
                }
            }
        }
        let record = level == 0 && self.records.is_some();
        // Every lookup on the private array sees the same prototype and
        // epoch. Any populated site for the same key can prove its method.
        let mut stack_methods = std::collections::BTreeMap::new();
        if let Some(st) = stack {
            for inst in &f.insts {
                let (id, ic, atom) = match inst.op {
                    CallProp0 { obj, ic, atom, .. } if obj == st => ("BID_ARRAY_POP", ic, atom),
                    GetById { obj, ic, atom, .. } if obj == st => ("BID_ARRAY_PUSH", ic, atom),
                    _ => continue,
                };
                stack_methods
                    .entry((atom, id))
                    .or_insert_with(Vec::new)
                    .push(ic);
            }
            for ((atom, id), ics) in &stack_methods {
                let checks = ics
                    .iter()
                    .map(|ic| format!("wl_array_method(vm, &ics[{ic}], {id}, &stack_{atom}_{id})"))
                    .collect::<Vec<_>>()
                    .join(" || ");
                writeln!(s, "    uint64_t stack_{atom}_{id}; WL_REQUIRE({checks});").unwrap();
            }
        }
        let partial = if level == 0 { None } else { records::prefix(f) };
        let edges = stack.and_then(|st| {
            edge_chain(
                f,
                st,
                &invariant,
                self.records.as_ref(),
                self.specialize_cases,
            )
        });
        if edges.is_some() {
            s.push_str("    uint64_t wl_edges[16] = {0};\n");
        }
        let decision = edges
            .as_ref()
            .filter(|_| self.header.is_none() || widen)
            .and_then(|chain| {
                transition::build(f, chain, self.records.as_ref(), self.facts, widen)
            });
        if decision.is_some() {
            self.decisions = true;
            self.facts += 1;
            s.push_str("    WlDecision choices[WL_CLASSES]={0};\n");
        }
        if record {
            writeln!(s, "    uint64_t second[{MAX_WORK}]; uint32_t deferred=0;").unwrap();
        }
        for (idx, i) in f.insts.iter().enumerate() {
            if f.cfg_label_pcs.contains(&i.pc) {
                writeln!(s, "wl_{}: ;", i.pc).unwrap();
            }
            if segmented {
                if Some(i.pc) == self.header {
                    if self.journal {
                        s.push_str(resume::SEAL);
                    } else {
                        s.push_str(resume::COMMIT);
                    }
                }
                match i.op {
                    ArrayPush { arr, .. } if Some(arr) == stack => {
                        s.push_str(&resume::begin(arr, self.journal));
                        continue;
                    }
                    CallProp0 { dst, obj, .. } if Some(obj) == stack => {
                        s.push_str(&resume::pop(dst, self.journal));
                        continue;
                    }
                    RetUndef | Ret(_) => {
                        s.push_str("    return 0;\n");
                        continue;
                    }
                    _ => (),
                }
            }
            if level == 0
                && (self.header.is_none() || widen)
                && let Some(code) =
                    batch::lower(f, idx, stack?, self.records.as_ref(), widen, self.journal)
            {
                s.push_str(&code);
            }
            if let Some(g) = decision.as_ref().filter(|g| g.first == idx) {
                s.push_str(&g.before);
            }
            if let Some(chain) = &edges {
                if idx == chain.first {
                    s.push_str(&chain.code);
                }
                if (chain.first..chain.end).contains(&idx) {
                    continue;
                }
            }
            if let Some((cell, end)) = partial {
                if idx >= end {
                    // Forward targets in the cold suffix all lead to recovery.
                    if idx == end {
                        s.push_str("    return 0;\n");
                    }
                    continue;
                }
                if idx == cell {
                    continue;
                }
            }
            // The unmaterialized suffix can be appended to or discarded.
            // Every other read recovers, including a read at a later turn.
            if let Some(r) = self.records.as_ref().filter(|_| level == 0) {
                if let Some(lazy) = r.lazy {
                    if let Add { dst, a, b } = i.op
                        && dst == lazy
                        && dst == a
                        && dst != b
                    {
                        writeln!(s, "    WL_REQUIRE(wl_defer(cage,v{a},v{b},&deferred));").unwrap();
                        continue;
                    }
                    let (uses, defs) = op_use_def(i.op, f.meta.num_regs);
                    if uses.contains(lazy) {
                        if r.sites.contains_key(&i.pc) {
                            return None;
                        }
                        s.push_str("    WL_REQUIRE(!deferred);\n");
                    }
                    if defs.contains(lazy) {
                        s.push_str("    deferred=0;\n");
                    }
                }
                if let Some(text) = r.sites.get(&i.pc) {
                    writeln!(s, "    {text}").unwrap();
                    continue;
                }
            }
            if matches!(i.op, NewArray { .. }) {
                if let Some(chain) = &edges {
                    s.push_str(&chain.setup);
                }
                for (pc, (dst, expr)) in &invariant {
                    writeln!(s,"    uint64_t stable_{pc}; {{ uint64_t v{dst}; {expr} stable_{pc} = v{dst}; }}").unwrap();
                }
            }
            let text = if let Some((dst, slot)) = proofs.as_ref().and_then(|p| p.values.get(&i.pc))
            {
                format!("v{dst} = bindings[{slot}];")
            } else if let Some((dst, _)) = invariant.get(&i.pc) {
                format!("v{dst} = stable_{};", i.pc)
            } else if matches!(i.op, Call1 { .. }) {
                let prior = self.tracing;
                if let Some(group) = decision
                    .as_ref()
                    .filter(|g| (g.first..=g.end).contains(&idx))
                {
                    self.tracing = Some(group.blocked);
                }
                let code = self.guest(f, i, level);
                self.tracing = prior;
                code
            } else if let Some(op) =
                stack.and_then(|r| stack_op_with_checkpoint(i, r, self.journal))
            {
                op
            } else {
                scalar(i, level, self.header.is_some())?
            };
            if let Some(slot) = self.tracing {
                transition::write_guest(&mut s, text, i, f.meta.num_regs, self.view, slot);
            } else {
                writeln!(s, "    {text}").unwrap();
            }
            if let Some(g) = decision.as_ref().filter(|g| g.end == idx) {
                s.push_str(&g.after);
            }
        }
        s.push_str("    return 0;");
        Some(s)
    }
}

// @ref LLP 0037.000#60 — remember the *first* matching edge, not the value
// of a case operand. Distinct arms can have equal values or the same target.
struct EdgeChain {
    first: usize,
    end: usize,
    key: u8,
    tmp: u8,
    arms: Vec<(usize, usize)>,
    setup: String,
    code: String,
}

// @ref LLP 0037.000#232 — a short-lived capture can supply a case label.
// Only the closure slot is immutable. Read its contents on each attempt,
// and omit the scratch write only if it dies before the comparison.
fn captured_label(f: &FuncAnalysis, index: usize, src: u8, idx: u8, tmp: u8) -> Option<String> {
    let load = &f.insts[index];
    let (from, dst) = match load.op {
        GetByIdx { obj, dst, .. } => (obj, dst),
        LoadCell { cell, dst } => (cell, dst),
        _ => return None,
    };
    if src != from || dst != tmp || src == tmp || f.live_after[index].contains(src) {
        return None;
    }
    let pc = load.pc;
    let capture = upval(src, idx);
    let expr = scalar(load, 0, true)?;
    Some(format!(
        "    uint64_t stable_{pc}; {{ uint64_t v{src}, v{tmp}; {capture} {expr} stable_{pc}=v{tmp}; }}\n"
    ))
}

fn edge_chain(
    f: &FuncAnalysis,
    stack: u8,
    invariant: &std::collections::BTreeMap<usize, (u8, String)>,
    records: Option<&records::Records>,
    short_captures: bool,
) -> Option<EdgeChain> {
    // One bounded table per attempt. No calls, effects or backedge fuel
    // inside the chain, and no path can enter partway through a miss.
    // The declarations share the allocation's dominance proof.
    let alloc = f
        .insts
        .iter()
        .position(|i| matches!(i.op, NewArray { .. }))?;
    for (first, i) in f.insts.iter().enumerate().skip(alloc + 1) {
        let mut end = first;
        let mut arms = Vec::new();
        let mut setup = String::new();
        let mut operands = None;
        while let Some(op) = f.insts.get(end) {
            let short = matches!(op.op, GetUpval { .. });
            let index = end + usize::from(short);
            let Some([load, jump, ..]) = f.insts.get(index..) else {
                break;
            };
            let JStrictEq { a, b, target } = jump.op else {
                break;
            };
            if a == b
                || operands.is_some_and(|pair| pair != (a, b))
                || [a, b]
                    .iter()
                    .any(|&r| r == stack || records.is_some_and(|p| p.lazy == Some(r)))
                || target <= jump.pc
                || f.insts[end..=index + 1].iter().any(|x| {
                    (x.pc != i.pc && f.cfg_label_pcs.contains(&x.pc))
                        || records.is_some_and(|p| p.sites.contains_key(&x.pc))
                })
            {
                break;
            }
            if let GetUpval { dst: src, idx } = op.op {
                if !short_captures || records.is_some() || src == stack {
                    break;
                }
                let Some(init) = captured_label(f, index, src, idx, b) else {
                    break;
                };
                setup.push_str(&init);
            } else if invariant.get(&load.pc).map(|v| v.0) != Some(b) {
                break;
            }
            operands = Some((a, b));
            arms.push((load.pc, target));
            end = index + 2;
            if arms.len() == 32 {
                break;
            }
        }
        if arms.len() < 8 {
            continue;
        }
        let (key, tmp) = operands?;
        let mut code = format!(
            "    {{ uint32_t word = (uint32_t)v{key}; unsigned slot = (word >> 4) & 15;
        uint64_t edge = wl_edges[slot];
        if (WL_TAG(v{key}, PTAG_STRING) && (uint32_t)edge == word) switch (edge >> 32) {{\n"
        );
        for (j, (pc, target)) in arms.iter().enumerate() {
            writeln!(
                code,
                "        case {}: v{tmp} = stable_{pc}; goto wl_{target};",
                j + 1
            )
            .unwrap();
        }
        code.push_str("        }\n");
        for (j, (pc, target)) in arms.iter().enumerate() {
            writeln!(
                code,
                "        v{tmp} = stable_{pc};
        WL_REQUIRE(!WL_TAG(v{key}, PTAG_BIGINT) && !WL_TAG(v{tmp}, PTAG_BIGINT));
        if (wl_eq(vm, v{key}, v{tmp})) {{
            if (WL_TAG(v{key}, PTAG_STRING)) wl_edges[slot] = ((uint64_t){} << 32) | word;
            goto wl_{target};
        }}",
                j + 1
            )
            .unwrap();
        }
        code.push_str("    }\n");
        return Some(EdgeChain {
            first,
            end,
            key,
            tmp,
            arms,
            setup,
            code,
        });
    }
    None
}

fn stack_op(i: &Inst, stack: u8) -> Option<String> {
    stack_op_with_checkpoint(i, stack, false)
}

fn stack_op_with_checkpoint(i: &Inst, stack: u8, journal: bool) -> Option<String> {
    let push = |r: u8| {
        if journal {
            format!("WL_REQUIRE(wl_stage(v{r})); pending[n++]=v{r};")
        } else {
            format!("pending[n++] = v{r};")
        }
    };
    Some(match i.op {
        NewArray { dst, .. } if dst == stack => String::new(),
        ArrayPush { arr, val } if arr == stack => {
            format!("WL_REQUIRE(n < {MAX_WORK}); pending[n++] = v{val};")
        }
        GetLength { dst, obj } if obj == stack => format!("v{dst} = f64_to_u64((double)n);"),
        CallProp0 { dst, obj, .. } if obj == stack => {
            format!("WL_REQUIRE(n); v{dst} = pending[--n];")
        }
        GetById { dst, obj, atom, .. } if obj == stack => {
            format!("v{dst} = stack_{atom}_BID_ARRAY_PUSH;")
        }
        CallThis1 {
            dst,
            callee,
            this_r,
            a0,
        } if this_r == stack => format!(
            "WL_REQUIRE(n < {MAX_WORK} && wl_builtin(cage, v{callee}, BID_ARRAY_PUSH)); {} v{dst} = f64_to_u64((double)n);",
            push(a0)
        ),
        CallThis2 {
            dst,
            callee,
            this_r,
            a0,
            a1,
        } if this_r == stack => format!(
            "WL_REQUIRE(n + 2 <= {MAX_WORK} && wl_builtin(cage, v{callee}, BID_ARRAY_PUSH)); {} {} v{dst} = f64_to_u64((double)n);",
            push(a0),
            push(a1)
        ),
        _ => return None,
    })
}

// A replaced array method might have exposed the list before re-entry.
// All other reads must see a different receiver, even inside inlined guests.
fn scalar(i: &Inst, level: usize, segmented: bool) -> Option<String> {
    let code = scalar_code(i, level)?;
    if segmented
        && let GetByIdx { obj, .. }
        | GetByVal { obj, .. }
        | GetById { obj, .. }
        | CallProp1 { obj, .. }
        | GetLength { obj, .. } = i.op
    {
        return Some(format!("WL_REQUIRE(v{obj}!=last->avoid); {code}"));
    }
    Some(code)
}
fn scalar_code(i: &Inst, level: usize) -> Option<String> {
    let jump = |target| {
        if target <= i.pc {
            format!("{{ WL_REQUIRE(*left > 1u); --*left; goto wl_{target}; }}")
        } else {
            format!("goto wl_{target};")
        }
    };
    Some(match i.op {
        GetUpvals { dst, start, count } => (0..count).map(|d| upval(dst + d, start + d)).collect(),
        GetUpval { dst, idx } => upval(dst, idx),
        LoadCell { dst, cell } => format!(
            "{{ WL_REQUIRE(WL_TAG(v{cell}, PTAG_CELL)); const uint8_t *p = cage + (uint32_t)v{cell}; WL_REQUIRE(*p == CELL_UPVAL_CELL); v{dst} = unpack_sv(cage, rd_u32(p + OFF_UPVAL_VALUE)); }}"
        ),
        GetByIdx { dst, obj, idx } => {
            format!("WL_REQUIRE(wl_index(cage, v{obj}, {idx}u, &v{dst}));")
        }
        GetById { dst, obj, ic, atom } => {
            format!("WL_REQUIRE(wl_read(vm, last, v{obj}, {atom}u, &ics[{ic}], &v{dst}) == 1);")
        }
        GetGlobalById { dst, ic, .. } => format!("WL_REQUIRE(wl_global(vm, &ics[{ic}], &v{dst}));"),
        CallProp1 {
            dst,
            obj,
            atom,
            ic,
            a0,
        } => format!(
            "WL_REQUIRE(wl_predicate(vm, v{obj}, v{a0}, {atom}u, &ics[{ic}], &last->pred[{ic}%4], &v{dst}, left));"
        ),
        GetLength { dst, obj } => format!(
            "WL_REQUIRE(WL_TAG(v{obj},PTAG_STRING)||(WL_TAG(v{obj}, PTAG_OBJECT) && cage[(uint32_t)v{obj}] == CELL_ARRAY)); v{dst} = f64_to_u64((double)rd_u32(cage + (uint32_t)v{obj} + OFF_HDR_EXTRA));"
        ),
        GetByVal { dst, obj, key } => format!(
            "if ((v{key}&ETAG_MASK)==ETAG_SYMBOL){{WL_REQUIRE(ibex_aot_compact_get_by_val(vm,cage,v{obj},v{key},&v{dst})==1);}} else {{ double k = u64_to_f64(v{key}); WL_REQUIRE(v{key} < FIRST_TAG_BITS && k >= 0.0 && k < 4294967295.0 && (double)(uint32_t)k == k && wl_index(cage, v{obj}, (uint32_t)k, &v{dst})); }}"
        ),
        Jmp { target } | Jmp32 { target } => jump(target),
        JTrue { cond, target } => format!("if (inline_truthy(vm, cage, v{cond})) {}", jump(target)),
        JFalse { cond, target } => {
            format!("if (!inline_truthy(vm, cage, v{cond})) {}", jump(target))
        }
        StrictEq { dst, a, b } => format!(
            "WL_REQUIRE(!WL_TAG(v{a}, PTAG_BIGINT) && !WL_TAG(v{b}, PTAG_BIGINT)); v{dst}=wl_eq(vm,v{a},v{b})?ETAG_TRUE:ETAG_FALSE;"
        ),
        JStrictEq { a, b, target } | JStrictNeq { a, b, target } => {
            let not = if matches!(i.op, JStrictEq { .. }) {
                ""
            } else {
                "!"
            };
            format!(
                "WL_REQUIRE(!WL_TAG(v{a}, PTAG_BIGINT) && !WL_TAG(v{b}, PTAG_BIGINT)); if ({not}wl_eq(vm, v{a}, v{b})) {}",
                jump(target)
            )
        }
        JLessN { a, b, target } | JLeN { a, b, target } => {
            let op = if matches!(i.op, JLessN { .. }) {
                "<"
            } else {
                "<="
            };
            format!(
                "WL_REQUIRE(v{a} < FIRST_TAG_BITS && v{b} < FIRST_TAG_BITS); if (u64_to_f64(v{a}) {op} u64_to_f64(v{b})) {}",
                jump(target)
            )
        }
        JNullish { cond, target } => format!(
            "if (v{cond} == ETAG_UNDEFINED || v{cond} == ETAG_NULL) {}",
            jump(target)
        ),
        JTypeOf { src, tag, target } => format!(
            "if (inline_typeof_matches(vm, cage, v{src}, {tag}u)) {}",
            jump(target)
        ),
        AddI8N { dst, src, imm } => format!(
            "WL_REQUIRE(v{src} < FIRST_TAG_BITS); v{dst} = f64_to_u64(u64_to_f64(v{src}) + (double)({imm}));"
        ),
        RequireObject { src } => format!("WL_REQUIRE(WL_TAG(v{src}, PTAG_OBJECT));"),
        Mov { dst, src } => format!("v{dst} = v{src};"),
        LoadUndef(r) => format!("v{r} = ETAG_UNDEFINED;"),
        LoadZero(r) => format!("v{r} = 0;"),
        LoadFalse(r) => format!("v{r} = ETAG_FALSE;"),
        LoadTrue(r) => format!("v{r} = ETAG_TRUE;"),
        RetUndef if level == 0 => {
            "WL_REQUIRE(fuel!=remain); *out_ret=ETAG_UNDEFINED;return fuel - remain;".into()
        }
        Ret(r) if level == 0 => {
            format!("WL_REQUIRE(fuel!=remain); *out_ret=v{r}; return fuel-remain;")
        }
        LoadStr { dst, sid } => format!(
            "WL_REQUIRE(vm->mod_strings[{sid}]); v{dst}=PTAG_STRING | vm->mod_strings[{sid}];"
        ),
        Ge { dst, a, b } => format!(
            "WL_REQUIRE(v{a}<FIRST_TAG_BITS&&v{b}<FIRST_TAG_BITS); v{dst}=u64_to_f64(v{a})>=u64_to_f64(v{b})?ETAG_TRUE:ETAG_FALSE;"
        ),
        Sub { dst, a, b } => format!(
            "WL_REQUIRE(v{a}<FIRST_TAG_BITS&&v{b}<FIRST_TAG_BITS); v{dst}=f64_to_u64(u64_to_f64(v{a})-u64_to_f64(v{b}));"
        ),
        JStrictNeqI8 { a, imm, target } => format!(
            "WL_REQUIRE(v{a}<FIRST_TAG_BITS); if(u64_to_f64(v{a})!=(double)({imm})) {}",
            jump(target)
        ),
        IncDec { dst, old, delta } => format!(
            "WL_REQUIRE(v{old}<FIRST_TAG_BITS); v{dst}=f64_to_u64(u64_to_f64(v{old})+(double)({delta}));"
        ),
        JNotNullish { cond, target } => format!(
            "if(v{cond}!=ETAG_UNDEFINED&&v{cond}!=ETAG_NULL) {}",
            jump(target)
        ),
        RetUndef => "*ret = ETAG_UNDEFINED; return 1;".into(),
        Ret(r) if level > 0 => format!("*ret = v{r}; return 1;"),
        _ => "return 0;".into(),
    })
}

fn upval(dst: u8, index: u8) -> String {
    format!(
        "v{dst} = unpack_sv(cage, rd_u32(cage + (uint32_t)fn + OFF_CL_UPVALS + {index}u * 4u));\n"
    )
}

// @ref LLP 0037.000#61 — carry checked captures across calls during one pure attempt.
struct Bindings {
    setup: String,
    values: std::collections::BTreeMap<usize, (u8, usize)>,
}

fn binding_plan(f: &FuncAnalysis, base: usize, segmented: bool) -> Option<Bindings> {
    if !ordinary(f) || f.has_loops {
        return None;
    }
    let mut up = std::collections::BTreeMap::new();
    let mut prelude = true;
    let mut bindings = Bindings {
        setup: format!("    if (bindings[{base}] != fn) {{\n"),
        values: Default::default(),
    };
    for inst in &f.insts {
        if prelude {
            match inst.op {
                GetUpval { dst, idx } => {
                    up.insert(dst, idx);
                    continue;
                }
                GetUpvals { dst, start, count } => {
                    for d in 0..count {
                        up.insert(dst + d, start + d);
                    }
                    continue;
                }
                _ => prelude = false,
            }
        }
        // A value can be read only from a closure slot loaded by the straight-line
        // prelude and never overwritten on any path leading to this instruction.
        let load = match inst.op {
            LoadCell { cell, dst } => Some((cell, dst)),
            GetByIdx { obj, dst, .. } => Some((obj, dst)),
            IterNext { .. } => return None,
            _ => None,
        };
        if let Some((src, dst)) = load
            && let Some(&idx) = up.get(&src)
        {
            let slot = base + 1 + bindings.values.len();
            if slot >= 32 {
                return None;
            }
            let get = upval(src, idx);
            let read = scalar(inst, 1, segmented)?;
            let dest = if src == dst {
                String::new()
            } else {
                format!("uint64_t v{dst};")
            };
            writeln!(
                bindings.setup,
                "        {{ uint64_t v{src}; {dest} {get} {read} bindings[{slot}] = v{dst}; }}"
            )
            .unwrap();
            bindings.values.insert(inst.pc, (dst, slot));
        }
        let defs = op_use_def(inst.op, f.meta.num_regs).1;
        up.retain(|&r, _| !defs.contains(r));
    }
    writeln!(bindings.setup, "        bindings[{base}] = fn;\n    }}").unwrap();
    (!bindings.values.is_empty()).then_some(bindings)
}
