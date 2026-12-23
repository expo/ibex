//! @ref LLP 0037.000#86 — inlined guest frames with a precise continuation after visible writes.
//!
//! A fragment returns retry (0), a clean or committed result (1 or 2), or
//! a bytecode continuation (3 + pc). Only the outer fragment owns a recovery
//! window. A nested fragment may commit immediately before returning. Its
//! caller then inherits the obligation to resume instead of replaying.
use crate::{
    PreparedModule,
    analyze::{DecodedOp::*, FuncAnalysis, RegSet, Start},
    ascii_decode::byte_compare,
    emit::EmitCtx,
    fast_leaf::region::Site,
    pgo_feedback::PgoFeedback,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Default)]
pub(crate) struct Plan {
    pub(crate) tx: crate::transactions::Plan,
    roots: BTreeSet<u32>,
    order: Vec<u32>,
    edges: BTreeMap<(u32, usize), u32>,
}

fn eligible(f: &FuncAnalysis) -> bool {
    f.start == Start::Entry
        && f.meta.num_params <= 3
        && (4..=32).contains(&f.meta.num_regs)
        && f.insts.len() <= 96
        && f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            == 0
        && crate::emit::loop_fast::distinct_sites(f)
}

impl Plan {
    pub(crate) fn new(
        view: &ibex_bc::ModuleView,
        fs: &[Option<FuncAnalysis>],
        compiled: &BTreeSet<u32>,
        fb: Option<&PgoFeedback>,
        floor: u64,
        untrained: bool,
    ) -> Self {
        let mut plan = Self::default();
        let Some(fb) = fb else {
            if untrained {
                plan.tx = crate::transactions::Plan::leaves(view, fs, compiled);
            }
            return plan;
        };
        let hot = fb.hot_callees();
        let mut scans = BTreeSet::new();
        let mut writers = BTreeSet::new();
        let mut scalars = BTreeSet::new();
        for f in fs.iter().flatten().filter(|f| {
            compiled.contains(&f.fn_id)
                && eligible(f)
                && hot.get(&f.fn_id).is_some_and(|n| *n >= floor)
        }) {
            let id = f.fn_id;
            let mut writes = false;
            let mut calls = false;
            for i in &f.insts {
                writes |= matches!(i.op, PutById { .. });
                if let Some(&(kid, hits)) = fb.mono_calls.get(&(id, (i.pc + i.len - 1) as u32))
                    && hits >= floor
                    && compiled.contains(&kid)
                {
                    plan.edges.insert((id, i.pc), kid);
                    calls = true;
                }
            }
            if writes && calls && f.handlers.is_empty() && !f.has_loops {
                writers.insert(id);
            }
            if !writes && !calls {
                if f.has_loops && (0..f.insts.len()).any(|j| byte_compare(f, j).is_some()) {
                    scans.insert(id);
                } else if !f.has_loops && f.handlers.is_empty() && f.insts.len() <= 16 {
                    scalars.insert(id);
                }
            }
        }
        // Profitability seed: propagate a hot checked comparison through
        // two levels of callers that would otherwise need full frames.
        let mut children = scans;
        for _ in 0..2 {
            let mut parents = BTreeSet::new();
            for (&(caller, _), kid) in &plan.edges {
                if children.contains(kid)
                    && writers.contains(&caller)
                    && !plan.roots.contains(&caller)
                {
                    parents.insert(caller);
                }
            }
            if parents.is_empty() {
                break;
            }
            for (&(caller, _), kid) in &plan.edges {
                if parents.contains(&caller)
                    && (children.contains(kid) || scalars.contains(kid))
                    && !plan.order.contains(kid)
                {
                    plan.order.push(*kid);
                }
            }
            plan.order.extend(&parents);
            plan.roots.extend(&parents);
            children = parents;
        }
        plan.tx = crate::transactions::Plan::new(view, fs, compiled, fb, floor, &plan.order);
        plan
    }

    pub(crate) fn emit(&self, out: &mut String, m: &PreparedModule<'_>, p: &str) {
        if self.roots.is_empty() && !self.tx.has_code() {
            return;
        }
        out.push_str(include_str!("dense.c"));
        out.push_str(include_str!("virtual_frames.c"));
        self.tx.emit(out, m, p);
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
                    && kid == *target
                {
                    (*depth, *slots, true)
                } else {
                    continue;
                };
                depth = depth.max(d);
                slots = slots.max(n);
                calls.insert(
                    i.pc,
                    (kid, k.meta.num_params, pure, self.roots.contains(&kid)),
                );
            }
            let n = f.meta.num_regs;
            depth += 1;
            slots += usize::from(n);
            ready.insert(id, (depth, slots));
            writeln!(
                out,
                r#"
static inline __attribute__((unused)) uint32_t {p}_virtual_{id}(VmState *vm, CallFrame *fp,
    uint64_t closure, uint64_t self, uint64_t a0, uint64_t a1, uint64_t a2,
    uint32_t *left, uint64_t *result, uint64_t *window) {{
    uint8_t *cage = vm->cage_base;
    const FuncExecMeta *meta = &vm->funcs[{id}u];
    if (*left <= 1u || (closure & PTAG_MASK) != PTAG_OBJECT || !meta->code ||
        meta->aot_fn != {p}_fn_{id} || vm->gc_stress) return 0;
    if (window && (vm->frames_end - fp <= {depth} || vm->aot_depth + {depth} > IBEX_AOT_MAX_DEPTH ||
        vm->reg_stack_end - window < {slots})) return 0;
    const uint8_t *cl = cage + (uint32_t)closure;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_HDR_EXTRA) != {id}u ||
        rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return 0;
    const Pic4 *ic = meta->ics;
    unsigned committed = 0;
    uint64_t prior=ETAG_UNDEFINED; uint8_t *bytes=NULL; uint32_t extent=0;
    --*left;"#
            )
            .unwrap();
            for r in 0..n {
                let arg = if r < f.meta.num_params {
                    format!("a{r}")
                } else {
                    "ETAG_UNDEFINED".to_owned()
                };
                writeln!(out, "    uint64_t v{r} = {arg};").unwrap();
            }
            for (idx, i) in f.insts.iter().enumerate() {
                let pc = i.pc;
                if f.cfg_label_pcs.contains(&pc) {
                    writeln!(out, "V{pc}: ;").unwrap();
                }
                let retry = format!("goto X{pc};");
                let step = lower(f, idx, p, calls.get(&pc).copied(), &retry, false);
                writeln!(out, "    {{ {step} }}").unwrap();
                if step.contains(&retry) {
                    writeln!(out, "    goto N{pc};\nX{pc}: ;").unwrap();
                    if self.roots.contains(&id) {
                        let bridge =
                            matches!(i.op, Call3 { .. }) && self.edges.contains_key(&(id, pc));
                        let retry = if bridge { "!window" } else { "!committed" };
                        writeln!(
                            out,
                            "    if ({retry}) return 0;\n    {p}_fill_undef(window,0u,{n}u);"
                        )
                        .unwrap();
                        for r in f.live_in[idx].iter() {
                            writeln!(out, "    window[{r}] = v{r};").unwrap();
                        }
                        writeln!(out, "    return {}u;", pc + 3).unwrap();
                    } else {
                        out.push_str("    return 0;\n");
                    }
                    writeln!(out, "N{pc}: ;").unwrap();
                }
            }
            out.push_str("    __builtin_unreachable();\n}\n");
            if self.roots.contains(&id) {
                resume(out, f, p);
            }
        }
    }
}

pub(crate) fn lower(
    f: &FuncAnalysis,
    idx: usize,
    p: &str,
    child: Option<(u32, u16, bool, bool)>,
    fail: &str,
    tx: bool,
) -> String {
    let read = if tx { "tx_read" } else { "vf_read" };
    let inst = &f.insts[idx];
    let pc = inst.pc;
    let jump = |t: usize| {
        if t > pc {
            format!("goto V{t};")
        } else {
            format!("if (*left<=1u) {fail} --*left; goto V{t};")
        }
    };
    let nums = |a: u8, b: u8| format!("if (v{a}>=FIRST_TAG_BITS || v{b}>=FIRST_TAG_BITS) {fail}");
    let capture = |dst: u8, idx: u8| {
        format!(
            "if ((rd_u32(cl)>>16)<={}u) {fail} v{dst}=unpack_sv(cage,rd_u32(cl+OFF_CL_UPVALS+4u*{idx}u));",
            idx
        )
    };
    if let Some(b) = byte_compare(f, idx) {
        let crate::ascii_decode::ByteCompare {
            l,
            left,
            idx,
            addr,
            offset,
            r,
            right,
            limit,
            miss,
            done,
        } = b;
        let slow = format!(
            r#"        if (!{p}_ta_hoist_resolve(vm,cage,v{left},0,&a,&n,&k) || (k!=0 && k!=2) || end>n) {fail}
        if (!bytes || prior!=v{right}) {{
            if(!{p}_ta_hoist_resolve(vm,cage,v{right},0,&bytes,&extent,&k) || (k!=0 && k!=2)) {fail}
            prior=v{right};
        }}
"#
        );
        let resolve = if tx {
            format!(
                r#"
#ifdef IBEX_BORROW_BYTES
        if (!ib4_bytes(vm,cage,journal->loans,0,v{left},&a,&n) || end>n) {fail}
        if (!bytes || prior!=v{right}) {{
            if(!ib4_bytes(vm,cage,journal->loans,1,v{right},&bytes,&extent)) {fail}
            prior=v{right};
        }}
#else
{slow}
#endif
"#
            )
        } else {
            slow
        };
        return format!(
            r#"
        uint64_t max=f64_to_u64(2147483647.);
        if(v{idx}>max || v{offset}>max || v{limit}>max || v{idx}>=v{limit}) {fail}
        uint32_t first=u64_to_f64(v{idx}), base=u64_to_f64(v{offset}), end=u64_to_f64(v{limit});
        if(first!=u64_to_f64(v{idx}) || base!=u64_to_f64(v{offset}) || end!=u64_to_f64(v{limit}) ||
            *left<=end-first) {fail}
        uint8_t *a,*b; uint32_t n; uint16_t k;
{resolve}
        if (base+end>extent) {fail}
        b=bytes;
        uint32_t j=first;
        while (a[j]==b[base+j] && j+1u<end) ++j;
        int same=a[j]==b[base+j];
        v{l}=f64_to_u64((double)a[j]); v{addr}=f64_to_u64((double)(base+j));
        v{r}=f64_to_u64((double)b[base+j]); v{idx}=f64_to_u64((double)(j+same));
        *left-=j-first;
        if(same) goto V{done};
        goto V{miss};"#
        );
    }
    match inst.op {
        LoadThis(r) => format!("v{r}=self;"),
        LoadTrue(r) => format!("v{r}=ETAG_TRUE;"),
        LoadFalse(r) => format!("v{r}=ETAG_FALSE;"),
        LoadNull(r) => format!("v{r}=ETAG_NULL;"),
        LoadUndef(r) => format!("v{r}=ETAG_UNDEFINED;"),
        LoadZero(r) => format!("v{r}=0;"),
        LoadI8 { dst, imm } => format!("v{dst}=f64_to_u64((double)({imm}));"),
        Mov { dst, src } => format!("v{dst}=v{src};"),
        GetUpval { dst, idx } => capture(dst, idx),
        GetUpvals { dst, start, count } if u16::from(start) + u16::from(count) <= 256 => {
            if tx && idx + 1 < f.insts.len() {
                let live = f.live_in[idx + 1];
                let mut body = format!(
                    "if ((rd_u32(cl)>>16)<{}u) {fail}",
                    u16::from(start) + u16::from(count)
                );
                for i in 0..count {
                    if live.contains(dst + i) {
                        write!(
                            body,
                            " v{}=unpack_sv(cage,rd_u32(cl+OFF_CL_UPVALS+4u*{}u));",
                            dst + i,
                            start + i
                        )
                        .unwrap();
                    }
                }
                body
            } else {
                (0..count).map(|i| capture(dst + i, start + i)).collect()
            }
        }
        GetById { dst, obj, ic, atom } => {
            format!("uint64_t t; if(!{read}(vm,v{obj},ic+{ic},{atom}u,&t)) {fail} v{dst}=t;")
        }
        PutById { obj, val, ic, .. } if tx => {
            format!("if (!tx_store(journal,cage,v{obj},ic+{ic},v{val})) {fail}")
        }
        PutById { obj, val, ic, .. } => {
            let tail = matches!(f.insts.get(idx + 1).map(|i| i.op), Some(Ret(_) | RetUndef));
            let pre = if tail { "" } else { "!window || " };
            format!("if ({pre}!vf_store(cage,v{obj},ic+{ic},v{val})) {fail} committed=1;")
        }
        GetLength { dst, obj } => format!(
            "const uint8_t *s; uint32_t n; if(!vf_dense(vm,v{obj},&n,&s)) {fail} v{dst}=f64_to_u64((double)n);"
        ),
        GetByVal { dst, obj, key } => {
            format!("uint64_t t; if(!vf_index(vm,v{obj},v{key},&t)) {fail} v{dst}=t;")
        }
        CallBuiltin {
            dst,
            bid: 408,
            base,
            argc: 1,
        } => format!(
            "const uint8_t *s; uint32_t n; if(vm->fast_array_valid_epoch!=vm->proto_epoch || !vf_dense(vm,v{base},&n,&s)) {fail} v{dst}=ETAG_TRUE;"
        ),
        AddI8N { dst, src, imm } => format!(
            "if (v{src}>=FIRST_TAG_BITS) {fail} v{dst}=f64_to_u64(u64_to_f64(v{src})+({imm}));"
        ),
        Add { dst, a, b } | AddN { dst, a, b } => format!(
            "{} v{dst}=f64_to_u64(u64_to_f64(v{a})+u64_to_f64(v{b}));",
            nums(a, b)
        ),
        IncDec { dst, old, delta: 1 } => {
            format!("if (v{old}>=FIRST_TAG_BITS) {fail} v{dst}=f64_to_u64(u64_to_f64(v{old})+1.);")
        }
        Gt { dst, a, b } | Le { dst, a, b } => {
            let op = if matches!(inst.op, Gt { .. }) {
                ">"
            } else {
                "<="
            };
            format!(
                "{} v{dst}=u64_to_f64(v{a}){op}u64_to_f64(v{b})?ETAG_TRUE:ETAG_FALSE;",
                nums(a, b)
            )
        }
        Jmp { target } | Jmp32 { target } => jump(target),
        JTrue { cond, target } | JFalse { cond, target } => {
            let boolean = if matches!(inst.op, JTrue { .. }) {
                "ETAG_TRUE"
            } else {
                "ETAG_FALSE"
            };
            format!(
                "if (v{cond}!=ETAG_TRUE && v{cond}!=ETAG_FALSE) {fail} if(v{cond}=={boolean}){{ {} }}",
                jump(target)
            )
        }
        JNullish { cond, target } => format!(
            "if (v{cond}==ETAG_UNDEFINED || v{cond}==ETAG_NULL){{ {} }}",
            jump(target)
        ),
        JLess { a, b, target } | JLessN { a, b, target } | JLeN { a, b, target } => {
            let op = if matches!(inst.op, JLeN { .. }) {
                "<="
            } else {
                "<"
            };
            format!(
                "{} if(u64_to_f64(v{a}){op}u64_to_f64(v{b})){{ {} }}",
                nums(a, b),
                jump(target)
            )
        }
        JTypeOf { src, tag, target } => format!(
            "if(inline_typeof_matches(vm,cage,v{src},{tag}u)){{ {} }}",
            jump(target)
        ),
        Ret(r) => format!("*result=v{r}; return 1u+committed;"),
        RetUndef => "*result=ETAG_UNDEFINED; return 1u+committed;".to_string(),
        _ => {
            let Some((kid, arity, pure, can_commit)) = child else {
                return fail.to_owned();
            };
            let (dst, cv, tv, args, pre) = match inst.op {
                Call { dst, base, argc } if argc <= 3 && u16::from(argc) == arity => (
                    dst,
                    format!("v{base}"),
                    format!("v{}", base + 1),
                    (0..argc).map(|i| base + 2 + i).collect::<Vec<_>>(),
                    String::new(),
                ),
                CallProp0 { dst, obj, atom, ic } if arity == 0 => (
                    dst,
                    "method".into(),
                    format!("v{obj}"),
                    vec![],
                    format!(
                        "uint64_t method; if(!{read}(vm,v{obj},ic+{ic},{atom}u,&method)) {fail}"
                    ),
                ),
                CallProp2 {
                    dst,
                    obj,
                    atom,
                    ic,
                    a0,
                    a1,
                } if tx && arity == 2 => (
                    dst,
                    "method".into(),
                    format!("v{obj}"),
                    vec![a0, a1],
                    format!(
                        "uint64_t method; if(!{read}(vm,v{obj},ic+{ic},{atom}u,&method)) {fail}"
                    ),
                ),
                Call3 {
                    dst,
                    callee,
                    a0,
                    a1,
                    a2,
                } if arity == 3 => (
                    dst,
                    format!("v{callee}"),
                    "ETAG_UNDEFINED".into(),
                    vec![a0, a1, a2],
                    String::new(),
                ),
                _ => return fail.to_owned(),
            };
            let args = (0..3)
                .map(|i| {
                    args.get(i)
                        .map_or_else(|| "ETAG_UNDEFINED".into(), |a| format!("v{a}"))
                })
                .collect::<Vec<_>>()
                .join(",");
            let invoke = if pure {
                format!("{p}_region_{kid}(vm,cage,{cv},{tv},{args},&remaining,&value)")
            } else {
                if tx {
                    format!("{p}_tx_{kid}(vm,fp,{cv},{tv},{args},&remaining,&value,journal)")
                } else {
                    format!("{p}_virtual_{kid}(vm,fp,{cv},{tv},{args},&remaining,&value,NULL)")
                }
            };
            let reserve = if can_commit {
                format!("if(!window) {fail}")
            } else {
                String::new()
            };
            format!(
                "{reserve} {pre} uint32_t remaining=*left; uint64_t value; unsigned s={invoke}; if(!s) {fail} committed|=(s==2); *left=remaining; v{dst}=value;"
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn begin(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    index: usize,
    kid: u32,
    dst: u8,
    receiver: &str,
    args: &[u8],
    live: RegSet,
) {
    if !ctx.virtuals.is_some_and(|v| v.roots.contains(&kid)) || ctx.frame_backed {
        return;
    }
    let meta = ctx.view.function_meta(kid).unwrap();
    if args.len() != usize::from(meta.num_params) {
        return;
    }
    let argc = args.len();
    let params = (0..3)
        .map(|i| {
            args.get(i)
                .map_or_else(|| "ETAG_UNDEFINED".into(), |r| format!("r{r}"))
        })
        .collect::<Vec<_>>()
        .join(",");
    let p = ctx.prefix;
    let n = meta.num_regs;
    let call = &ctx.fa.insts[index];
    let pc = call.pc;
    let len = call.len;
    let post = pc + len;
    writeln!(
        out,
        r#"if (_cfid=={kid}u) {{
        uint64_t *window=fp->regs+fp->num_regs;
        uint32_t left=budget;
        uint64_t value;
        unsigned status={p}_virtual_{kid}(vm,fp,_cv,{receiver},{params},&left,&value,window);
        if (status) {{
            budget=left;
            if (__builtin_expect(status>=3u,0)) {{
                CallFrame *next=fp+1;
                next->regs=window; next->closure=_cv; next->this_val={receiver};
                next->fn_id={kid}u; next->num_regs={n}u; next->mod_id=vm->cur_module_id;
                next->saved_ip=fm->code+{post}u; next->saved_regs=fp->regs; next->saved_ics=fm->ics;
                next->dst_reg={dst}u; next->call_len={len}u; next->argc={argc}u;"#
    )
    .unwrap();
    ctx.spill(out, live, pc);
    writeln!(
        out,
        r#"vm->fp=next; vm->cur_ip=vm->funcs[{kid}u].code+(status-3u);
                vm->aot_depth++;
                int32_t st={p}_publish_{kid}(vm,next,status-3u,&value);
                vm->aot_depth--;
                if (st==DISPATCH_BUDGET) return DISPATCH_BUDGET;
                budget=vm->fuel_budget_left; vm->fp=fp;
                if (st!=DISPATCH_OK) AOT_EXIT(st,{pc}u);"#
    )
    .unwrap();
    ctx.reload(out, live);
    writeln!(out, "}} r{dst}=value; _called=1; }} }} if (!_called)").unwrap();
}

// A published call is also a re-entry point. The VM owns the complete
// register window during re-entrancy. Reload even unmodified operands,
// since the collector may have moved them. No descriptor crosses this edge.
fn resume(out: &mut String, f: &FuncAnalysis, p: &str) {
    let id = f.fn_id;
    writeln!(
        out,
        r#"static __attribute__((unused)) int32_t {p}_publish_{id}(VmState *vm,
    CallFrame *fp, uint32_t pc, uint64_t *result) {{
    uint64_t *window=fp->regs;
    switch(pc) {{"#
    )
    .unwrap();
    for (idx, inst) in f.insts.iter().enumerate() {
        let Call3 {
            dst,
            callee,
            a0,
            a1,
            a2,
        } = inst.op
        else {
            continue;
        };
        let pc = inst.pc;
        let site = crate::emit::call_site(pc, inst.len, dst, 3);
        writeln!(out,r#"case {pc}u: {{
        uint64_t args[]={{window[{a0}],window[{a1}],window[{a2}]}}, value;
        int32_t st=ibex_aot_compact_call_noleaf(vm,fp,window[{callee}],ETAG_UNDEFINED,args,{site},&value);
        if(st!=DISPATCH_OK) return st;
        window[{dst}]=value;
        uint8_t *cage=vm->cage_base;
        const Pic4 *ic=vm->funcs[{id}u].ics;
        unsigned committed=1;"#).unwrap();
        for r in 0..f.meta.num_regs {
            writeln!(out, "        uint64_t v{r}=window[{r}];").unwrap();
        }
        for (j, i) in f.insts.iter().enumerate().skip(idx + 1) {
            let post = i.pc;
            match i.op {
                Ret(r) => {
                    writeln!(out, "        *result=v{r}; return DISPATCH_OK;").unwrap();
                    break;
                }
                RetUndef => {
                    out.push_str("        *result=ETAG_UNDEFINED; return DISPATCH_OK;\n");
                    break;
                }
                _ => {}
            }
            let mut cold = String::new();
            for r in f.live_in[j].iter() {
                write!(cold, "window[{r}]=v{r}; ").unwrap();
            }
            write!(cold,"vm->fp=fp; vm->cur_ip=vm->funcs[{id}u].code+{post}u; return ibex_aot_finish_interpreted(vm,result);").unwrap();
            if !matches!(
                i.op,
                GetById { .. }
                    | PutById { .. }
                    | Mov { .. }
                    | Add { .. }
                    | AddN { .. }
                    | IncDec { .. }
                    | LoadZero(_)
                    | LoadUndef(_)
                    | LoadI8 { .. }
            ) {
                writeln!(out, "        {cold}").unwrap();
                break;
            }
            let step = lower(f, j, p, None, &format!("{{ {cold} }}"), false);
            writeln!(out, "        {{ {step} }}").unwrap();
        }
        out.push_str("        __builtin_unreachable();\n    }\n");
    }
    out.push_str("    default: return ibex_aot_finish_interpreted(vm,result);\n    }\n}\n");
}
