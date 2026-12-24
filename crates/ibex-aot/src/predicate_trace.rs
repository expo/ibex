//! @ref LLP 0037.000#112 — specialize a complete side-effect-free branch across nested calls.
//! Verify a single falsy path across short predicates and live getters.
//! Only speculation on ordinary data, checked builtins and pure guest calls.
//! A rejected instruction, branch, binding or budget restarts from the entry.
use crate::PreparedModule;
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use crate::program::Predictions;
use std::{collections::BTreeMap, fmt::Write};
mod rank;
mod recursive;

// @ref LLP 0037.000#326 — the guest and its prebuilt VM must agree on the weak cache.
// Android defines __linux__ too. Apple's default lives in dispatch_cell_layout.h.
const RELATIVE_ABI: &str = "\
#if !defined(IBEX_JIT) && ((defined(__linux__) && !defined(__ANDROID__) && defined(__x86_64__)) || (defined(__ANDROID__) && defined(__aarch64__)))\n\
#define IBEX_AOT_RELATIVE 1\n\
#endif\n";

pub(crate) fn emit_relative_abi(out: &mut String) {
    if std::env::var("IBEX_AOT_IBEX4_RELATIVE").as_deref() == Ok("1") {
        out.push_str(RELATIVE_ABI);
    }
}

fn ordinary(f: &FuncAnalysis) -> bool {
    f.start == Start::Entry
        && f.handlers.is_empty()
        && f.meta.num_regs <= 64
        && f.meta.flags
            & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR
                | ibex_bc::FUNC_FLAG_NO_PROTOTYPE
                | ibex_bc::FUNC_FLAG_HAS_SPEC_LENGTH)
            == 0
        && crate::emit::loop_fast::distinct_sites(f)
}
type Value = usize;
const CLOSURE: Value = 0;
const ARG: Value = 1;
const UNDEF: Value = 2;
const FALSE: Value = 3;
const TRUE: Value = 4;

#[derive(Clone, Copy, Debug)]
struct Site {
    owner: u32,
    atom: u16,
    ic: u8,
}
#[derive(Clone, Copy, Debug)]
enum Op {
    Input,
    Capture(Value, u8),
    Cell(Value),
    First(Value),
    Read(Value, Site),
    Replay(Value),
    Global(Site),
    RequireObject(Value),
    NotNullish(Value),
    DifferentObject(Value, Value),
    Falsy(Value),
    Guard(Value, u32),
    Method(Value, Site),
    Builtin(Value, Value, Value),
}
struct Trace {
    ops: Vec<Op>,
    fields: BTreeMap<(Value, u16), Value>,
    reused: usize,
    calls: usize,
    depth: usize,
}
impl Trace {
    fn put(&mut self, op: Op) -> Value {
        let v = self.ops.len();
        self.ops.push(op);
        v
    }
    fn call(
        &mut self,
        m: &PreparedModule<'_>,
        predictions: Predictions<'_>,
        f: &FuncAnalysis,
        level: usize,
        function: Value,
        args: &[Value],
    ) -> Option<Value> {
        if level > 5
            || self.calls > 10
            || !ordinary(f)
            || f.insts.len() > 96
            || usize::from(f.meta.num_params) != args.len()
        {
            return None;
        }
        // An over-arity call can populate registers above the declared
        // parameters. Do not assume their initial contents, even on root entry.
        if f.live_in
            .first()?
            .iter()
            .any(|r| u16::from(r) >= f.meta.num_params)
        {
            return None;
        }
        self.depth = self.depth.max(level);
        let mut r = [UNDEF; 256];
        r[..args.len()].copy_from_slice(args);
        let mut at = 0usize;
        let owner = f.fn_id;
        let site = |atom, ic| Site { owner, atom, ic };
        let branch = |target| f.pc_to_idx.get(&target).copied();
        while self.ops.len() < 100 {
            let i = f.insts.get(at)?;
            at += 1;
            let mut jump = None;
            match i.op {
                GetUpval { dst, idx } => r[dst as usize] = self.put(Op::Capture(function, idx)),
                GetUpvals { dst, start, count } => {
                    for j in 0..count {
                        r[dst.checked_add(j)? as usize] =
                            self.put(Op::Capture(function, start.checked_add(j)?))
                    }
                }
                LoadCell { dst, cell } => r[dst as usize] = self.put(Op::Cell(r[cell as usize])),
                Mov { dst, src } => r[dst as usize] = r[src as usize],
                GetByIdx { dst, obj, idx: 0 } => {
                    r[dst as usize] = self.put(Op::First(r[obj as usize]))
                }
                GetGlobalById { dst, atom, ic } => {
                    r[dst as usize] = self.put(Op::Global(site(atom, ic)))
                }
                GetById { dst, obj, atom, ic } => {
                    let src = r[obj as usize];
                    r[dst as usize] = if let Some(&prior) = self.fields.get(&(src, atom)) {
                        if src == ARG {
                            // A getter can consume guest fuel even if its value is reused.
                            self.reused += 1;
                            self.put(Op::Replay(prior));
                        }
                        prior
                    } else {
                        let val = self.put(Op::Read(src, site(atom, ic)));
                        self.fields.insert((src, atom), val);
                        val
                    }
                }
                RequireObject { src } => {
                    self.put(Op::RequireObject(r[src as usize]));
                }
                // @ref LLP 0037.000#222 — object identity can decide
                // strict inequality without coercion, allocation or a call.
                JStrictNeq { a, b, target } => {
                    self.put(Op::DifferentObject(r[a as usize], r[b as usize]));
                    jump = Some(target);
                }
                JNullish { cond, .. } => {
                    self.put(Op::NotNullish(r[cond as usize]));
                }
                JNotNullish { cond, target } => {
                    self.put(Op::NotNullish(r[cond as usize]));
                    jump = Some(target);
                }
                JTrue { cond, .. } => {
                    self.put(Op::Falsy(r[cond as usize]));
                }
                JFalse { cond, target } => {
                    self.put(Op::Falsy(r[cond as usize]));
                    jump = Some(target);
                }
                Jmp { target } | Jmp32 { target } => jump = Some(target),
                LoadFalse(dst) => r[dst as usize] = FALSE,
                LoadTrue(dst) => r[dst as usize] = TRUE,
                LoadUndef(dst) => r[dst as usize] = UNDEF,
                Call1 { dst, callee, a0 }
                | Call2 {
                    dst, callee, a0, ..
                } => {
                    let id = predictions.single(f, i)?;
                    if !m.compiled_fns.contains(&id) {
                        return None;
                    }
                    let child = m.analyses.get(id as usize)?.as_ref()?;
                    let mut av = vec![r[a0 as usize]];
                    if let Call2 { a1, .. } = i.op {
                        av.push(r[a1 as usize]);
                    }
                    // Absent formal parameters read undefined. No admitted
                    // instruction can observe additional arguments or arity.
                    av.resize(child.meta.num_params as usize, UNDEF);
                    let target = r[callee as usize];
                    self.put(Op::Guard(target, id));
                    self.calls += 1;
                    r[dst as usize] = self.call(m, predictions, child, level + 1, target, &av)?;
                }
                CallThis1 {
                    dst,
                    callee,
                    this_r,
                    a0,
                } => {
                    r[dst as usize] = self.put(Op::Builtin(
                        r[callee as usize],
                        r[this_r as usize],
                        r[a0 as usize],
                    ));
                }
                CallProp1 {
                    dst,
                    obj,
                    atom,
                    ic,
                    a0,
                } => {
                    let recv = r[obj as usize];
                    let target = self.put(Op::Method(recv, site(atom, ic)));
                    r[dst as usize] = self.put(Op::Builtin(target, recv, r[a0 as usize]));
                }
                Ret(r0) => return Some(r[r0 as usize]),
                RetUndef => return Some(UNDEF),
                _ => return None,
            }
            if let Some(t) = jump {
                if t <= i.pc {
                    return None;
                }
                at = branch(t)?;
            }
        }
        None
    }
}

impl Site {
    fn ic(self) -> String {
        format!("&vm->funcs[{}].ics[{}]", self.owner, self.ic)
    }
}
impl Trace {
    fn code(&self, prefix: &str, rank_name: Option<&str>) -> String {
        self.ops
            .iter()
            .enumerate()
            .map(|(dst, &op)| self.one(prefix, rank_name, dst, op))
            .collect()
    }
    fn one(&self, prefix: &str, rank_name: Option<&str>, dst: Value, op: Op) -> String {
        let mut s = String::new();
        {
            let val = match op {
                Op::Input => return String::new(),
                Op::Capture(f, i) => format!("uint64_t v{dst}=tr_up(cage,v{f},{i});"),
                Op::Cell(c) => format!("uint64_t v{dst}; TR(tr_cell(cage,v{c},&v{dst}));"),
                Op::First(a) => format!("uint64_t v{dst}; TR(tr_first(cage,v{a},&v{dst}));"),
                Op::Global(site) => format!(
                    "uint64_t v{dst}; TR(inline_pic_get_own_props(cage,vm->global_obj,{},&v{dst}));",
                    site.ic()
                ),
                Op::Method(obj, site) => format!(
                    "uint64_t v{dst}; TR(aot_get_callee(vm,cage,v{obj},{},{},&v{dst}));",
                    site.atom,
                    site.ic()
                ),
                Op::Replay(v) => format!("TR(left>paid{v});left-=paid{v};"),
                Op::Read(obj, site) => {
                    let get = format!(
                        "ibex_aot_compact_get_by_id(vm,cage,v{obj},{},{},&v{dst})",
                        site.atom,
                        site.ic()
                    );
                    if obj == ARG {
                        let rank = rank_name.map_or_else(
                            || "return 0;".to_owned(),
                            |name| format!("v{dst}=getter;TR({name}(vm,fp,v{obj},&left,&v{dst}));"),
                        );
                        format!(
                            "uint32_t paid{dst}=left;uint64_t v{dst}; {{int kind={get}; if(kind!=1){{TR(kind==2); uint64_t getter=v{dst}; if(!tr_relative(vm,fp,v{obj},&left,&v{dst})){{{rank}}} }} }}paid{dst}-=left;"
                        )
                    } else {
                        format!("uint64_t v{dst}; TR({get}==1);")
                    }
                }
                Op::RequireObject(v) => format!("TR((v{v}&PTAG_MASK)==PTAG_OBJECT);"),
                Op::DifferentObject(a, b) => {
                    format!("TR((v{a}&PTAG_MASK)==PTAG_OBJECT && v{a}!=v{b});")
                }
                Op::NotNullish(v) => format!("TR(v{v}!=ETAG_NULL && v{v}!=ETAG_UNDEFINED);"),
                Op::Falsy(v) => format!("TR(!inline_truthy(vm,cage,v{v}));"),
                Op::Guard(v, id) => format!("TR(tr_cl(vm,v{v},{id},{prefix}_fn_{id}));"),
                Op::Builtin(target, recv, arg) => format!(
                    "uint64_t v{dst};TR(tr_predicate(vm,v{target},v{recv},v{arg},&v{dst}));"
                ),
            };
            writeln!(s, "    {val}").unwrap();
        }
        s
    }
}

// @ref LLP 0037.000#244 — require a unique proposal at each guest
// call, then verify the live chain before committing any of its work.
fn targets<'a>(ctx: &'a EmitCtx<'_>, m: &'a PreparedModule<'_>) -> Option<Predictions<'a>> {
    if let Some(predictions) = ctx.feedback {
        return (!ctx.large_unselected).then_some(Predictions::Observed(predictions));
    }
    let paths = m.paths.as_ref()?;
    (cfg!(feature = "linked-regions")
        && paths.static_loops
        && std::env::var("IBEX_AOT_IBEX4_PREDICATES").as_deref() == Ok("static"))
    .then_some(Predictions::Static(&paths.graph))
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    m: Option<&PreparedModule<'_>>,
) -> Option<()> {
    let f = ctx.fa;
    recursive::emit(out, helpers, ctx, m);
    if ctx.frame_backed
        || !ordinary(f)
        || f.meta.num_params != 1
        || f.has_loops
        || !f.needs_budget
        || f.insts.len() > 32
    {
        return None;
    }
    let m = m?;
    let predictions = targets(ctx, m)?;
    if f.insts
        .iter()
        .filter(|i| matches!(i.op, Call1 { .. }) && predictions.single(f, i).is_some())
        .count()
        < 2
    {
        return None;
    }
    let mut trace = Trace {
        ops: vec![Op::Input; 5],
        fields: BTreeMap::new(),
        reused: 0,
        calls: 0,
        depth: 0,
    };
    let ret = trace.call(m, predictions, f, 0, CLOSURE, &[ARG])?;
    if trace.calls < 3 || trace.reused == 0 {
        return None;
    }
    let id = f.fn_id;
    let calls = trace.calls;
    let prefix = ctx.prefix;
    let rank_name = rank::choose(m, predictions).map(|rank| {
        if !helpers.contains("#define IBEX_SEARCH") {
            helpers.push_str(include_str!("literal/search.c"));
        }
        if !helpers.contains("#define IBEX_READONLY_TRACE") {
            helpers.push_str(include_str!("predicate_trace/guards.c"));
        }
        helpers.push_str(&rank.emit(prefix, id));
        format!("rank_{id}")
    });
    if !helpers.contains("#define IBEX_READONLY_TRACE") {
        helpers.push_str(include_str!("predicate_trace/guards.c"));
    }
    let body = trace.code(prefix, rank_name.as_deref());
    let depth = trace.depth + 3;
    // Verified frames use at most 256 registers. The deepest read may
    // enter a getter, an intermediate method and its private search.
    // The relative getter also needs three frames. Its selector returns
    // before the selected callee reuses that same register window.
    let slots = depth * 256;
    writeln!(helpers,r#"
static __attribute__((noinline)) uint32_t predicate_{id}(VmState *vm,CallFrame*fp,uint32_t fuel,uint64_t v1,uint64_t*out){{
    TR(fuel>{calls}u && !vm->gc_stress && vm->aot_depth+{depth}u<=IBEX_AOT_MAX_DEPTH &&
       vm->frames_end-fp>{depth} && vm->reg_stack_end-(fp->regs+fp->num_regs)>={slots});
    uint32_t left=fuel-{calls}u;
    uint8_t *cage=vm->cage_base;
    uint64_t v0=fp->closure,v2=ETAG_UNDEFINED,v3=ETAG_FALSE,v4=ETAG_TRUE;
{body}
    *out=v{ret};return fuel-left;
}}
"#).unwrap();
    writeln!(out,"    {{uint32_t spent=predicate_{id}(vm,fp,budget,r0,out_ret);if(spent){{budget-=spent;SAVE_BUDGET();return DISPATCH_OK;}}}}").unwrap();
    Some(())
}

#[test]
#[ignore = "requires Clang with cross-target preprocessing"]
fn relative_cache_matches_guest_target() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    for (target, optional, default) in [
        ("aarch64-linux-android26", true, false),
        ("x86_64-linux-android26", false, false),
        ("armv7a-linux-androideabi26", false, false),
        ("x86_64-unknown-linux-gnu", true, false),
        ("aarch64-unknown-linux-gnu", false, false),
        ("arm64-apple-ios16", false, true),
        ("arm64-apple-macos13", false, true),
        ("x86_64-apple-macos13", false, false),
    ] {
        for (request, jit) in [(false, false), (true, false), (true, true), (false, true)] {
            let mut clang = Command::new("clang")
                .args([
                    "-target",
                    target,
                    "-ffreestanding",
                    "-E",
                    "-dM",
                    "-x",
                    "c",
                    "-",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = clang.stdin.take().unwrap();
            if jit {
                writeln!(input, "#define IBEX_JIT 1").unwrap();
            }
            if request {
                input.write_all(RELATIVE_ABI.as_bytes()).unwrap();
            }
            input
                .write_all(crate::DISPATCH_CELL_LAYOUT_H.as_bytes())
                .unwrap();
            drop(input);
            let output = clang.wait_with_output().unwrap();
            assert!(output.status.success(), "{target}");
            let macros = String::from_utf8(output.stdout).unwrap();
            let enabled = macros.lines().any(|l| l == "#define IBEX_RELATIVE_PROOF 1");
            assert_eq!(
                enabled,
                !jit && (default || request && optional),
                "{target}, request={request}, jit={jit}"
            );
        }
    }
}
