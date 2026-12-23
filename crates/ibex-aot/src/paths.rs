//! @ref LLP 0037.000.000#4 — lower the same checked SSA graph through
//! Clang. Keep child registers in C locals until a guard needs bytecode.
//! The original call still handles misses before child entry.
use crate::PgoFeedback;
use crate::analyze::{DecodedOp as Op, Inst, RegSet, Start};
use crate::emit::EmitCtx;
use crate::program::flow::{Checkpoint, Flow, FrameState, Phase};
use crate::program::{CallSite, Edge, Program};
use ibex_bc::ModuleView;
use std::collections::BTreeSet;
use std::fmt::Write;

mod access;
pub(crate) mod classes;
mod forward;
pub(crate) mod indexed;
mod layout;
mod leaves;
mod loops;
mod lower;
pub(crate) mod methods;
mod numeric;
mod invariant;
pub(crate) mod ops;
mod pinned;
mod private;
mod restart;
mod roles;
mod rows;
mod setters;
mod siblings;
mod sites;
mod small;
mod trials;
mod values;

// @ref LLP 0037.000#113 — share method guards with iterator continuations.
pub(crate) fn map_methods(helpers: &mut String) {
    helpers.push_str("\n#ifndef IB4_MAP_METHODS\n#define IB4_MAP_METHODS\n");
    helpers.push_str(include_str!("../../ibex-vm/src/dispatch_map_lookup.h"));
    helpers.push_str(
        &include_str!("../../ibex-vm/src/dispatch_map_method.h")
            .replace("#include \"dispatch_map_lookup.h\"", ""),
    );
    helpers.push_str("\n#endif\n");
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Level {
    Calls,
    Bound,
    Derived,
    Split,
    Pinned,
    Live,
    Guarded,
    Grouped,
    Integers,
    Carry,
    Headers,
    Extent,
    Disjoint,
    #[cfg(feature = "linked-regions")]
    Shared,
    #[cfg(feature = "linked-regions")]
    Steps,
    #[cfg(feature = "linked-regions")]
    Turns,
    Frequent,
    Owners,
    Borrows,
    Getters,
    Fixed,
    Filter,
    Slices,
    Scalars,
    Overflow,
    Elements,
    Separated,
    Dense,
    Index,
    Stores,
    Stamp,
    Primitives,
    Change,
    Restart,
}

#[derive(Clone, Copy)]
enum Variant {
    Portable,
    Sites { slots: bool },
    Loop { level: Level, verify: bool },
}

fn variant() -> Option<Variant> {
    use Level::*;
    let mode = std::env::var("IBEX_AOT_IBEX4").ok()?;
    let (level, verify) = match mode.as_str() {
        "portable" => return Some(Variant::Portable),
        "slots" | "sites" => {
            return Some(Variant::Sites {
                slots: mode == "slots",
            });
        }
        "loops" => (Calls, false),
        "bound" | "recheck" => (Bound, mode == "recheck"),
        "derived" | "audit" => (Derived, mode == "audit"),
        "split" | "inspect" => (Split, mode == "inspect"),
        "pinned" | "witness" => (Pinned, mode == "witness"),
        "live" | "validate" => (Live, mode == "validate"),
        "guarded" | "attest" => (Guarded, mode == "attest"),
        "grouped" | "trace-groups" => (Grouped, mode == "trace-groups"),
        "integers" | "check-integers" => (Integers, mode == "check-integers"),
        "carry" | "check-carry" => (Carry, mode == "check-carry"),
        "headers" | "check-headers" => (Headers, mode == "check-headers"),
        "extent" | "check-extent" => (Extent, mode == "check-extent"),
        "disjoint" | "check-disjoint" => (Disjoint, mode == "check-disjoint"),
        #[cfg(feature = "linked-regions")]
        "shared" | "check-shared" => (Shared, mode == "check-shared"),
        #[cfg(feature = "linked-regions")]
        "steps" | "check-steps" => (Steps, mode == "check-steps"),
        #[cfg(feature = "linked-regions")]
        "turns" | "check-turns" => (Turns, mode == "check-turns"),
        "frequent" | "check-frequent" => (Frequent, mode == "check-frequent"),
        "owners" | "check-owners" => (Owners, mode == "check-owners"),
        "borrows" | "check-borrows" => (Borrows, mode == "check-borrows"),
        "getters" | "check-getters" => (Getters, mode == "check-getters"),
        "fixed" | "check-fixed" => (Fixed, mode == "check-fixed"),
        "filter" | "check-filter" => (Filter, mode == "check-filter"),
        "slices" | "check-slices" => (Slices, mode == "check-slices"),
        "scalars" | "check-scalars" => (Scalars, mode == "check-scalars"),
        "overflow" | "check-overflow" => (Overflow, mode == "check-overflow"),
        "elements" | "check-elements" => (Elements, mode == "check-elements"),
        "separated" | "check-separated" => (Separated, mode == "check-separated"),
        "dense" | "check-dense" => (Dense, mode == "check-dense"),
        "index" | "check-index" => (Index, mode == "check-index"),
        "stores" | "check-stores" => (Stores, mode == "check-stores"),
        "stamp" | "check-stamp" => (Stamp, mode == "check-stamp"),
        "primitives" | "check-primitives" => (Primitives, mode == "check-primitives"),
        "restart" | "check-restart" => (Restart, mode == "check-restart"),
        "change" | "check-change" => (Change, mode == "check-change"),
        _ => return None,
    };
    Some(Variant::Loop { level, verify })
}

// @ref LLP 0037.000.000#4 — reserve module entry for bytecode in
// both text-budget selection and the final compile.
pub(crate) fn enabled() -> bool {
    variant().is_some()
}

/// @ref LLP 0037.000#136 — a separate switch keeps compiled roots and
/// all entry behavior fixed in the common property lookup comparison.
pub(crate) fn reads() -> Option<bool> {
    match std::env::var("IBEX_AOT_IBEX4_READS").as_deref() {
        Ok("on" | "pair" | "resolve" | "props") => Some(false),
        Ok("verify" | "check-pair" | "check-resolve" | "check-props") => Some(true),
        _ => None,
    }
}

pub(crate) fn direct_builtins() -> bool {
    std::env::var("IBEX_AOT_IBEX4_DISPATCH").as_deref() == Ok("all")
}

pub(crate) fn emit_reads(out: &mut String) {
    if direct_builtins() {
        out.push_str(include_str!("paths/dispatch.c"));
    }
    classes::emit(out);
    indexed::emit(out);
    if let Ok(mode @ ("both" | "compare")) = std::env::var("IBEX_AOT_IBEX4_COMMON").as_deref() {
        if mode == "both" {
            out.push_str("#define IBEX_COMMON_WRITE 1\n");
            match std::env::var("IBEX_AOT_IBEX4_STORES").as_deref() {
                Ok("cells") => {
                    out.push_str("#define IBEX_INTEGER_STORE(slot) ((slot)==OFF_UPVAL_VALUE)\n")
                }
                Ok("integers") => out.push_str("#define IBEX_INTEGER_STORE(slot) 1\n"),
                _ => {}
            }
        }
        out.push_str("#define IBEX_COMMON_COMPARE 1\n");
        out.push_str(include_str!("paths/common.c"));
    }
    if let Some(verify) = reads() {
        if verify {
            out.push_str("#define IBEX_AOT_AUDIT_READS 1\n");
        }
        let mode = std::env::var("IBEX_AOT_IBEX4_READS").unwrap_or_default();
        let kind = mode.strip_prefix("check-").unwrap_or(&mode);
        if matches!(kind, "pair" | "resolve" | "props") {
            out.push_str("#define IBEX_AOT_PAIR_READS 1\n");
            if kind != "pair" {
                out.push_str("#define IBEX_AOT_PAIR_RESOLVE 1\n");
            }
            if kind == "props" {
                out.push_str("#define IBEX_AOT_PAIR_PROPS 1\n");
            }
        }
        out.push_str(include_str!("paths/reads.c"));
    }
    // The decoder can read the current backing of a boxed number.
    // Permit reuse across pure operations, never across an invalidating store.
    if matches!(variant(), Some(Variant::Loop {level, ..}) if level >= Level::Primitives) {
        out.push_str("extern IBEX_PRESERVE __attribute__((pure)) uint64_t ibex_aot_ool_unpack_sv(const uint8_t *, uint32_t);\n");
    }
}

pub(crate) struct Plan {
    pub(crate) graph: Program,
    #[cfg(feature = "linked-regions")]
    pub(crate) types: Option<crate::program::kinds::Types>,
    trained: bool,
    pub(crate) static_traversals: bool,
    pub(crate) static_loops: bool,
    trials: trials::Policy,
    private: Option<trials::Policy>,
    queries: bool,
    setters: setters::Setters,
    variant: Variant,
    entries: std::collections::BTreeMap<u32, u64>,
}

impl Plan {
    #[cfg(feature = "linked-regions")]
    pub(crate) fn shared(&self) -> bool {
        matches!(self.variant,Variant::Loop{level,..} if level>=Level::Shared)
    }

    #[cfg(feature = "linked-regions")]
    pub(crate) fn steps(&self) -> bool {
        (self.trained || self.static_traversals) && matches!(self.variant,Variant::Loop{level,..} if level>=Level::Steps)
    }

    #[cfg(feature = "linked-regions")]
    pub(crate) fn turns(&self) -> bool {
        matches!(self.variant,Variant::Loop{level,..} if level==Level::Turns || (level>Level::Turns && std::env::var_os("IBEX_AOT_IBEX4_TURNS").is_some()))
    }

    pub fn prepare(
        view: &ModuleView<'_>,
        feedback: Option<&PgoFeedback>,
        reach: crate::program::Reach,
    ) -> Result<Option<Self>, String> {
        let Some(variant) = variant() else {
            return Ok(None);
        };
        let ordinary = || {
            if reach.traversals() {
                Program::link(view, feedback)
            } else {
                Program::analyze(view, feedback)
            }
        };
        #[cfg(not(feature = "linked-regions"))]
        let graph = ordinary()?;
        #[cfg(feature = "linked-regions")]
        let (graph, types) = if matches!(variant, Variant::Loop { level, .. } if level >= Level::Turns)
            && std::env::var("IBEX_AOT_IBEX4_TURNS").as_deref() == Ok("static")
        {
            let mut graph = Program::analyze(view, feedback)?;
            let types = crate::program::kinds::infer(view, &mut graph);
            (graph, types)
        } else {
            (ordinary()?, None)
        };
        let trained = feedback.is_some_and(|p| p.module_hash != 0 && p.module_hash == graph.digest);
        let restart = matches!(variant, Variant::Loop { level, .. } if level >= Level::Restart);
        let trials = if restart {
            trials::Policy::load("IBEX_AOT_IBEX4_EDGES", graph.digest)?
        } else {
            trials::Policy::All
        };
        let private = if trained && restart && std::env::var_os("IBEX_AOT_IBEX4_PRIVATE").is_some() {
            Some(trials::Policy::load("IBEX_AOT_IBEX4_PRIVATE", graph.digest)?)
        } else {
            None
        };
        let static_traversals = reach.traversals() && feedback.is_none();
        Ok(Some(Self {
            private,
            setters: setters::Setters::collect(&graph),
            queries: std::env::var("IBEX_AOT_IBEX4_QUERIES").as_deref() == Ok("proof"),
            trials,
            graph,
            #[cfg(feature = "linked-regions")]
            types,
            trained,
            static_traversals,
            static_loops: reach == crate::program::Reach::Loops && feedback.is_none(),
            variant,
            entries: feedback.map(PgoFeedback::hot_callees).unwrap_or_default(),
        }))
    }

    pub fn caller(&self, ctx: &EmitCtx<'_>) -> Option<Caller<'_>> {
        let f = ctx.fa;
        let restart = matches!(self.variant,Variant::Loop{level,..} if level>=Level::Restart);
        // A traversal candidate can be checked once at the header or
        // iterator step. Do not also clone it at every lexical call.
        if self.static_traversals
            || !(restart || matches!(self.variant, Variant::Portable))
            || f.fn_id == ctx.view.header.entry_func
            || f.start != Start::Entry
            || !f.handlers.is_empty()
            || !f.needs_budget
            || !f.needs_fm
            || !f.needs_cage
            || !ordinary(f.meta.flags)
        {
            return None;
        }
        let summary = &self.graph.functions[f.fn_id as usize];
        let mut edges = summary
            .calls
            .iter()
            .filter(|e| e.prediction.is_some() && (!self.trained || e.hits >= 20_000))
            .collect::<Vec<_>>();
        if edges.is_empty() {
            return None;
        }
        edges.sort_by_key(|e| (std::cmp::Reverse(e.hits), e.index));
        let sites = edges.iter().take(12).map(|e| e.index).collect();
        Some(Caller {
            graph: &self.graph,
            flow: Flow::new(&self.graph, f.fn_id).filter(Flow::verify)?,
            sites,
            restart,
            remaining: 640,
            policy: &self.trials,
            declared: false,
        })
    }
}

fn ordinary(flags: u16) -> bool {
    flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE) == 0
}

pub(crate) struct Caller<'a> {
    graph: &'a Program,
    flow: Flow<'a>,
    sites: BTreeSet<usize>,
    remaining: usize,
    policy: &'a trials::Policy,
    restart: bool,
    declared: bool,
}

fn checked(flow: &Flow<'_>, index: usize, phase: Phase) -> Option<FrameState> {
    let at = Checkpoint { index, phase };
    let map = flow.frame(at)?;
    (flow.check_frame(at, &map) && map.roots.iter().eq(map.slots.iter().map(|v| v.0)))
        .then_some(map)
}

impl Caller<'_> {
    pub fn invoke(
        &mut self,
        out: &mut String,
        helpers: &mut String,
        ctx: &EmitCtx<'_>,
        i: usize,
    ) -> bool {
        if !self.sites.contains(&i) {
            return false;
        }
        let f = self.flow.body();
        let caller = f.fn_id;
        let Some(edge) = self.graph.functions[caller as usize]
            .calls
            .iter()
            .find(|e| e.index == i)
        else {
            return false;
        };
        let site = &edge.site;
        let pc = f.insts[i].pc;
        let name = format!("{}_path_{caller}_{pc}", ctx.prefix);
        let allowance = self.remaining.min(240);
        let mut build = Builder {
            graph: self.graph,
            ctx,
            chain: vec![caller],
            allowance,
            helpers: String::new(),
            length: None,
            layout: None,
            restart: self.restart,
        };
        let Some(space) = build.callee(&self.flow, edge, &name, 0, RegSet::EMPTY) else {
            return false;
        };
        let dst = site.dst;
        let args = args(site, "r");
        let receiver = receiver(site, "r");
        let resolve = if let Some(r) = site.target {
            format!("(_path_fn=r{r}, 1)")
        } else if let Some((atom, ic)) = site.lookup {
            format!("aot_profiled_method(vm, cage, {receiver}, {atom}, fm->ics+{ic}, &_path_fn)")
        } else {
            return false;
        };
        // Charge the same body budget in training and in final code.
        // Skipping a site must not accidentally widen a later tree.
        self.remaining -= allowance - build.allowance;
        let Some(record) = self
            .policy
            .observe(helpers, &name, self.graph.digest, caller, pc)
        else {
            return false;
        };
        if !self.declared {
            helpers.push_str(include_str!("paths.c"));
            if self.restart {
                helpers.push_str("#ifndef IB4_ROOT\n#ifdef __OPTIMIZE__\n#define IB4_ROOT static inline __attribute__((always_inline))\n#else\n#define IB4_ROOT static __attribute__((noinline))\n#endif\n#endif\n");
                helpers.push_str(include_str!("paths/sites.c"));
                helpers.push_str(include_str!("paths/change.c"));
            }
            self.declared = true;
        }
        helpers.push_str(&build.helpers);
        let Space { frames, regs, .. } = space;
        let (local, left, flag, commit) = if self.restart {
            (
                "uint32_t _trial=budget; unsigned _committed=0;",
                "_trial",
                ",&_committed",
                "budget=_trial;",
            )
        } else {
            ("", "budget", "", "")
        };
        writeln!(
            out,
            r#"    {{ uint64_t _path_fn, _path_out;
    unsigned _path_status = 0; {local}
    if (budget > 1u && vm->aot_depth <= IBEX_AOT_MAX_DEPTH - {frames}u &&
        vm->frames_end - fp > {frames} &&
        vm->reg_stack_end - (fp->regs + fp->num_regs) >= {regs} && {resolve}) {{
        _path_status = {name}(vm, fp, &{left}, &_path_out, _path_fn, {receiver}{args}{flag});
    }} {record}
    if (__builtin_expect(_path_status != 0,1)) {{ {commit}
        if (__builtin_expect(_path_status > 1u,0)) {{"#
        )
        .unwrap();
        // A suspended child may return through the interpreter. Include
        // captures omitted by the ordinary lazy reload policy.
        ctx.spill_regs(out, ctx.fa.live_after[i]);
        crate::lazy_captures::store_all(out, ctx.fa, ctx.lazy);
        writeln!(
            out,
            " int32_t _cst = ib4_resume(vm, fp, _path_status-1u, &_path_out);"
        )
        .unwrap();
        ctx.check_call(out, i, pc, ctx.fa.live_after[i]);
        writeln!(out, " }} r{dst} = _path_out;").unwrap();
        // No storage proof in the parent can survive an arbitrary write.
        ctx.reset_after_region(out);
        out.push_str("    } else {\n");
        true
    }
}

fn args(site: &CallSite, prefix: &str) -> String {
    site.args.iter().map(|r| format!(", {prefix}{r}")).collect()
}

fn receiver(site: &CallSite, prefix: &str) -> String {
    site.receiver
        .map_or_else(|| "ETAG_UNDEFINED".into(), |r| format!("{prefix}{r}"))
}

struct Builder<'a> {
    graph: &'a Program,
    ctx: &'a EmitCtx<'a>,
    chain: Vec<u32>,
    allowance: usize,
    helpers: String,
    length: Option<String>,
    layout: Option<layout::Layout>,
    restart: bool,
}

#[derive(Default)]
struct Space {
    /// When present the caller proves the closure and loads it from
    /// this checked binding, in place of the ordinary child prologue.
    method: Option<usize>,
    params: RegSet,
    integer: bool,
    frames: usize,
    regs: usize,
}

impl Space {
    fn include(&mut self, child: &Self) {
        self.frames = self.frames.max(child.frames);
        self.regs = self.regs.max(child.regs);
    }
}

pub(crate) fn loans(out: &mut String, prefix: &str) {
    if let Some(Variant::Loop { level, verify }) = variant()
        && level >= Level::Borrows
    {
        if level >= Level::Filter {
            out.push_str("#define IBEX_AOT_INDEX_VIEWS 1\n");
        }
        if verify {
            out.push_str("#define IBEX_CHECK_BORROW 1\n");
        }
        out.push_str(
            &include_str!("paths/loans.c")
                .replace("RESOLVE", &format!("{prefix}_ta_hoist_resolve")),
        );
    }
}

pub(crate) fn leaf_reads() -> Option<bool> {
    match variant()? {
        Variant::Loop { level, verify } if level >= Level::Slices => Some(verify),
        _ => None,
    }
}
