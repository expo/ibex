//! Whole functions over compact values: 32-bit `SmallValue`s in C locals, arguments in registers and
//! no published frame between compiled functions. `lean.h`, `lean_values.h`, `lean_natives.h` and `lean_calls.h` hold the runtime half.
//!
//! @ref LLP 0024#24-compact-calling-convention-2026-12-22 — which functions qualify and what a call keeps
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, RegSet, op_normal_succs, op_use_def};
use crate::filtered_copy::Method;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use inline::{Body, Form};
use loops::Num;
use layouts::{Fact, Facts, Group, Layouts, Part, Run, facts, field, for_in_keys, groups, is_length, runs};
use kinds::{BOOL, NULL, NUMBER, OTHER, SMALL, STRING, UNDEFINED, WIDE};
use targets::{Source, Targets};

#[path = "lean_calls.rs"]
mod calls;
#[path = "lean_inline.rs"]
mod inline;
#[path = "lean_kinds.rs"]
mod kinds;
#[path = "lean_known.rs"]
mod known;
#[path = "lean_layouts.rs"]
mod layouts;
#[path = "lean_loops.rs"]
mod loops;
#[path = "lean_switch.rs"]
mod switch;
#[path = "lean_targets.rs"]
mod targets;

const MAX_ARGS: u8 = 16;
/// The operator that also joins strings, beside the numeric ones of `ln_binop`.
const ADD: u32 = 11;

/// Lets evaluated code reach the variables of its caller.
const EVAL: u16 = 333;
/// Calls the parent constructor, or gives the prototype of an object that `undefined` follows.
const SUPER: u16 = 412;
/// The same call with its arguments in one array.
const SUPER_SPREAD: u16 = 413;
/// Gives the iterator of a generator function the prototype that belongs to it.
const GENERATOR: u16 = 503;
/// Builtins that read the frame of their caller, with their names in `BuiltinId`.
const READS_FRAME: [(u16, &str); 12] = [
    // `ln_generator` passes the closure that this one reads.
    (EVAL, "Eval"), (405, "HostCapResolve"), (SUPER, "CallSuper"), (SUPER_SPREAD, "CallSuperSpread"), (414, "CallArgc"), (415, "CallSuperForward"),
    (462, "GetNewTarget"), (502, "TagArgumentsObj"), (GENERATOR, "SetGeneratorProto"), (565, "CacheTemplateObject"), (592, "SloppyArguments"),
    (602, "AsyncGenAwait"),
];

/// Is the whole body of `fa` expressible here?
fn supported(fa: &FuncAnalysis) -> bool {
    (fa.meta.flags & ibex_bc::FUNC_FLAG_NEEDS_ARGC == 0 || rest(fa).is_some())
        && fa.insts.iter().enumerate().all(|(at, i)| match i.op {
            Op::CallBuiltin { bid: SUPER | SUPER_SPREAD, argc, .. } if is_derived(fa) => argc <= MAX_ARGS,
            Op::CallBuiltin { bid: SUPER, base, argc: 2, .. } => is_undefined(fa, at, base + 1),
            Op::CallBuiltin { bid: GENERATOR, .. } => true,
            // Only the first one, whose array the caller makes.
            Op::NewRestArray { .. } => rest(fa).is_some(),
            Op::CallBuiltin { bid, argc, .. } => argc <= MAX_ARGS && READS_FRAME.iter().all(|&(id, _)| id != bid),
            Op::Call { argc, .. } | Op::Construct { argc, .. } => argc <= MAX_ARGS,
            _ => true,
        })
}

/// The slot below those of a derived constructor holds its `new.target`.
fn is_derived(fa: &FuncAnalysis) -> bool { fa.meta.flags & ibex_bc::FUNC_FLAG_DERIVED_CTOR != 0 }

/// Has the code right before instruction `at` put `undefined` in `reg`?
fn is_undefined(fa: &FuncAnalysis, at: usize, mut reg: u8) -> bool {
    for i in (0..at).rev() {
        let inst = &fa.insts[i];
        if fa.cfg_label_pcs.contains(&fa.insts[i + 1].pc) { return false; }
        match inst.op {
            Op::LoadUndef(d) if d == reg => return true,
            Op::Mov { dst, src } if dst == reg => reg = src,
            op if op_use_def(op, fa.meta.num_regs).1.iter().any(|r| r == reg) => return false,
            _ => {}
        }
    }
    false
}

/// The first of the arguments that the caller passes as one array, after the named parameters.
fn rest(fa: &FuncAnalysis) -> Option<u8> {
    let mut found = fa.insts.iter().filter_map(|i| match i.op { Op::NewRestArray { start, .. } => Some((i.pc, start)), _ => None });
    let (pc, start) = found.next()?;
    let once = fa.cfg_label_pcs.first().is_none_or(|&label| label > pc);
    let kept = fa.insts.iter().take_while(|i| i.pc < pc).all(|i| op_use_def(i.op, fa.meta.num_regs).1.iter().next().is_none());
    (found.next().is_none() && once && kept).then_some(start)
}
/// The names of that array when it is only asked for its length and its elements, else none. Then the
/// caller leaves the arguments in root slots below those of the function, and their number stands for the array.
/// @ref LLP 0024#246-arguments-callbacks-and-text — any other key builds it after all
fn flat(fa: &FuncAnalysis, webs: &Webs) -> BTreeSet<usize> {
    let Some(made) = rest(fa).filter(|_| !is_derived(fa)).and_then(|_| fa.insts.iter().position(|i| matches!(i.op, Op::NewRestArray { .. }))) else { return BTreeSet::new() };
    let mut names: BTreeSet<usize> = webs.output[made].values().copied().collect();
    for (i, inst) in fa.insts.iter().enumerate().skip(made) {
        if let Op::Mov { dst, src } = inst.op && names.contains(&webs.input[i][&src]) { names.insert(webs.output[i][&dst]); }
    }
    let named = |i: usize, r: u8| webs.input[i].get(&r).is_some_and(|web| names.contains(web));
    let made_here = |i: usize| i == made || (i != usize::MAX && matches!(fa.insts[i].op, Op::Mov { src, .. } if named(i, src)));
    let read = |i: usize| op_use_def(fa.insts[i].op, fa.meta.num_regs).0.iter().filter(|&r| named(i, r)).all(|r| match fa.insts[i].op {
        Op::GetLength { obj, .. } | Op::GetByIdx { obj, .. } => obj == r,
        Op::GetByVal { obj, key, .. } => obj == r && key != r,
        Op::Mov { dst, .. } => names.contains(&webs.output[i][&dst]),
        _ => false,
    });
    if names.iter().all(|&web| webs.defs[web].iter().all(|&i| made_here(i))) && (0..fa.insts.len()).all(read) { names } else { BTreeSet::new() }
}
fn params(fa: &FuncAnalysis) -> usize { usize::from(fa.meta.num_params) + usize::from(rest(fa).is_some()) }
/// `f(...list)` first copies the list. These are the copies, by where they are made, with where they are filled: the
/// list itself does as well when nothing can tell them apart.
fn spreads(fa: &FuncAnalysis, webs: &Webs) -> BTreeMap<usize, usize> {
    let uses = |web: usize| -> Vec<usize> { (0..fa.insts.len()).filter(|&i| op_use_def(fa.insts[i].op, fa.meta.num_regs).0.iter().any(|r| webs.input[i].get(&r) == Some(&web))).collect() };
    (0..fa.insts.len()).filter_map(|i| {
        let Op::CallBuiltin { dst, bid: 411, base, .. } = fa.insts[i].op else { return None };
        let web = webs.input[i][&base];
        let &[made] = webs.defs[web].as_slice() else { return None };
        let (&[_, call], true) = (uses(web).as_slice(), uses(webs.output[i][&dst]).is_empty()) else { return None };
        let spread = matches!(fa.insts[call].op, Op::CallBuiltin { bid: 254, base: b, argc: 3, .. } if webs.input[call][&(b + 2)] == web);
        (spread && call == i + 1 && matches!(fa.insts.get(made)?.op, Op::NewArray { .. })).then_some((made, i))
    }).collect()
}

/// Can this operation leave the generated code?
fn is_call(op: Op) -> bool {
    matches!(
        op,
        Op::Call { .. } | Op::Call0 { .. } | Op::Call1 { .. } | Op::Call2 { .. } | Op::Call3 { .. }
            | Op::CallThis0 { .. } | Op::CallThis1 { .. } | Op::CallThis2 { .. }
            | Op::CallProp0 { .. } | Op::CallProp1 { .. } | Op::CallProp2 { .. }
            | Op::Construct { .. } | Op::CallBuiltin { .. } | Op::PutGlobalById { .. }
            | Op::IterOpen { .. } | Op::IterNext { .. } | Op::IterClose { .. } | Op::DefineOwn { .. }
            | Op::InstanceOf { .. } | Op::In { .. } | Op::DeleteById { .. } | Op::DeleteByVal { .. }
            | Op::NewObjectWithProto { .. } | Op::NewArray { .. } | Op::NewArrayWithBuffer { .. }
            | Op::ArrayPush { .. } | Op::PutByVal { .. } | Op::PutByIdx { .. }
    )
}

/// Can it start a compiled function? What the runtime starts checks the stack itself.
fn calls_functions(op: Op) -> bool {
    matches!(op, Op::Call { .. } | Op::Call0 { .. } | Op::Call1 { .. } | Op::Call2 { .. } | Op::Call3 { .. } | Op::CallThis0 { .. } | Op::CallThis1 { .. } | Op::CallThis2 { .. }
        | Op::CallProp0 { .. } | Op::CallProp1 { .. } | Op::CallProp2 { .. } | Op::Construct { .. } | Op::CallBuiltin { .. })
}

/// Does it do so as a rule? The others have a quick form that calls nothing.
fn leaves(prep: &PreparedModule<'_>, targets: &Targets, body: &Body, webs: &Webs, i: usize) -> bool {
    let fa = &body.fa;
    if body.cold.contains(&i) || body.forms.get(&i) == Some(&Form::Quiet) { return false; }
    let method = |callee: u8, argc: usize| calls::read_by(fa, webs, webs.input[i][&callee]).is_some_and(|atom| calls::is_quick(prep, atom, argc));
    let held = |callee: u8, argc: usize| calls::held(prep, targets, body, webs, webs.input[i][&callee]).is_some_and(|atom| calls::maths(prep, atom).is_some() || (argc != usize::MAX && calls::is_holder(prep, atom, argc)));
    match fa.insts[i].op {
        Op::CallProp0 { atom, .. } => !calls::is_quick(prep, atom, 0),
        Op::CallProp1 { atom, .. } => !calls::is_quick(prep, atom, 1),
        Op::CallProp2 { atom, .. } => !calls::is_quick(prep, atom, 2),
        Op::CallThis0 { callee, .. } => !method(callee, 0),
        Op::CallThis1 { callee, .. } => !method(callee, 1),
        Op::CallThis2 { callee, .. } => !method(callee, 2),
        Op::Call { base, argc, .. } => !method(base, usize::from(argc)) && !held(base, usize::MAX),
        Op::Call1 { callee, .. } => !held(callee, 1),
        Op::Call2 { callee, .. } => !held(callee, 2),
        Op::Call3 { callee, .. } => !held(callee, 3),
        Op::CallBuiltin { bid: SUPER, base, .. } => !is_undefined(fa, i, base + 1),
        Op::CallBuiltin { bid, .. } => !matches!(bid, 14 | 402 | 408 | 549 | 568),
        Op::DefineOwn { flags, .. } => flags != PLAIN,
        Op::NewArrayWithBuffer { tid, .. } => !empty(prep, tid),
        Op::NewArray { .. } | Op::ArrayPush { .. } | Op::PutByVal { .. } | Op::PutByIdx { .. } | Op::In { .. } | Op::IterNext { .. } => false,
        op => is_call(op),
    }
}
/// An ordinary property: writable, enumerable and configurable.
const PLAIN: u8 = 0x1c;
fn empty(prep: &PreparedModule<'_>, tid: u16) -> bool { prep.view.arr_template_bounded(tid, 0).is_some_and(|t| t.is_empty()) }

/// The closure and the receiver take part in liveness after the bytecode registers.
const CL: usize = 0;
const TV: usize = 1;

pub(super) struct Webs {
    /// Name of each register on entry to each instruction, and of what the instruction defines.
    pub(super) input: Vec<BTreeMap<u8, usize>>,
    pub(super) output: Vec<BTreeMap<u8, usize>>,
    exc: Vec<usize>,
    /// Register and defining instructions of each name. `usize::MAX` stands for an argument or a caught value.
    regs: Vec<u8>,
    pub(super) defs: Vec<Vec<usize>>,
}

fn find(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

/// Split registers into independent values, so that a slot backs only those that live across a call.
fn webs(fa: &FuncAnalysis) -> Webs {
    let n = fa.insts.len();
    let mut up = Vec::new();
    let mut node = |reg: u8| { up.push((up.len(), reg)); up.len() - 1 };
    let mut input: Vec<BTreeMap<u8, usize>> = fa.live_in.iter().map(|live| live.iter().map(|r| (r, node(r))).collect()).collect();
    let mut output: Vec<BTreeMap<u8, usize>> = fa.insts.iter().map(|i| {
        op_use_def(i.op, fa.meta.num_regs).1.iter().map(|r| (r, node(r))).collect()
    }).collect();
    let mut exc: Vec<usize> = fa.handlers.iter().map(|h| node(h.exc_reg as u8)).collect();
    let regs_of: Vec<u8> = up.iter().map(|&(_, r)| r).collect();
    let mut up: Vec<usize> = up.into_iter().map(|(i, _)| i).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut up, a), find(&mut up, b));
        up[a] = b;
    };
    for (i, inst) in fa.insts.iter().enumerate() {
        for s in op_normal_succs(inst.op, i, n, &fa.pc_to_idx).into_iter().flatten() {
            for (r, &to) in &input[s] {
                if let Some(&from) = output[i].get(r).or_else(|| input[i].get(r)) { join(from, to); }
            }
        }
        for (h, &e) in fa.handlers.iter().zip(&exc) {
            if inst.pc < h.try_start as usize || inst.pc >= h.try_end as usize { continue; }
            for (&r, &to) in &input[fa.pc_to_idx[&(h.handler_pc as usize)]] {
                if u16::from(r) == h.exc_reg { join(e, to); } else if let Some(&from) = input[i].get(&r) { join(from, to); }
            }
        }
    }
    let mut ids = BTreeMap::new();
    let mut regs = Vec::new();
    let mut name = |i: usize| {
        let root = find(&mut up, i);
        *ids.entry(root).or_insert_with(|| { regs.push(regs_of[i]); regs.len() - 1 })
    };
    for map in input.iter_mut().chain(&mut output) {
        for v in map.values_mut() { *v = name(*v); }
    }
    for e in &mut exc { *e = name(*e); }
    let mut defs = vec![Vec::new(); regs.len()];
    for (i, out) in output.iter().enumerate() {
        for &w in out.values() { defs[w].push(i); }
        if let Op::IterNext { dst, .. } = fa.insts[i].op { defs[input[i][&dst]].push(i); }
    }
    for &w in input.first().into_iter().flat_map(BTreeMap::values).chain(&exc) { defs[w].push(usize::MAX); }
    Webs { input, output, exc, regs, defs }
}

/// A value that is cheaper to make again at each use than to keep. A copy reads from the closure in another name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again { Constant(&'static str), Capture(Option<usize>, u32), This }

fn again(body: &Body, webs: &Webs) -> Vec<Option<Again>> {
    let fa = &body.fa;
    let mut again: Vec<_> = webs.defs.iter().zip(&webs.regs).map(|(defs, &reg)| {
        let &[i] = defs.as_slice() else { return None };
        // A handler can run before the value is made.
        if !fa.handlers.is_empty() { return None; }
        Some(match fa.insts.get(i)?.op {
            Op::LoadUndef(_) => Again::Constant("SV_UNDEFINED"),
            Op::LoadNull(_) => Again::Constant("SV_NULL"),
            Op::LoadTrue(_) => Again::Constant("SV_TRUE"),
            Op::LoadFalse(_) => Again::Constant("SV_FALSE"),
            Op::LoadZero(_) => Again::Constant("STAG_SMI"),
            Op::LoadThis(_) => Again::This,
            Op::GetUpval { idx, .. } => Again::Capture(None, 24 + u32::from(idx) * 4),
            Op::GetUpvals { dst, start, .. } => Again::Capture(None, 24 + u32::from(start + reg - dst) * 4),
            _ => return None,
        })
    }).collect();
    for (&i, form) in &body.forms {
        let (Form::Captured, Op::GetByIdx { dst, obj, idx }) = (form, fa.insts[i].op) else { continue };
        let (made, from) = (webs.output[i][&dst], webs.input[i][&obj]);
        if webs.defs[made].len() == 1 && matches!(again[from], Some(Again::Capture(..))) { again[made] = Some(Again::Capture(Some(from), 24 + u32::from(idx) * 4)); }
    }
    again
}

/// Is the closure or the receiver read later?
fn live_context(fa: &FuncAnalysis, webs: &Webs, again: &[Option<Again>]) -> Vec<[bool; 2]> {
    let n = fa.insts.len();
    let mut live = vec![[false; 2]; n + 1];
    loop {
        let mut changed = false;
        for i in (0..n).rev() {
            let inst = &fa.insts[i];
            let mut v = [matches!(inst.op, Op::GetUpval { .. } | Op::GetUpvals { .. } | Op::CallBuiltin { bid: GENERATOR, .. }), matches!(inst.op, Op::LoadThis(_))];
            for web in webs.input[i].values() {
                match again[*web] { Some(Again::Capture(..)) => v[0] = true, Some(Again::This) => v[1] = true, _ => {} }
            }
            let handlers = fa.handlers.iter().filter(|h| (h.try_start as usize..h.try_end as usize).contains(&inst.pc)).map(|h| fa.pc_to_idx[&(h.handler_pc as usize)]);
            for s in op_normal_succs(inst.op, i, n, &fa.pc_to_idx).into_iter().flatten().chain(handlers) {
                v = [v[0] | live[s][0], v[1] | live[s][1]];
            }
            changed |= v != live[i];
            live[i] = v;
        }
        if !changed { return live; }
    }
}



struct Lean<'a> {
    targets: &'a Targets,
    prep: &'a PreparedModule<'a>,
    prefix: &'a str,
    body: &'a Body,
    fa: &'a FuncAnalysis,
    lean: &'a BTreeSet<u32>,
    consts: &'a mut BTreeMap<u64, usize>,
    webs: Webs,
    again: Vec<Option<Again>>,
    groups: Vec<Group>,
    group: Vec<Option<usize>>,
    runs: BTreeMap<usize, Run>,
    before: Vec<Facts>,
    after: Vec<Facts>,
    reset: Vec<Vec<usize>>,
    may_used: BTreeSet<usize>,
    for_in_arrays: BTreeSet<usize>,
    for_in_flat: BTreeSet<usize>,
    for_in_direct: BTreeMap<usize, usize>,
    for_in_key: BTreeMap<usize, usize>,
    plain: BTreeSet<usize>,
    ctx: Vec<[bool; 2]>,
    /// Root slot of each name that lives across a call.
    slot: Vec<Option<usize>>,
    ctx_slot: [Option<usize>; 2],
    /// The root slots of each copy, which follow those of its caller.
    room: Vec<std::ops::Range<usize>>,
    rest_slot: usize,
    /// Bytes of code before each function. With an offset in the function that names a position.
    code: &'a [usize],
    flat: BTreeSet<usize>,
    spreads: BTreeMap<usize, usize>,
    unboxed: BTreeSet<usize>,
    /// Iterators whose loop keeps its place in C locals.
    steps: BTreeSet<usize>,
    kinds: Vec<u8>,
    /// Names that a call calls.
    called: BTreeSet<usize>,
    /// Names of types that are only compared with literals, and which ones. One is kept as the result of its comparison.
    types: BTreeMap<usize, BTreeSet<usize>>,
    tables: BTreeMap<usize, switch::Table>,
    /// The loops with a second copy, and the one that the code is for.
    loops: Vec<loops::Loop>,
    within: Option<usize>,
    sites: Vec<(u32, u16, u8)>,
    meths: Vec<(u32, u16, u8)>,
    out: String,
}

#[derive(Clone, Copy)]
enum Operand { Reg(u8), Int(i32) }
use Operand::{Int, Reg};

/// C code around an operation that can collect.
struct Around { spill: String, top: String, reload: String }

impl Lean<'_> {
    fn name(&self, web: usize) -> String {
        match self.again[web] {
            Some(Again::Constant(c)) => return c.to_owned(),
            Some(Again::Capture(of, at)) => return format!("LC({} + {at}u)", of.map_or_else(|| self.context(CL), |web| self.name(web))),
            Some(Again::This) => return self.context(TV),
            None => {}
        }
        if let Some(Num::Whole(_)) = self.plain(web) { return format!("SMI(i{web})"); }
        self.slot[web].map_or_else(|| format!("r{web}"), |k| format!("S[{k}].v"))
    }
    fn u(&self, i: usize, reg: u8) -> String { self.name(self.webs.input[i][&reg]) }
    fn d(&self, i: usize, reg: u8) -> String { self.name(self.webs.output[i][&reg]) }
    fn context(&self, which: usize) -> String {
        self.ctx_slot[which].map_or_else(|| ["cl", "tv"][which].to_owned(), |k| format!("S[{k}].v"))
    }

    /// Names in `regs` before instruction `i`, plus the live context, as spill and reload code.
    /// @ref LLP 0024#245-stack-traces — each position follows its closure root.
    fn around_names(&self, i: usize, names: BTreeSet<usize>, ctx: [bool; 2]) -> Around {
        let read: Vec<u8> = op_use_def(self.fa.insts[i].op, self.fa.meta.num_regs).0.iter().collect();
        // The usual name of a plain number holds something only for an instruction that reads it.
        let places: String = names.iter().filter(|w| self.steps.contains(w)).map(|w| format!("e{w}.left = 0; ")).collect();
        let empty = |w: usize| self.plain(w).is_some_and(|n| n != Num::Double || !read.iter().any(|r| self.webs.input[i].get(r) == Some(&w)));
        let mut locals: Vec<String> = names.into_iter().filter(|&w| self.slot[w].is_none() && self.again[w].is_none() && !empty(w)).map(|w| self.name(w)).collect();
        for which in [CL, TV] {
            if ctx[which] && self.ctx_slot[which].is_none() { locals.push(self.context(which)); }
        }
        let (first, trail) = (self.room[self.body.of[i]].end, self.body.trail(i));
        if trail.len() == 1 {
            let mut a = Around { spill: String::new(), top: format!("S + {}", first + 1 + locals.len()), reload: String::new() };
            let (_, f, pc) = trail[0];
            let _ = write!(a.spill, "LN_PUT_MARK(S[{first}], {}u); ", self.code[f as usize] + pc);
            for (k, l) in locals.iter().enumerate() {
                let _ = write!(a.spill, "S[{}].v = {l}; ", first + 1 + k);
                let _ = write!(a.reload, "{l} = S[{}].v; ", first + 1 + k);
            }
            a.reload += &places;
            return a;
        }
        let mut a = Around { spill: String::new(), top: format!("S + {}", first + locals.len() + 2 * trail.len()), reload: String::new() };
        for (k, l) in locals.iter().enumerate() {
            let _ = write!(a.spill, "S[{}].v = {l}; ", first + k);
            let _ = write!(a.reload, "{l} = S[{}].v; ", first + k);
        }
        a.reload += &places;
        for (k, (copy, f, pc)) in trail.into_iter().enumerate() {
            let at = first + locals.len() + 2 * k;
            let _ = write!(a.spill, "S[{at}].v = S[{}].v; LN_PUT_MARK(S[{}], {}u); ", self.room[copy].end - 1, at + 1, self.code[f as usize] + pc);
        }
        a
    }
    fn across(&self, i: usize) -> Around { self.around_names(i, across(self.fa, &self.webs, i), self.ctx_after(i)) }
    fn ctx_after(&self, i: usize) -> [bool; 2] { ctx_after(self.fa, &self.ctx, i) }

    /// Leave the function, or go to its handler, with the pending exception.
    fn throw(&self, i: usize) -> String {
        let pc = self.fa.insts[i].pc as u32;
        self.fa.handlers.iter().position(|h| (h.try_start..h.try_end).contains(&pc))
            .map_or_else(|| "return SV_EMPTY;".to_owned(), |h| format!("goto H_{h};"))
    }
    fn is_quiet(&self, i: usize) -> bool { self.body.forms.get(&i) == Some(&Form::Quiet) }
    fn is_unread(&self, i: usize, dst: u8) -> bool { self.fa.live_in.get(i + 1).is_some_and(|live| !live.contains(dst)) }
    /// `v = call` out of line, where `T` in `call` is the first free root slot.
    fn slow(&self, i: usize, call: &str) -> String {
        if self.is_quiet(i) { return "{ v = SV_EMPTY; }".to_owned(); }
        if let Some(lk) = self.within && self.loops[lk].bails.contains(&i) {
            self.loops[lk].exits.borrow_mut().insert(i);
            return format!("{{ goto X{lk}_{i}; }}");
        }
        let a = self.across(i);
        format!("{{ {}v = {}; {}if (UNLIKELY(v == SV_EMPTY)) {} {}{}}}", a.spill, call.replace("$T", &a.top), a.reload, self.throw(i), self.recheck(i), self.forget())
    }
    /// The same for a `call` that always throws, without spilling when no handler catches it.
    fn fail_throw(&self, i: usize, call: &str) -> String {
        if self.throw(i) != "return SV_EMPTY;" { return self.fails(i, call); }
        let (first, trail) = (self.room[self.body.of[i]].end, self.body.trail(i));
        if trail.len() == 1 {
            let (_, f, pc) = trail[0];
            return format!("{{ LN_PUT_MARK(S[{first}], {}u); return {}; }}", self.code[f as usize] + pc, call.replace("$T", &format!("S + {}", first + 1)));
        }
        let mut marks = String::new();
        for (k, &(copy, f, pc)) in trail.iter().enumerate() {
            let at = first + 2 * k;
            let _ = write!(marks, "S[{at}].v = S[{}].v; LN_PUT_MARK(S[{}], {}u); ", self.room[copy].end - 1, at + 1, self.code[f as usize] + pc);
        }
        format!("{{ {marks}return {}; }}", call.replace("$T", &format!("S + {}", first + 2 * trail.len())))
    }
    fn fails(&self, i: usize, call: &str) -> String {
        let a = self.across(i);
        format!("{{ {}(void){}; {}{} }}", a.spill, call.replace("$T", &a.top), a.reload, self.throw(i))
    }
    fn slow_cond(&self, i: usize, call: &str) -> String {
        if self.is_quiet(i) { return "{}".to_owned(); }
        let a = self.across(i);
        format!("{{ {}t = {}; {}if (UNLIKELY(t == 2u)) {} {}{}}}", a.spill, call.replace("$T", &a.top), a.reload, self.throw(i), self.recheck(i), self.forget())
    }
    /// Establish again what is known after instruction `i`.
    fn recheck(&self, i: usize) -> String { self.establish(&self.after[i], &across(self.fa, &self.webs, i)) }
    fn establish(&self, known: &Facts, names: &BTreeSet<usize>) -> String {
        known.iter().filter_map(|&(g, fact)| {
            let o = self.name(*names.iter().find(|&&w| self.group[w] == Some(g))?);
            Some(match fact {
                Fact::Kept => format!("ln_remember(vm, {o}); "),
                Fact::Plan => self.again_at(g, &o),
                Fact::View if !self.groups[g].is_planned() => format!("g{g} = ln_again({o}, &G{g}); b{g} = ln_cell(cage, {o}); "),
                Fact::May => format!("g{g} = (LView *)1; "),
                _ => return None,
            })
        }).collect()
    }
    fn again_at(&self, g: usize, o: &str) -> String { format!("g{g} = ln_planned({o}, &G{g}); b{g} = ln_cell(cage, {o}); ") }
    fn kind(&self, i: usize, r: u8) -> u8 { self.kinds[self.webs.input[i][&r]] }
    /// What the C compiler cannot see about the numbers in `regs`.
    fn small(&self, i: usize, regs: &[u8]) -> String { regs.iter().filter(|&&r| self.kind(i, r) == SMALL && !self.unboxed.contains(&self.webs.input[i][&r])).map(|&r| format!("ln_is_small({}); ", self.u(i, r))).collect() }
    fn site(&mut self, i: usize, atom: u16, ic: u8) -> String {
        let site = (self.body.origin(i), atom, ic);
        let k = self.sites.iter().position(|s| *s == site).unwrap_or_else(|| { self.sites.push(site); self.sites.len() - 1 });
        format!("&sites[{k}]")
    }
    /// Take the fuel of a function or a loop that starts at instruction `i`, or of several.
    fn charge(&self, i: usize, units: u32, refill: &str) -> String {
        let a = self.around_names(i, self.webs.input[i].values().copied().collect(), self.ctx[i]);
        let (test, call, rest) = if units == 1 { ("UNLIKELY(--vm->fuel_budget_left == 0)".to_owned(), format!("{refill}({})", a.top), String::new()) }
            else { (format!("UNLIKELY(vm->fuel_budget_left <= {units}u)"), format!("ln_spend({}, {units}u)", a.top), format!("else vm->fuel_budget_left -= {units}u; ")) };
        // Running out of fuel is not catchable.
        format!("if ({test}) {{ uint32_t v; {}v = {call}; {}if (v == SV_EMPTY) return SV_EMPTY; }} {rest}", a.spill, a.reload)
    }
    fn jump(&self, i: usize, target: usize) -> String {
        let to = self.fa.pc_to_idx[&target];
        if to <= i { format!("{{ {}goto {}; }}", self.charge(to, 1, "ln_refill"), self.back(i, to)) } else { format!("{{ goto {}; }}", self.label(to)) }
    }

    /// The inline capacity of the object literal that instruction `i` makes.
    fn capacity(&self, i: usize) -> Option<usize> {
        if let Some(&Form::Literal(k)) = self.body.forms.get(&i) { return Some(self.body.literals[k].len().max(4)); }
        let Op::NewObjectWithBuffer { tid, .. } = self.fa.insts.get(i)?.op else { return None };
        self.prep.view.obj_template(tid).map(|t| t.len().max(4))
    }
    /// Does instruction `i` set a property of an object that a way has just made?
    fn in_literal(&self, i: usize, obj: u8) -> bool { matches!(self.webs.defs[self.webs.input[i][&obj]].as_slice(), [d] if matches!(self.body.forms.get(d), Some(Form::Literal(_)))) }
    /// Was `obj` just allocated by a matching op in this basic block with no possible GC between?
    fn is_fresh(&self, i: usize, obj: u8, pred: impl Fn(Op) -> bool) -> bool {
        let web = self.webs.input[i][&obj];
        let &[d] = self.webs.defs[web].as_slice() else { return false };
        if d >= i || !pred(self.fa.insts[d].op) { return false; }
        (d + 1..i).all(|j| {
            let pc = self.fa.insts[j].pc;
            !self.fa.cfg_label_pcs.contains(&pc) && !self.fa.handlers.iter().any(|h| h.handler_pc as usize == pc)
                && !self.body.forms.contains_key(&j)
                && match self.fa.insts[j].op {
                    Op::PutOwnBySlot { obj: o2, .. } => self.webs.input[j][&o2] == web,
                    Op::SetClosureUpval { cl, .. } => self.webs.input[j][&cl] == web,
                    Op::Mov { .. } | Op::LoadUndef(_) | Op::LoadNull(_) | Op::LoadTrue(_) | Op::LoadFalse(_) | Op::LoadZero(_) | Op::LoadI8 { .. }
                    | Op::LoadThis(_) | Op::GetUpval { .. } | Op::GetUpvals { .. } | Op::LoadCell { .. } | Op::Not { .. } | Op::StrictEq { .. } | Op::StrictNeq { .. } => true,
                    Op::LoadI32 { imm, .. } => smi(f64::from(imm)).is_some(),
                    _ => false,
                }
        })
    }
    /// C code for "this operand is a number", which leaves it in `out`.
    fn number_of(&self, i: usize, x: Operand, out: &str) -> String {
        match x {
            Reg(r) if self.unboxed.contains(&self.webs.input[i][&r]) => format!("ln_number(cage, {}, d{}, &{out})", self.u(i, r), self.webs.input[i][&r]),
            Reg(r) => format!("ln_f64(cage, {}, &{out})", self.u(i, r)),
            Int(n) => format!("({out} = {n}.0, 1)"),
        }
    }
    /// Give the double `x` to `dst`, through `v`.
    fn number_to(&self, i: usize, dst: u8, x: &str) -> String {
        let web = self.webs.output[i][&dst];
        if self.unboxed.contains(&web) { return format!("d{web} = {x}; v = SV_EMPTY;"); }
        format!("double x = {x}; if (UNLIKELY((v = ln_small(vm, x)) == SV_EMPTY)) {}", self.slow(i, "ln_box($T, x)"))
    }
    /// Box the number in `reg` before instruction `i`, which reads it as any value.
    fn need(&self, i: usize, reg: u8) -> String {
        let web = self.webs.input[i][&reg];
        if !self.unboxed.contains(&web) || matches!(self.plain(web), Some(Num::Whole(_))) { return String::new(); }
        let r = self.name(web);
        let names: BTreeSet<usize> = self.webs.input[i].values().copied().collect();
        let known = self.establish(&self.before[i], &names) + &self.forget();
        let a = self.around_names(i, names, self.ctx[i]);
        format!("if ({r} == SV_EMPTY) {{ uint32_t n = ln_small(vm, d{web}); if (UNLIKELY(n == SV_EMPTY)) {{ {}n = ln_box({}, d{web}); {}if (n == SV_EMPTY) {} {known}}} {r} = n; }} ", a.spill, a.top, a.reload, self.throw(i))
    }
    /// Does instruction `i` take the number in `reg` without a box?
    fn reads_number(&self, i: usize, reg: u8) -> bool {
        match self.fa.insts[i].op {
            Op::Add { .. } | Op::AddN { .. } | Op::Sub { .. } | Op::SubN { .. } | Op::Mul { .. } | Op::MulN { .. } | Op::Div { .. } | Op::DivN { .. } | Op::Mod { .. }
            | Op::BitAnd { .. } | Op::BitOr { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. } | Op::AddI8N { .. } | Op::BitAndI8N { .. } | Op::BitAndU16N { .. }
            | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } | Op::Neg { .. } | Op::Lt { .. } | Op::Le { .. } | Op::Gt { .. } | Op::Ge { .. } | Op::JLess { .. } | Op::JLessN { .. } | Op::JLeN { .. } => true,
            Op::Mov { dst, .. } => self.unboxed.contains(&self.webs.output[i][&dst]),
            Op::PutByVal { obj, key, val } => reg == val && reg != obj && reg != key,
            _ => self.numeric_call(i).is_some_and(|(callee, this, args, _)| args.contains(&reg) && callee != Some(reg) && this != Some(reg)),
        }
    }
    /// The parts of a call that most likely reaches such a builtin.
    fn numeric_call(&self, i: usize) -> Option<inline::CallParts> {
        let op = self.fa.insts[i].op;
        let parts = inline::call_parts(op)?;
        let bid = match (parts.0, op) {
            (Some(callee), _) => self.builtin(self.webs.input[i][&callee]),
            (_, Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. }) => self.method(atom),
            _ => None,
        };
        self.numeric(bid, parts.2.len()).map(|_| parts)
    }
    /// A builtin that maps numbers `p`, `q` and `r` to a number: its id and the result.
    fn numeric(&self, builtin: Option<&'static str>, argc: usize) -> Option<(&'static str, &'static str)> {
        let bid = builtin?;
        let (n, x) = match bid {
            "MATH_MAX" if argc == 3 => (3, "ibex_js_max(ibex_js_max(p, q), r)"),
            "MATH_MIN" if argc == 3 => (3, "ibex_js_min(ibex_js_min(p, q), r)"),
            "MATH_IMUL" => (2, "(double)(int32_t)((uint32_t)js_to_i32(p) * (uint32_t)js_to_i32(q))"),
            "MATH_FLOOR" => (1, "floor(p)"),
            "MATH_CEIL" => (1, "ceil(p)"),
            "MATH_TRUNC" => (1, "trunc(p)"),
            "MATH_SQRT" => (1, "sqrt(p)"),
            "MATH_ABS" => (1, "fabs(p)"),
            "MATH_MAX" => (2, "ibex_js_max(p, q)"),
            "MATH_MIN" => (2, "ibex_js_min(p, q)"),
            "MATH_POW" => (2, "ln_pow(p, q)"),
            _ => return None,
        };
        (n == argc).then_some((bid, x))
    }
    /// Names whose numbers stay in a C double `d` while the value itself is SV_EMPTY. Some instruction computes
    /// them and another one computes with them. A name that also has other readers must carry a value around a loop.
    fn unboxed(&self) -> BTreeSet<usize> {
        let (mut made, mut read, mut other, mut carried, mut elements) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let in_run: BTreeSet<usize> = self.runs.values().flat_map(|run| run.puts.iter().copied()).collect();
        for i in 0..self.fa.insts.len() {
            let op = self.fa.insts[i].op;
            if matches!(op, Op::Mov { .. }) { continue; }
            let result = match op {
                _ if let Some((.., dst)) = self.numeric_call(i) => Some(dst),
                Op::Lt { .. } | Op::Le { .. } | Op::Gt { .. } | Op::Ge { .. }
                    | Op::BitAnd { .. } | Op::BitOr { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. }
                    | Op::BitAndI8N { .. } | Op::BitAndU16N { .. } | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } => None,
                // An element of an array of numbers, unless anything else reads it.
                Op::GetByVal { dst, .. } => { elements.insert(self.webs.output[i][&dst]); None }
                _ => self.webs.output[i].keys().next().copied().filter(|&d| self.reads_number(i, d)),
            }.map(|d| self.webs.output[i][&d]);
            made.extend(result);
            for r in op_use_def(op, self.fa.meta.num_regs).0.iter() {
                let Some(&web) = self.webs.input[i].get(&r) else { continue };
                if self.reads_number(i, r) { read.insert(web); if result == Some(web) { carried.insert(web); } } else { other.insert(web); }
            }
            if in_run.contains(&i) { for web in self.webs.input[i].values() { made.remove(web); } }
        }
        made.extend(elements.difference(&other).copied());
        let mut stored: BTreeSet<usize> = in_run.iter().filter_map(|&i| match self.fa.insts[i].op { Op::PutById { val, .. } => Some(self.webs.input[i][&val]), _ => None }).collect();
        // A box can end up in the middle of an object that is not complete.
        for (i, inst) in self.fa.insts.iter().enumerate() { if let Op::PutOwnBySlot { obj, val, .. } = inst.op && self.in_literal(i, obj) { stored.insert(self.webs.input[i][&val]); } }
        made.into_iter().filter(|w| read.contains(w) && (!other.contains(w) || carried.contains(w)) && !stored.contains(w) && !self.flat.contains(w) && self.again[*w].is_none()).collect()
    }

    fn binop(&mut self, i: usize, dst: u8, fast: Option<&str>, op: u32, a: Operand, b: Operand) {
        let form = if matches!(b, Int(_)) { op + 16 } else { op };
        let bits = |x: Operand, all: i32| if let Reg(r) = x && (5..=10).contains(&op) { kinds::bits(self.prep, self.fa, &self.webs, self.webs.input[i][&r]).map_or(x, |n| Int(n & all)) } else { x };
        let (a, b) = (bits(a, -1), bits(b, if op > 7 { 31 } else { -1 }));
        let text = |x: Operand| match x { Reg(r) => self.u(i, r), Int(n) => int(n) };
        let lazy = |x: Operand| matches!(x, Reg(r) if self.unboxed.contains(&self.webs.input[i][&r]));
        let numbers = (lazy(a) || lazy(b) || self.unboxed.contains(&self.webs.output[i][&dst])).then(|| {
            let need = [a, b].iter().map(|&x| match x { Reg(r) => self.need(i, r), Int(_) => String::new() }).collect::<String>();
            let x = ["p + q", "p - q", "p * q", "p / q", "aot_fmod(p, q)", "js_to_i32(p) & js_to_i32(q)", "js_to_i32(p) | js_to_i32(q)", "js_to_i32(p) ^ js_to_i32(q)",
                "(int32_t)((uint32_t)js_to_i32(p) << ((uint32_t)js_to_i32(q) & 31u))", "js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)", "(uint32_t)js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)", "p + q"][op as usize];
            (format!("{} && {}", self.number_of(i, a, "p"), self.number_of(i, b, "q")), self.number_to(i, dst, &format!("(double)({x})")), need)
        });
        let string = |x: Operand| matches!(x, Reg(r) if self.kind(i, r) & NUMBER == 0);
        let mask = |x: Operand| if let Reg(r) = x && op == 5 { kinds::constant(self.fa, &self.webs, self.webs.input[i][&r]).filter(|&n| kinds::of_int(n) == WIDE) } else { None };
        if let Some((x, n)) = mask(b).map(|n| (a, n)).or_else(|| mask(a).map(|n| (b, n))) && numbers.is_none() {
            let x_text = text(x);
            let slow = self.slow(i, &format!("ln_mask_slow($T, {x_text}, {n})"));
            let _ = writeln!(self.out, "{{ uint32_t v = ln_mask(vm, {x_text}, {n}); if (UNLIKELY(v == SV_EMPTY)) {slow} {} = v; }}", self.d(i, dst));
            return;
        }
        let masked = mask(b).map(|n| (a, n)).or_else(|| mask(a).map(|n| (b, n))).map(|(x, n)| format!("ln_mask(vm, {}, {n})", text(x)));
        let fast = fast.filter(|_| !string(a) && !string(b));
        let small = self.small(i, &[a, b].iter().filter_map(|&x| if let Reg(r) = x { Some(r) } else { None }).collect::<Vec<_>>());
        let number = |x: Operand| if let Reg(r) = x { self.kind(i, r) & !NUMBER == 0 } else { true };
        let missed = if op != ADD || number(a) || number(b) { "UNLIKELY(v == SV_EMPTY)" } else { "v == SV_EMPTY" };
        let nothing = |x: Operand| matches!(x, Reg(r) if op == ADD && self.only_text(self.webs.input[i][&r]).is_some_and(|s| s.raw.is_empty()));
        let same = [(a, b), (b, a)].into_iter().find(|&(x, _)| nothing(x)).map(|(_, x)| format!("(TAG({0}) == STAG_STRING ? {0} : SV_EMPTY)", text(x)));
        let (a, b) = (text(a), text(b));
        let (quick, call) = if op == ADD { (format!("lq_add({a}, {b})"), format!("ln_add_slow($T, {a}, {b})")) } else { (format!("lq_binop({op}u, {a}, {b})"), format!("ln_binop($T, {form}u, {a}, {b})")) };
        let slow = format!("if (UNLIKELY((v = {quick}) == SV_EMPTY)) {}", self.slow(i, &call));
        let fast = masked.or(same).unwrap_or_else(|| fast.map_or_else(|| "SV_EMPTY".to_owned(), |f| format!("{f}({a}, {b})")));
        if let Some((test, result, need)) = numbers {
            let _ = writeln!(self.out, "{{ {small}uint32_t v = {fast}; if (v == SV_EMPTY) {{ double p, q; if ({test}) {{ {result} }} else {{ {need}{slow} }} }} {} = v; }}", self.d(i, dst));
            return;
        }
        let _ = writeln!(self.out, "{{ {small}uint32_t v = {fast}; if ({missed}) {{ {slow} }} {} = v; }}", self.d(i, dst));
    }
    /// `call` always runs and its result goes to `dst`.
    fn always(&mut self, i: usize, dst: Option<u8>, call: &str) {
        let dst = dst.map_or_else(String::new, |r| format!("{} = v; ", self.d(i, r)));
        let _ = writeln!(self.out, "{{ uint32_t v; {} {dst}}}", self.slow(i, call));
    }
    /// `fast` runs first, and `call` when it returns SV_EMPTY.
    fn alloc(&mut self, i: usize, dst: u8, fast: &str, call: &str) {
        let _ = writeln!(self.out, "{{ uint32_t v = {fast}; if (UNLIKELY(v == SV_EMPTY)) {} {} = v; }}", self.slow(i, call), self.d(i, dst));
    }
    /// The same with a leaf between them.
    fn quick(&mut self, i: usize, dst: u8, fast: &str, leaf: &str, call: &str) {
        let _ = writeln!(self.out, "{{ uint32_t v = {fast}; if (UNLIKELY(v == SV_EMPTY) && UNLIKELY((v = {leaf}) == SV_EMPTY)) {} {} = v; }}", self.slow(i, call), self.d(i, dst));
    }
    /// `fast` is 0 when it leaves the store to `call`, and 2 when the store gave the object another shape.
    fn store(&mut self, i: usize, fast: &str, need: &str, call: &str) {
        let known = self.recheck(i);
        let known = if known.is_empty() { known } else { format!("else if (UNLIKELY(t == 2)) {{ {known}}} ") };
        let _ = writeln!(self.out, "{{ uint32_t v; int t = {fast}; if (UNLIKELY(t == 0)) {{ {need}{} }} {known}}}", self.slow(i, call));
    }
    /// Element `k` of the `n` arguments that the caller left below the slots.
    fn argument(&mut self, i: usize, dst: u8, n: &str, k: &str) {
        let slow = self.slow(i, &format!("ln_arg_slow($T, S, {n} >> 3, {k})"));
        let _ = writeln!(self.out, "{{ uint32_t v; if (LIKELY(({k} & 0x80000007u) == STAG_SMI && {k} < {n})) v = (S - ({n} >> 3) + ({k} >> 3))->v; else {slow} {} = v; }}", self.d(i, dst));
    }
    fn number(&mut self, i: usize, dst: u8, n: f64) {
        let d = self.d(i, dst);
        if let Some(smi) = smi(n) {
            let _ = writeln!(self.out, "{d} = {smi}u;");
            return;
        }
        let bits = crate::loop_opt::canonical_f64_bits(n);
        let web = self.webs.output[i][&dst];
        if self.unboxed.contains(&web) { let _ = writeln!(self.out, "d{web} = u64_to_f64(UINT64_C(0x{bits:x})); {d} = SV_EMPTY;"); return; }
        let next = self.consts.len();
        // The constants leave most of the root area to calls.
        if next >= 1 << 14 && !self.consts.contains_key(&bits) { return self.always(i, Some(dst), &format!("ln_box($T, u64_to_f64(UINT64_C(0x{bits:x})))")); }
        let k = *self.consts.entry(bits).or_insert(next);
        let _ = writeln!(self.out, "{{ uint32_t v = vm->lean_base[{k}]; if (UNLIKELY(v == 0)) {} {d} = v; }}", self.slow(i, &format!("ln_const($T, {k}u, UINT64_C(0x{bits:x}))")));
    }
    fn branch(&mut self, i: usize, cond: &str, target: usize) {
        let _ = writeln!(self.out, "if ({cond}) {}", self.jump(i, target));
    }
    /// `a === b` before instruction `i`. The name of a type is not worth making to compare it.
    fn strict_eq(&self, i: usize, a: u8, b: u8) -> String {
        self.type_test(i, a, b).or_else(|| self.type_test(i, b, a)).or_else(|| self.text_test(i, a, b)).or_else(|| self.text_test(i, b, a))
            .or_else(|| self.number_test(i, a, b)).or_else(|| self.number_test(i, b, a))
            .unwrap_or_else(|| if !kinds::is_deep(self.kind(i, a), self.kind(i, b)) { format!("({} == {})", self.u(i, a), self.u(i, b)) } else { format!("ln_seq(vm, {}, {})", self.u(i, a), self.u(i, b)) })
    }
    fn number_test(&self, i: usize, value: u8, number: u8) -> Option<String> {
        kinds::constant(self.fa, &self.webs, self.webs.input[i][&number]).filter(|&n| kinds::of_int(n) == SMALL).map(|n| self.seq_int(i, value, n))
    }
    fn seq_int(&self, i: usize, value: u8, n: i32) -> String {
        if self.kind(i, value) & WIDE == 0 { format!("({} == {})", self.u(i, value), int(n)) } else { format!("ln_seq_int(vm, {}, {})", self.u(i, value), int(n)) }
    }
    /// The result of a comparison `t`, which is 3 when a quiet one does not know it.
    fn truth(&self, i: usize, t: &str) -> String { if self.is_quiet(i) { format!("t == 3u ? SV_EMPTY : SVB({t})") } else { format!("SVB({t})") } }
    fn truthy(&self, i: usize, r: u8) -> String {
        let (kind, v) = (self.kind(i, r), self.u(i, r));
        if kind == BOOL { format!("({v} == SV_TRUE)") } else if kind == SMALL { format!("({v} != STAG_SMI)") } else { format!("ln_truthy(vm, {v}, {}u, {}u, {}u)", u8::from(kind & NUMBER != 0), u8::from(kind & STRING != 0), u8::from(kind & OTHER != 0)) }
    }
    /// The literal that `web` always holds.
    fn only_text(&self, web: usize) -> Option<ibex_bc::format::StringEntry<'_>> {
        let &[d] = self.webs.defs[web].as_slice() else { return None };
        if let Op::LoadStr { sid, .. } = self.fa.insts.get(d)?.op { self.prep.view.string_entry(sid) } else { None }
    }
    /// The position of the type that the literal in `web` names, or 10 for any other text, which no value matches.
    fn type_name(&self, web: usize) -> Option<usize> {
        let text = self.only_text(web)?;
        Some(["undefined", "object", "boolean", "number", "string", "symbol", "bigint", "function"].iter().position(|t| !text.is_two_byte && text.raw == t.as_bytes()).unwrap_or(10))
    }
    fn types(&self) -> BTreeMap<usize, BTreeSet<usize>> {
        let mut found: BTreeMap<usize, BTreeSet<usize>> = (0..self.webs.defs.len()).filter(|&w| self.again[w].is_none() && !self.webs.defs[w].is_empty()
            && self.webs.defs[w].iter().all(|&d| d != usize::MAX && matches!(self.fa.insts[d].op, Op::TypeOf { .. }))).map(|w| (w, BTreeSet::new())).collect();
        for (i, inst) in self.fa.insts.iter().enumerate() {
            if let Op::StrictEq { a, b, .. } | Op::StrictNeq { a, b, .. } | Op::JStrictEq { a, b, .. } | Op::JStrictNeq { a, b, .. } = inst.op {
                let (a, b) = (self.webs.input[i][&a], self.webs.input[i][&b]);
                for (value, name) in [(a, b), (b, a)] {
                    if let Some(names) = found.get_mut(&value) { if let Some(t) = self.type_name(name) { names.insert(t); } else { found.remove(&value); } }
                }
            } else { for r in op_use_def(inst.op, self.fa.meta.num_regs).0.iter() { found.remove(&self.webs.input[i].get(&r).copied().unwrap_or(usize::MAX)); } }
        }
        found
    }
    fn type_test(&self, i: usize, value: u8, name: u8) -> Option<String> {
        let (web, t) = (self.webs.input[i][&value], self.type_name(self.webs.input[i][&name])?);
        let names = self.types.get(&web)?;
        Some(format!("({} == {})", self.name(web), if names.len() == 1 { "SV_TRUE".to_owned() } else { int(t as i32) }))
    }
    /// A comparison with a literal reads only the other string.
    fn text_test(&self, i: usize, value: u8, text: u8) -> Option<String> {
        let s = self.only_text(self.webs.input[i][&text]).filter(|s| !s.is_two_byte && s.raw.len() <= 40)?;
        let n = s.raw.len();
        let head = s.raw.iter().take(8).rev().fold(0u64, |v, &c| v << 8 | u64::from(c)) << (64 - n.clamp(1, 8) * 8);
        let text: String = s.raw.iter().map(|c| format!("\\{c:03o}")).collect();
        Some(format!("ln_literal(vm, {}, {n}u, UINT64_C(0x{head:x}), \"{text}\")", self.u(i, value)))
    }
    /// Do only bitwise operators read the constant in `web`? They have it in their code.
    fn only_bits(&self, web: usize) -> bool {
        if kinds::bits(self.prep, self.fa, &self.webs, web).is_some() {
            return self.fa.insts.iter().zip(&self.webs.input).all(|(inst, input)| {
                matches!(inst.op, Op::BitAnd { .. } | Op::BitOr { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. })
                    || !op_use_def(inst.op, self.fa.meta.num_regs).0.iter().any(|r| input.get(&r) == Some(&web))
            });
        }
        kinds::constant(self.fa, &self.webs, web).is_some_and(|n| kinds::of_int(n) == WIDE)
            && self.fa.insts.iter().enumerate().all(|(i, inst)| {
                let input = &self.webs.input[i];
                if !op_use_def(inst.op, self.fa.meta.num_regs).0.iter().any(|r| input.get(&r) == Some(&web)) { return true; }
                let Op::BitAnd { dst, a, b } = inst.op else { return false };
                let (wa, wb) = (input[&a], input[&b]);
                wa != wb && !self.unboxed.contains(&self.webs.output[i][&dst]) && !self.unboxed.contains(&wa) && !self.unboxed.contains(&wb)
                    && (wb == web || !kinds::constant(self.fa, &self.webs, wb).is_some_and(|n| kinds::of_int(n) == WIDE))
            })
    }
    /// Is the string in `web` only compared, so that the generated code never reads it?
    fn only_compared(&self, web: usize) -> bool {
        (0..self.fa.insts.len()).all(|i| {
            let read = |r: u8| self.webs.input[i].get(&r) == Some(&web);
            match self.fa.insts[i].op {
                Op::StrictEq { a, b, .. } | Op::StrictNeq { a, b, .. } | Op::JStrictEq { a, b, .. } | Op::JStrictNeq { a, b, .. } if read(a) || read(b) => {
                    read(a) != read(b) && (self.type_test(i, a, b).or_else(|| self.type_test(i, b, a)).is_some()
                        || if self.text_test(i, a, b).is_some() { read(b) } else { self.text_test(i, b, a).is_some() && read(a) })
                }
                op => !op_use_def(op, self.fa.meta.num_regs).0.iter().any(read),
            }
        })
    }
    fn compare(&mut self, i: usize, op: u32, a: u8, b: u8) {
        let need = self.need(i, a) + &self.need(i, b);
        let test = if need.is_empty() { None } else { Some(format!("{} && {}", self.number_of(i, Reg(a), "p"), self.number_of(i, Reg(b), "q"))) };
        let small = self.small(i, &[a, b]);
        let (a, b) = (self.u(i, a), self.u(i, b));
        let slow = format!("if (UNLIKELY((t = lq_cmp({op}u, {a}, {b})) == 3u)) {}", self.slow_cond(i, &format!("ln_cmp_slow($T, {op}u, {a}, {b})")));
        if let Some(test) = test {
            let sign = ["<", "<=", ">", ">="][op as usize];
            let _ = write!(self.out, "{{ uint32_t t = ln_cmp({op}u, {a}, {b}); double p, q; if (t == 3u) {{ if ({test}) t = p {sign} q; else {{ {need}{slow} }} }} ");
            return;
        }
        let _ = write!(self.out, "{{ {small}uint32_t t = ln_cmp({op}u, {a}, {b}); if (UNLIKELY(t == 3u)) {slow} ");
    }

    /// The group of the object in `obj`, and the number of `key` there above its name.
    fn grouped(&self, i: usize, obj: u8, key: (u16, Part)) -> Option<(usize, usize)> {
        let g = self.group[self.webs.input[i][&obj]]?;
        Some((g, self.groups[g].fields.get(&key)? << 16 | usize::from(key.0)))
    }
    /// Find the view of group `g` for the object `o`, unless it is known.
    fn look(&self, i: usize, g: usize, o: &str) -> String {
        let knows = |fact: Fact| self.before[i].contains(&(g, fact));
        if knows(Fact::View) { return String::new(); }
        // An exact view of old can lack what a prototype has.
        if knows(Fact::Plan) { return format!("if (UNLIKELY(LN_VIEW(g{g})->g.key == 0)) {{ {}}} ", self.again_at(g, o)); }
        let look = format!("ln_look(vm, cage, {o}, &H[{g}], &G{g})");
        format!("g{g} = {}; b{g} = ln_cell(cage, {o}); ", if self.groups[g].is_planned() { format!("ln_marked({look})") } else { look })
    }
    /// The view of group `g` that code for any shape reads.
    fn view(&self, g: usize) -> String { if self.groups[g].is_planned() { format!("LN_VIEW(g{g})") } else { format!("g{g}") } }
    /// Access field `k` of group `g`, in the object `o`: `quick` when it is where the module guessed, and `any` for the view `w`.
    fn access(&self, i: usize, g: usize, k: usize, o: &str, quick: &str, any: &str) -> String {
        let knows = |fact: Fact| self.before[i].contains(&(g, fact));
        let base = format!("b{g} = ln_cell(cage, {o}); ");
        if self.groups[g].at[k] == 0 { return format!("{}LView *w = {}; {any}", self.look(i, g, o), self.view(g)); }
        if let Some(lk) = self.within && self.loops[lk].exact.contains(&g) {
            if knows(Fact::Plan) { return quick.to_owned(); }
            self.loops[lk].exits.borrow_mut().insert(i);
            if knows(Fact::May) {
                return format!("if (UNLIKELY(g{g} != NULL)) {{ if (UNLIKELY(!LN_EXACT_HIT({o}, b{g}, H[{g}].exact))) goto X{lk}_{i}; g{g} = NULL; }} {quick}");
            }
            return format!("if (UNLIKELY(!LN_EXACT_HIT({o}, b{g}, H[{g}].exact))) goto X{lk}_{i}; g{g} = NULL; {quick}");
        }
        let any = format!("LView *w = LN_VIEW(g{g}); {any}");
        if knows(Fact::Plan) { return format!("if (LIKELY(LN_EXACT(g{g}))) {{ {quick}}} else {{ {any}}} "); }
        let all = self.groups[g].all_planned();
        if all && knows(Fact::May) {
            return format!("if (LIKELY(LN_EXACT(g{g})) || (LIKELY(g{g} == (LView *)1) && LIKELY(LN_EXACT_HIT({o}, b{g}, H[{g}].exact)) && (g{g} = NULL, 1))) {{ {quick}}} else {{ if (g{g} == (LView *)1) {{ {}}} {any}}} ", self.again_at(g, o));
        }
        if knows(Fact::Seen) {
            if all && !self.may_used.contains(&g) { return format!("if (LIKELY(LN_SAME_EXACT({o}, b{g}, g{g}, H[{g}].exact))) {{ {quick}}} else {{ {}{any}}} ", self.again_at(g, o)); }
            if all { return format!("if (LIKELY(LN_EXACT_HIT({o}, b{g}, H[{g}].exact))) {{ g{g} = NULL; {quick}}} else {{ {}{any}}} ", self.again_at(g, o)); }
            return format!("if (LIKELY(LN_SAME({o}, g{g}))) {{ {base}{quick}}} else {{ {}{any}}} ", self.again_at(g, o));
        }
        let set_g = if all { format!("g{g} = NULL; ") } else { format!("g{g} = H[{g}].first; ") };
        format!("if (LIKELY(LN_EXACT_HIT({o}, b{g}, H[{g}].exact))) {{ {set_g}{quick}}} else {{ {}{any}}} ", self.again_at(g, o))
    }

    fn inst(&mut self, i: usize) {
        self.search(i);
        self.run(i);
        self.operation(i);
        for (first, run) in &self.runs {
            if run.puts[run.puts.len() - 1] != i { continue; }
            let _ = writeln!(self.out, "ln_run_learn(&R{first}, k{first}, {}, {}u); D_{first}: ;", self.first_site(run), run.puts.len());
        }
    }
    fn first_site(&self, run: &Run) -> String {
        let at = |i: usize| match self.fa.insts[i].op { Op::PutById { atom, ic, .. } => self.sites.iter().position(|s| *s == (self.body.origin(i), atom, ic)), _ => None };
        format!("&sites[{}]", at(run.puts[0]).expect("a site"))
    }
    /// All stores of a run at once, when it has built the same object before.
    fn run(&mut self, first: usize) {
        let Some(run) = self.runs.remove(&first) else { return };
        let sites = self.sites.len();
        for &i in &run.puts { if let Op::PutById { atom, ic, .. } = self.fa.insts[i].op { let _ = self.site(i, atom, ic); } }
        // The stores of a large function can share a site, and `ln_run_learn` reads one after another.
        if self.sites.len() != sites + run.puts.len() { return; }
        let o = self.name(run.web);
        let last = run.puts[run.puts.len() - 1];
        let _ = writeln!(self.out, "k{first} = TAG({o}) == 0 ? LH({o}) & LMASK : 1; if (LIKELY(k{first} == R{first}.g.key) && LIKELY(ln_young(vm, {o}))) {{ uint32_t p = {o} + R{first}.off;");
        for i in first..=last {
            if let Op::PutById { val, .. } = self.fa.insts[i].op {
                let k = run.puts.iter().position(|&p| p == i).expect("a store of the run");
                let _ = writeln!(self.out, "LF(p + {}u) = {};", k * 4, self.u(i, val));
            } else { self.operation(i); }
        }
        let _ = writeln!(self.out, "LH({o}) = (uint32_t)LH({o}) | ((uint64_t)R{first}.last << 32); {}goto D_{first}; }}", self.recheck(last));
        self.runs.insert(first, run);
    }

    #[allow(clippy::too_many_lines)]
    fn operation(&mut self, i: usize) {
        let pre = self.fa.insts[i].op.jump_target().is_some();
        if pre { for &g in &self.reset[i] { let _ = write!(self.out, "g{g} = (LView *)1; "); } }
        self.op_body(i);
        if !pre { for &g in &self.reset[i] { let _ = write!(self.out, "g{g} = (LView *)1; "); } }
    }
    fn op_body(&mut self, i: usize) {
        let inst = self.fa.insts[i].clone();
        let made = &self.webs.output[i];
        if !made.is_empty() && !matches!(inst.op, Op::IterNext { .. }) && made.values().all(|&w| self.again[w].is_some()) { return; }
        macro_rules! w { ($($t:tt)*) => {{ let _ = writeln!(self.out, $($t)*); }} }
        if let Some(&form) = self.body.forms.get(&i) && !matches!(form, Form::Quiet | Form::Method | Form::Literal(_)) { return self.form(i, form); }
        let boxed: BTreeSet<u8> = op_use_def(inst.op, self.fa.meta.num_regs).0.iter().filter(|r| self.webs.input[i].contains_key(r) && !self.reads_number(i, *r)).collect();
        for r in boxed { let need = self.need(i, r); self.out += &need; }
        match inst.op {
            Op::Mov { dst, src } if self.unboxed.contains(&self.webs.output[i][&dst]) && self.unboxed.contains(&self.webs.input[i][&src]) =>
                w!("{} = {}; d{} = d{};", self.d(i, dst), self.u(i, src), self.webs.output[i][&dst], self.webs.input[i][&src]),
            Op::Ret(r) if is_derived(self.fa) => { let x = self.u(i, r); w!("return LIKELY(TAG({x}) == 0) ? {x} : ln_no_instance(S, {x});"); }
            Op::RetUndef if is_derived(self.fa) => w!("return ln_no_instance(S, SV_UNDEFINED);"),
            Op::Ret(r) => w!("return {};", self.u(i, r)),
            Op::RetUndef => w!("return SV_UNDEFINED;"),
            Op::Mov { dst, src } => w!("{} = {};", self.d(i, dst), self.u(i, src)),
            Op::LoadUndef(d) => w!("{} = SV_UNDEFINED;", self.d(i, d)),
            Op::LoadNull(d) => w!("{} = SV_NULL;", self.d(i, d)),
            Op::LoadTrue(d) => w!("{} = SV_TRUE;", self.d(i, d)),
            Op::LoadFalse(d) => w!("{} = SV_FALSE;", self.d(i, d)),
            Op::LoadZero(d) => self.number(i, d, 0.0),
            Op::LoadI8 { dst, imm } => self.number(i, dst, f64::from(imm)),
            Op::LoadI32 { dst, .. } if self.only_bits(self.webs.output[i][&dst]) => {}
            Op::LoadI32 { dst, imm } => self.number(i, dst, f64::from(imm)),
            Op::LoadConstF64 { dst, .. } if self.only_bits(self.webs.output[i][&dst]) => {}
            Op::LoadConstF64 { dst, idx } => self.number(i, dst, self.prep.view.const_f64(idx).unwrap_or(f64::NAN)),
            Op::LoadStr { dst, .. } if self.is_unread(i, dst) || self.only_compared(self.webs.output[i][&dst]) => {}
            Op::LoadStr { dst, sid } => {
                let slow = self.slow(i, &format!("ln_str($T, {sid}u)"));
                w!("{{ uint32_t v = vm->mod_strings[{sid}u] | STAG_STRING; if (UNLIKELY(v == STAG_STRING)) {slow} {} = v; }}", self.d(i, dst));
            }
            Op::LoadGlobal(d) => w!("{} = vm->global_obj;", self.d(i, d)),
            Op::LoadThis(d) => w!("{} = {};", self.d(i, d), self.context(TV)),

            Op::Add { dst, a, b } => self.binop(i, dst, Some("ln_add"), ADD, Reg(a), Reg(b)),
            Op::AddN { dst, a, b } => self.binop(i, dst, Some("ln_add"), 0, Reg(a), Reg(b)),
            Op::Sub { dst, a, b } | Op::SubN { dst, a, b } => self.binop(i, dst, Some("ln_sub"), 1, Reg(a), Reg(b)),
            Op::Mul { dst, a, b } | Op::MulN { dst, a, b } => self.binop(i, dst, Some("ln_mul"), 2, Reg(a), Reg(b)),
            Op::Div { dst, a, b } | Op::DivN { dst, a, b } => self.binop(i, dst, None, 3, Reg(a), Reg(b)),
            Op::Mod { dst, a, b } => self.binop(i, dst, Some("ln_mod"), 4, Reg(a), Reg(b)),
            Op::BitAnd { dst, a, b } => self.binop(i, dst, Some("ln_and"), 5, Reg(a), Reg(b)),
            Op::BitOr { dst, a, b } => self.binop(i, dst, Some("ln_or"), 6, Reg(a), Reg(b)),
            Op::BitXor { dst, a, b } => self.binop(i, dst, Some("ln_xor"), 7, Reg(a), Reg(b)),
            Op::Shl { dst, a, b } => self.binop(i, dst, Some("ln_shl"), 8, Reg(a), Reg(b)),
            Op::Shr { dst, a, b } => self.binop(i, dst, Some("ln_shr"), 9, Reg(a), Reg(b)),
            Op::UShr { dst, a, b } => self.binop(i, dst, Some("ln_ushr"), 10, Reg(a), Reg(b)),
            Op::AddI8N { dst, src, imm } => self.binop(i, dst, Some("ln_add"), 0, Reg(src), Int(i32::from(imm))),
            Op::BitAndI8N { dst, src, imm } => self.binop(i, dst, Some("ln_and"), 5, Reg(src), Int(i32::from(imm))),
            Op::BitAndU16N { dst, src, imm } => self.binop(i, dst, Some("ln_and"), 5, Reg(src), Int(i32::from(imm))),
            Op::ShlI8 { dst, src, imm } => self.binop(i, dst, Some("ln_shl"), 8, Reg(src), Int(i32::from(imm & 31))),
            Op::ShrI8 { dst, src, imm } => self.binop(i, dst, Some("ln_shr"), 9, Reg(src), Int(i32::from(imm & 31))),
            Op::UShrI8 { dst, src, imm } => self.binop(i, dst, Some("ln_ushr"), 10, Reg(src), Int(i32::from(imm & 31))),
            Op::Neg { dst, src } if self.unboxed.contains(&self.webs.output[i][&dst]) || self.unboxed.contains(&self.webs.input[i][&src]) => {
                let (test, need) = (self.number_of(i, Reg(src), "p"), self.need(i, src));
                let slow = self.slow(i, &format!("ln_unop($T, 0u, {})", self.u(i, src)));
                w!("{{ uint32_t v = SV_EMPTY; double p; if ({test}) {{ {} }} else {{ {need}{slow} }} {} = v; }}", self.number_to(i, dst, "-p"), self.d(i, dst));
            }
            Op::Neg { dst, src } => { let a = self.u(i, src); self.always(i, Some(dst), &format!("ln_unop($T, 0u, {a})")); }
            Op::BitNot { dst, src } => {
                let a = self.u(i, src);
                self.alloc(i, dst, &format!("LIKELY(TAG({a}) == STAG_SMI) ? {a} ^ ~7u : SV_EMPTY"), &format!("ln_unop($T, 1u, {a})"));
            }
            Op::IncDec { dst, old, delta } => {
                let a = self.u(i, old);
                self.alloc(i, dst, &format!("ln_add({a}, {})", int(delta)), &format!("ln_incdec($T, {a}, {delta})"));
            }
            Op::Not { dst, src } => w!("{} = SVB(!{});", self.d(i, dst), self.truthy(i, src)),
            Op::TypeOf { dst, src } if let Some(names) = self.types.get(&self.webs.output[i][&dst]) => match names.first() {
                Some(t) if names.len() == 1 => w!("{} = SVB(ln_typeof(vm, cage, {}, {t}u));", self.d(i, dst), self.u(i, src)),
                _ => w!("{} = ln_type(vm, cage, {});", self.d(i, dst), self.u(i, src)),
            },
            Op::TypeOf { dst, src } => w!("{} = ln_typeof_val({});", self.d(i, dst), self.u(i, src)),

            Op::Eq { dst, a, b } | Op::Neq { dst, a, b } => {
                let (a, b, not) = (self.u(i, a), self.u(i, b), u32::from(matches!(inst.op, Op::Neq { .. })));
                let slow = self.slow_cond(i, &format!("ln_eq_slow($T, {a}, {b})"));
                w!("{{ uint32_t t = ln_eq({a}, {b}); if (UNLIKELY(t == 3u)) {slow} {} = {}; }}", self.d(i, dst), self.truth(i, &format!("t ^ {not}u")));
            }
            Op::StrictEq { dst, a, b } => w!("{} = SVB({});", self.d(i, dst), self.strict_eq(i, a, b)),
            Op::StrictNeq { dst, a, b } => w!("{} = SVB(!{});", self.d(i, dst), self.strict_eq(i, a, b)),
            Op::Lt { dst, a, b } | Op::Le { dst, a, b } | Op::Gt { dst, a, b } | Op::Ge { dst, a, b } => {
                let op = match inst.op { Op::Lt { .. } => 0, Op::Le { .. } => 1, Op::Gt { .. } => 2, _ => 3 };
                self.compare(i, op, a, b);
                w!("{} = {}; }}", self.d(i, dst), self.truth(i, "t"));
            }
            Op::Jmp { target } | Op::Jmp32 { target } => w!("{}", self.jump(i, target)),
            Op::JTrue { cond, target } => self.branch(i, &self.truthy(i, cond), target),
            Op::JFalse { cond, target } => self.branch(i, &format!("!{}", self.truthy(i, cond)), target),
            Op::JNullish { cond, target } => self.branch(i, &format!("ln_no_object({})", self.u(i, cond)), target),
            Op::JNotNullish { cond, target } => self.branch(i, &format!("!ln_no_object({})", self.u(i, cond)), target),
            Op::JTypeOf { src, tag, target } => self.branch(i, &format!("ln_typeof(vm, cage, {}, {tag}u)", self.u(i, src)), target),
            Op::JLess { a, b, target } | Op::JLessN { a, b, target } | Op::JLeN { a, b, target } => {
                self.compare(i, u32::from(matches!(inst.op, Op::JLeN { .. })), a, b);
                w!("if (t) {} }}", self.jump(i, target));
            }
            Op::JStrictEq { a, b, target } => self.branch(i, &self.strict_eq(i, a, b), target),
            Op::JStrictNeq { a, b, target } => self.branch(i, &format!("!{}", self.strict_eq(i, a, b)), target),
            Op::JStrictEqI8 { a, imm, target } => self.branch(i, &self.seq_int(i, a, imm.into()), target),
            Op::JStrictNeqI8 { a, imm, target } => self.branch(i, &format!("!{}", self.seq_int(i, a, imm.into())), target),
            Op::IncAndJLessN { ra, rb, target } => {
                let (a, b, d) = (self.u(i, ra), self.u(i, rb), self.d(i, ra));
                let slow = self.slow_cond(i, &format!("ln_incjl($T, {a}, {b}, &v)"));
                w!("{{ uint32_t v = ln_add({a}, {}), t = v == SV_EMPTY ? 3u : ln_cmp(0u, v, {b}); if (UNLIKELY(t == 3u)) {slow} {d} = v; if (t) {} }}", int(1), self.jump(i, target));
            }

            Op::NewObject { dst, .. } if let Some(&Form::Literal(k)) = self.body.forms.get(&i) => {
                let (cap, count) = (self.capacity(i).unwrap_or(0), self.body.literals[k].len());
                self.alloc(i, dst, &format!("ln_new_known(&L{k}, {}u)", (cap << 16) | count), &format!("ln_new_known_slow($T, &L{k}, {cap}u, {count}u)"));
            }
            Op::NewObject { dst, cap } => {
                let c = cap.max(4);
                self.alloc(i, dst, &format!("ln_new_object({c}u)"), &format!("ln_new_object_slow($T, {c}u)"));
            }
            Op::NewObjectWithBuffer { dst, tid } => self.alloc(i, dst, &format!("ln_new_literal(vm, cage, {tid}u, {}u)", self.capacity(i).unwrap_or(0)), &format!("ln_new_literal_slow($T, {tid}u)")),
            Op::NewObjectWithProto { dst, proto, cap } => { let p = self.u(i, proto); self.always(i, Some(dst), &format!("ln_new_with_proto($T, {p}, {cap}u)")); }
            Op::NewArray { dst, .. } if self.spreads.contains_key(&i) => w!("{} = SV_UNDEFINED;", self.d(i, dst)),
            Op::NewArray { dst, cap } => {
                let room = if cap == 0 { 8 } else { u32::from(cap).next_multiple_of(4) };
                self.alloc(i, dst, &format!("lq_new_array({room}u)"), &format!("ln_new_array($T, {room}u)"));
            }
            Op::NewArrayWithBuffer { dst, tid } if empty(self.prep, tid) => self.alloc(i, dst, "lq_new_array(8u)", "ln_new_array($T, 8u)"),
            Op::NewArrayWithBuffer { dst, tid } => self.always(i, Some(dst), &format!("ln_new_array_buf($T, {tid}u)")),
            Op::NewCell { dst, src } => {
                let v = self.u(i, src);
                self.alloc(i, dst, &format!("ln_new_cell(vm, cage, {v})"), &format!("ln_new_cell_slow($T, {v})"));
            }
            Op::NewClosure { dst, fn_id, nuv } => self.alloc(i, dst, &format!("ln_new_closure({fn_id}u, {nuv}u, SV_UNDEFINED)"), &format!("ln_new_closure_slow($T, {fn_id}u, {nuv}u, SV_UNDEFINED)")),
            Op::NewClosure1 { dst, fn_id, uv } => {
                let v = self.u(i, uv);
                self.alloc(i, dst, &format!("ln_new_closure({fn_id}u, 1u, {v})"), &format!("ln_new_closure_slow($T, {fn_id}u, 1u, {v})"));
            }
            Op::GetById { dst, obj, atom, ic } => {
                let is_meth = self.body.forms.get(&i) == Some(&Form::Method);
                let (site, o) = (self.site(i, atom, ic), self.u(i, obj));
                let get = if is_meth { "ln_get_method" } else { "ln_get" };
                let slow = self.slow(i, &format!("{get}($T, {o}, {site})"));
                let method = self.called.contains(&self.webs.output[i][&dst]);
                // A site that holds nothing for a key knows that `ln_get` has it.
                let known = if method { format!("{{ if (UNLIKELY(ln_special(v = ln_either(cage, LN_CELL({o}), ({site})->off, &({site})->val))) && UNLIKELY((v = ln_resolve({o}, v)) == SV_EMPTY)) goto away; }}") }
                    else { format!("{{ int32_t f = (int32_t)({site})->off; if (LIKELY(f > 0)) v = ln_slot(LN_CELL({o}), (uint32_t)f); else if (f < 0 && LIKELY((v = ln_ov_cell(cage, LN_CELL({o}), (uint32_t)f)) != SV_EMPTY)) {{}} else if (UNLIKELY((v = ln_known_val({o}, {site})) == SV_EMPTY)) goto away; }}") };
                if let Some((first, admit)) = self.read_method(atom, &o) {
                    w!("{{ __label__ away; uint32_t v; if ({first}) {{}} else {{ if (LIKELY(ln_knows(cage, {o}, {site}))) {known} else if (UNLIKELY((v = ln_peek({o}, {site})) == SV_EMPTY)) {{ away: {slow} }} {admit} }} {} = v; }}", self.d(i, dst));
                    return;
                }
                if let Some((g, field)) = self.grouped(i, obj, (atom, Part::Read)) {
                    let k = field >> 16;
                    let miss = if is_meth { "ln_part_miss_method" } else { "ln_part_miss" };
                    let other = format!("&& UNLIKELY((v = {miss}({o}, w, {field}u)) == SV_EMPTY)) {slow} ");
                    let any = if method { format!("v = ln_either(cage, b{g}, LN_PART(w, {k}u).off, &LN_PART(w, {k}u).val); if (UNLIKELY(ln_special(v)) {other}") }
                        else { format!("int32_t f = (int32_t)LN_PART(w, {k}u).off; if (LIKELY(f > 0)) v = ln_slot(b{g}, (uint32_t)f); else if (f < 0 && LIKELY((v = ln_ov_cell(cage, b{g}, (uint32_t)f)) != SV_EMPTY)) {{}} else if (UNLIKELY(ln_special(v = LN_PART(w, {k}u).val)) {other}") };
                    w!("{{ uint32_t v; {}{} = v; }}", self.access(i, g, k, &o, &format!("v = ln_slot(b{g}, {}u); ", self.groups[g].at[k]), &any), self.d(i, dst));
                    return;
                }
                let peek = if is_meth { "ln_peek_method" } else if matches!(calls::named(self.prep, atom), Some(b"size" | b"buffer" | b"byteLength" | b"byteOffset" | b"lastIndex")) { "ln_peek_rare" } else { "ln_peek" };
                w!("{{ __label__ away; uint32_t v; if (LIKELY(ln_knows(cage, {o}, {site}))) {known} else if (UNLIKELY((v = {peek}({o}, {site})) == SV_EMPTY)) {{ away: {slow} }} {} = v; }}", self.d(i, dst));
            }
            Op::PutById { obj, val, atom, ic } => {
                let (site, o, x) = (self.site(i, atom, ic), self.u(i, obj), self.u(i, val));
                let (slow, known) = (self.slow(i, &format!("ln_put($T, {o}, {x}, {site})")), self.recheck(i));
                if let Some((g, field)) = self.grouped(i, obj, (atom, Part::Store)) {
                    let barrier = if self.plain.contains(&i) || self.before[i].contains(&(g, Fact::Kept)) { String::new() } else { format!("ln_remember_obj(vm, {o}, b{g}); ") };
                    let k = field >> 16;
                    let any = if self.groups[g].at[k] != 0 {
                        let tail = if known.is_empty() { String::new() } else { format!("else if (UNLIKELY(t == 2)) {{ {known}}} ") };
                        format!("uint32_t v; int t = ln_part_put({o}, {x}, w, {field}u); if (UNLIKELY(t == 0)) {slow} {tail}")
                    } else {
                        format!("uint32_t v, f = LN_PART(w, {k}u).off, to = LN_PART(w, {k}u).val; if (LIKELY(f != 0)) {{ LN_AT(b{g}, f) = {x}; {barrier}if (UNLIKELY(to != 0)) {{ LH({o}) = (uint32_t)LH({o}) | ((uint64_t)to << 32); {known}}} }} else if (ln_poke_in({o}, {x}, w, {field}u)) {{ {known}}} else {slow} ")
                    };
                    w!("{{ {}}}", self.access(i, g, k, &o, &format!("LN_AT(b{g}, {}u) = {x}; {barrier}", self.groups[g].at[k]), &any));
                    return;
                }
                // Another name can hold the same object, whose shape changes here.
                let known = if known.is_empty() { known } else { format!("else if (UNLIKELY(t == 2)) {{ {known}}} ") };
                let array = if is_length(self.prep, atom) { format!("if (UNLIKELY(!lq_set_length({o}, {x}))) ") } else { String::new() };
                w!("{array}{{ uint32_t v; int t = ln_put_hit(vm, cage, {o}, {x}, {site}); if (UNLIKELY(t == 0)) t = ln_poke({o}, {x}, {site}); if (UNLIKELY(t == 0)) {slow} {known}}}");
            }
            Op::GetGlobalById { dst, atom, ic } => { let site = self.site(i, atom, ic); self.alloc(i, dst, &format!("ln_global(vm, cage, {site})"), &format!("ln_gget($T, {site})")); }
            Op::PutGlobalById { val, atom, ic } => { let (site, x) = (self.site(i, atom, ic), self.u(i, val)); self.always(i, None, &format!("ln_put_global($T, {x}, {site})")); }
            Op::GetByVal { dst, obj, key } => {
                let (o, k) = (self.u(i, obj), self.u(i, key));
                if self.flat.contains(&self.webs.input[i][&obj]) { return self.argument(i, dst, &o, &k); }
                let web = self.webs.output[i][&dst];
                if self.unboxed.contains(&web) {
                    let slow = self.slow(i, &format!("ln_gbv($T, {o}, {k})"));
                    w!("{{ uint32_t v = ln_at(cage, {o}, {k}); if (v == SV_EMPTY) {{ uint64_t w = ln_number_at(vm, {o}, {k}); if (w < FIRST_TAG_BITS) d{web} = u64_to_f64(w); else {slow} }} {} = v; }}", self.d(i, dst));
                    return;
                }
                self.out += &self.small(i, &[key]);
                let obj_w = self.webs.input[i][&obj];
                let key_w = self.webs.input[i][&key];
                if self.for_in_flat.contains(&obj_w) {
                    w!("fj{obj_w} = ({k} & 0x80000007u) == STAG_SMI ? (uint64_t)({k} >> 3) : ~(uint64_t)0;");
                }
                let fast = if let Some(&kw) = self.for_in_direct.get(&key_w) {
                    format!("LIKELY(TAG({k}) == STAG_STRING) && LIKELY(TAG({o}) == 0) && LIKELY(LH({o}) == fh{kw}) && LIKELY(fj{kw} < ((uint32_t)fh{kw} >> 16)) ? LF({o} + OFF_OBJ_SLOTS + (uint32_t)fj{kw} * 4u) : SV_EMPTY")
                } else if self.kind(i, key) & NUMBER == 0 || self.for_in_key.contains_key(&key_w) {
                    "SV_EMPTY".to_owned()
                } else {
                    format!("ln_at(cage, {o}, {k})")
                };
                let leaf = if self.kind(i, key) & !NUMBER == 0 { "ln_at_index" } else { "lq_at" };
                self.quick(i, dst, &fast, &format!("{leaf}({o}, {k})"), &format!("ln_gbv_slow($T, {o}, {k})"));
            }
            Op::GetByIdx { dst, obj, idx } => {
                let o = self.u(i, obj);
                let web = self.webs.input[i][&obj];
                if self.flat.contains(&web) { return self.argument(i, dst, &o, &int(idx)); }
                if self.targets.variable(self.prep, self.body, &self.webs, web, idx) {
                    let v = format!("ln_variable(vm, cage, {o}, {}u)", usize::from(idx) * 4);
                    if self.is_quiet(i) { w!("{} = LIKELY({o} != SV_UNDEFINED) ? {v} : SV_EMPTY;", self.d(i, dst)); return; }
                    w!("if (UNLIKELY({o} == SV_UNDEFINED)) {} {} = {v};", self.fails(i, &format!("ln_gbv_slow($T, {o}, {})", int(idx))), self.d(i, dst));
                    return;
                }
                self.quick(i, dst, &format!("ln_elem(cage, {o}, {idx}u)"), &format!("ln_at_index({o}, {})", int(idx)), &format!("ln_gbv_slow($T, {o}, {})", int(idx)));
            }
            Op::PutByVal { obj, key, val } if self.unboxed.contains(&self.webs.input[i][&val]) => {
                let (o, k, x, web) = (self.u(i, obj), self.u(i, key), self.u(i, val), self.webs.input[i][&val]);
                let fast = format!("{x} != SV_EMPTY ? lq_set({o}, {k}, {x}) : ln_put_number({o}, {k}, d{web})");
                self.store(i, &fast, &self.need(i, val), &format!("ln_pbv($T, {o}, {k}, {x})"));
            }
            Op::PutByVal { obj, key, val } => { let (o, k, x) = (self.u(i, obj), self.u(i, key), self.u(i, val)); self.store(i, &format!("lq_set({o}, {k}, {x})"), "", &format!("ln_pbv($T, {o}, {k}, {x})")); }
            Op::PutByIdx { obj, val, idx } => {
                let (o, x) = (self.u(i, obj), self.u(i, val));
                if self.targets.variable(self.prep, self.body, &self.webs, self.webs.input[i][&obj], idx) {
                    let slow = self.slow(i, &format!("ln_pbv($T, {o}, {}, {x})", int(idx)));
                    w!("if (UNLIKELY(!ln_set_variable(vm, cage, {o}, {}u, {x}))) {{ uint32_t v; {slow} }}", usize::from(idx) * 4);
                    return;
                }
                self.store(i, &format!("lq_set({o}, {}, {x})", int(idx)), "", &format!("ln_pbv($T, {o}, {}, {x})", int(idx)));
            }
            Op::ArrayPush { arr, val } => {
                let (o, x) = (self.u(i, arr), self.u(i, val));
                let slow = self.slow(i, &format!("ln_push($T, {o}, {x})"));
                w!("if (UNLIKELY(lq_extend({o}, {x}) == SV_EMPTY)) {{ uint32_t v; {slow} }}");
            }
            Op::GetLength { dst, obj } if self.flat.contains(&self.webs.input[i][&obj]) => w!("{} = {};", self.d(i, dst), self.u(i, obj)),
            Op::GetLength { dst, obj } => { let o = self.u(i, obj); self.alloc(i, dst, &format!("ln_len(cage, {o})"), &format!("ln_len_slow($T, {o})")); }
            // Nothing can collect before the object is complete, and an old one is remembered from the start.
            Op::PutOwnBySlot { obj, slot, val } if self.in_literal(i, obj)
                || (self.webs.defs[self.webs.input[i][&obj]].iter().all(|&d| self.capacity(d).is_some_and(|cap| usize::from(slot) < cap))
                    && self.is_fresh(i, obj, |op| matches!(op, Op::NewObjectWithBuffer { .. }))) =>
                w!("LF({} + {}u) = {};", self.u(i, obj), 16 + usize::from(slot) * 4, self.u(i, val)),
            // The literal is still under construction, so it is an ordinary object with room for its fields.
            Op::PutOwnBySlot { obj, slot, val } if self.webs.defs[self.webs.input[i][&obj]].iter().all(|&d| self.capacity(d).is_some_and(|cap| usize::from(slot) < cap)) => {
                w!("ln_store(vm, cage, {}, {}u, {});", self.u(i, obj), 16 + usize::from(slot) * 4, self.u(i, val));
            }
            Op::PutOwnBySlot { obj, slot, val } => {
                let (o, x) = (self.u(i, obj), self.u(i, val));
                let slow = self.slow(i, &format!("ln_own_slot($T, {o}, {slot}u, {x})"));
                w!("{{ uint32_t v, h = TAG({o}) == 0 ? (uint32_t)LH({o}) : 0; if (LIKELY((h & (0xffu | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO)) == CELL_OBJECT && {slot}u < (h >> 16))) ln_store(vm, cage, {o}, {}u, {x}); else {slow} }}", 16 + usize::from(slot) * 4);
            }
            Op::DeleteById { dst, obj, atom } => { let o = self.u(i, obj); self.always(i, Some(dst), &format!("ln_delete_id($T, {o}, {atom}u)")); }
            Op::DeleteByVal { dst, obj, key } => { let (o, k) = (self.u(i, obj), self.u(i, key)); self.always(i, Some(dst), &format!("ln_delete($T, {o}, {k})")); }
            Op::DefineOwn { obj, key, val, flags: PLAIN } => { let (o, k, x) = (self.u(i, obj), self.u(i, key), self.u(i, val)); self.store(i, &format!("lq_define({o}, {k}, {x})"), "", &format!("ln_define($T, {o}, {k}, {x}, {PLAIN}u)")); }
            Op::DefineOwn { obj, key, val, flags } => { let (o, k, x) = (self.u(i, obj), self.u(i, key), self.u(i, val)); self.always(i, None, &format!("ln_define($T, {o}, {k}, {x}, {flags}u)")); }
            Op::InstanceOf { dst, lhs, rhs } => { let (a, b) = (self.u(i, lhs), self.u(i, rhs)); self.alloc(i, dst, &format!("lq_instanceof({a}, {b})"), &format!("ln_instanceof($T, {a}, {b})")); }
            Op::In { dst, key, obj } => {
                let (k, o) = (self.u(i, key), self.u(i, obj));
                let fast = if let Some(&kw) = self.for_in_key.get(&self.webs.input[i][&key]) {
                    format!("LIKELY(TAG({k}) == STAG_STRING) && LIKELY(TAG({o}) == 0) && LIKELY(LH({o}) == kh{kw}) ? SV_TRUE : lq_in({o}, {k})")
                } else if self.kind(i, key) & !NUMBER == 0 {
                    format!("ln_at(cage, {o}, {k}) != SV_EMPTY ? SV_TRUE : SV_EMPTY")
                } else { format!("lq_in({o}, {k})") };
                self.alloc(i, dst, &fast, &format!("ln_in($T, {k}, {o})"));
            }

            Op::SetClosureUpval { cl, idx, val } if self.is_fresh(i, cl, |op| matches!(op, Op::NewClosure { .. } | Op::NewClosure1 { .. })) =>
                w!("LC({} + {}u) = {};", self.u(i, cl), 24 + usize::from(idx) * 4, self.u(i, val)),
            Op::SetClosureUpval { cl, idx, val } => w!("ln_capture(vm, cage, {}, {}u, {});", self.u(i, cl), 24 + usize::from(idx) * 4, self.u(i, val)),
            Op::GetUpval { dst, idx } => w!("{} = LC({} + {}u);", self.d(i, dst), self.context(CL), 24 + usize::from(idx) * 4),
            Op::GetUpvals { dst, start, count } => {
                for k in 0..count {
                    if self.again[self.webs.output[i][&(dst + k)]].is_none() { w!("{} = LC({} + {}u);", self.d(i, dst + k), self.context(CL), 24 + usize::from(start + k) * 4); }
                }
            }
            Op::LoadCell { dst, cell } => w!("{} = LF({} - STAG_CELL + 8u);", self.d(i, dst), self.u(i, cell)),
            Op::StoreCell { cell, val } => {
                if self.kind(i, val) & !(UNDEFINED | NULL | BOOL | SMALL) == 0 { w!("LF({} - STAG_CELL + 8u) = {};", self.u(i, cell), self.u(i, val)); }
                else { w!("ln_store_cell(vm, cage, {} - STAG_CELL, {});", self.u(i, cell), self.u(i, val)); }
            }

            Op::Call { dst, base, argc } => { let args: Vec<u8> = (0..argc).map(|k| base + 2 + k).collect(); self.call(i, dst, base, Some(base + 1), &args); }
            Op::Call0 { dst, callee } => self.call(i, dst, callee, None, &[]),
            Op::Call1 { dst, callee, a0 } => self.call(i, dst, callee, None, &[a0]),
            Op::Call2 { dst, callee, a0, a1 } => self.call(i, dst, callee, None, &[a0, a1]),
            Op::Call3 { dst, callee, a0, a1, a2 } => self.call(i, dst, callee, None, &[a0, a1, a2]),
            Op::CallThis0 { dst, callee, this_r } => self.call(i, dst, callee, Some(this_r), &[]),
            Op::CallThis1 { dst, callee, this_r, a0 } => self.call(i, dst, callee, Some(this_r), &[a0]),
            Op::CallThis2 { dst, callee, this_r, a0, a1 } => self.call(i, dst, callee, Some(this_r), &[a0, a1]),
            Op::CallProp0 { dst, obj, atom, ic } => self.call_prop(i, dst, obj, atom, ic, &[]),
            Op::CallProp1 { dst, obj, a0, atom, ic } => self.call_prop(i, dst, obj, atom, ic, &[a0]),
            Op::CallProp2 { dst, obj, a0, a1, atom, ic } => self.call_prop(i, dst, obj, atom, ic, &[a0, a1]),
            Op::Construct { dst, base, argc } => self.construct(i, dst, base, argc),
            Op::CallBuiltin { base, .. } if self.spreads.values().any(|&fill| fill == i) => {
                let (copy, list) = (self.u(i, base), self.u(i, base + 1));
                // The runtime charges for a copy of more elements.
                w!("{{ uint32_t v = {list}; if (UNLIKELY(ln_plain_array(vm, v, SV_TRUE) != SV_TRUE) || UNLIKELY(LH(v) >> 32 > 1023u)) {} {copy} = v; }}", self.slow(i, &format!("ln_listed($T, {list})")));
            }
            Op::CallBuiltin { dst, bid, base, argc } => {
                if let Some(c) = crate::filtered_copy::find(self.fa, &self.prep.view, i) {
                    let ids: String = c.excluded.iter().map(|id| format!("{id}, ")).collect();
                    let method = match c.method {
                        Method::Value(r) => self.u(i, r).to_string(),
                        Method::Cell(r) => format!("LF({} - STAG_CELL + 8u)", self.u(i, r)),
                        Method::Element(r, k) => format!("ln_elem(cage, {}, {k}u)", self.u(i, r)),
                    };
                    let site = u64::from(self.fa.fn_id) << 32 | self.body.at[i] as u64;
                    let args = format!("&plans, {}, {}, {method}", self.u(i, c.source), self.u(i, c.dest));
                    // An array on the stack would make the compiler guard the whole function.
                    w!("{{ static const uint32_t excluded[] = {{ {ids}0 }}; static LCopy plans = {{ .site = UINT64_C({site}), .excluded = excluded, .count = {}u }}; if (LIKELY({} == {}) && (LIKELY(lq_copy({args})) || ln_copy({args}))) {{ {}{} }} }}",
                        c.excluded.len(), self.u(i, c.argument), self.u(i, c.source), self.recheck(i), self.jump(i, c.after));
                }
                let args: Vec<String> = (0..argc).map(|k| self.u(i, base + k)).collect();
                let call = format!("({}ln_builtin($T + {argc}, {bid}u, &($T)->v, {argc}u))", in_slots(&args));
                match (bid, args.first()) {
                    // A property key, the operand of a spread and the keys of a loop.
                    (549, Some(a)) => self.alloc(i, dst, &format!("LIKELY(TAG({a}) != 0) ? {a} : SV_EMPTY"), &call),
                    (14, Some(a)) if argc == 1 => self.alloc(i, dst, &format!("LIKELY(TAG({a}) == 0) ? {a} : SV_EMPTY"), &call),
                    (568, Some(a)) if self.for_in_arrays.contains(&self.webs.output[i][&dst]) => {
                        let kw = self.webs.output[i][&dst];
                        let slow = self.slow(i, &call);
                        let flat_set = if self.for_in_flat.contains(&kw) { format!(" fh{kw} = ln_flat_hdr(vm, {a});") } else { String::new() };
                        let flat_clr = if self.for_in_flat.contains(&kw) { format!(" fh{kw} = 0;") } else { String::new() };
                        w!("{{ uint32_t v = lq_for_in({a}); if (LIKELY(v != SV_EMPTY)) {{ kh{kw} = LH({a});{flat_set} }} else {{ kh{kw} = 0;{flat_clr} {slow} }} {} = v; }}", self.d(i, dst));
                    }
                    (568, Some(a)) => self.alloc(i, dst, &format!("lq_for_in({a})"), &call),
                    // A regular expression, and the test of one that nothing else sees.
                    (170, Some(a)) if argc == 2 => self.alloc(i, dst, &format!("lq_literal({a}, {})", args[1]), &call),
                    (410, Some(a)) if argc == 3 => self.alloc(i, dst, &format!("lq_test_literal({a}, {}, {})", args[1], args[2]), &call),
                    (GENERATOR, Some(a)) => self.always(i, Some(dst), &format!("ln_generator($T, {a}, {})", self.context(CL))),
                    (SUPER, Some(a)) if !is_derived(self.fa) || is_undefined(self.fa, i, base + 1) => self.alloc(i, dst, &format!("ln_proto(cage, {a})"), &call),
                    (SUPER | SUPER_SPREAD, _) => self.always(i, Some(dst), &format!("({}ln_super($T + {argc}, S[-1].v, {bid}u, &($T)->v, {argc}u))", in_slots(&args))),
                    (408, Some(a)) => self.alloc(i, dst, &format!("ln_plain_array(vm, {a}, {})", args.get(1).map_or("SV_UNDEFINED", String::as_str)), &call),
                    (402, Some(a)) if argc > 1 => self.alloc(i, dst, &format!("lq_private({a}, {})", args[1]), &call),
                    _ => self.always(i, Some(dst), &call),
                }
            }
            Op::Throw(r) => w!("ln_throw({}); {}", self.u(i, r), self.throw(i)),
            Op::ThrowError { kind, msg } => self.always(i, None, &format!("ln_throw_error($T, {kind}u, {msg}u)")),
            Op::RequireObject { src } => {
                let slow = self.slow(i, "ln_require($T)");
                w!("if (UNLIKELY(ln_no_object({}))) {{ uint32_t v; {slow} }}", self.u(i, src));
            }
            Op::IterOpen { dst, src } => {
                let (x, w) = (self.u(i, src), self.webs.output[i][&dst]);
                self.always(i, Some(dst), &format!("ln_iter_open($T, {x})"));
                if self.steps.contains(&w) { w!("e{w}.left = 0;"); }
            }
            Op::IterNext { dst, iter, next, target } => {
                let (it, nx, d) = (self.u(i, iter), self.u(i, next), self.u(i, dst));
                let call = self.slow(i, &format!("ln_iter_next($T, {it}, {nx})"));
                let w = self.webs.input[i][&iter];
                let step = if self.steps.contains(&w) { format!("ln_step(vm, {it}, {nx}, &e{w})") } else { format!("lq_step({it}, {nx}).v") };
                w!("{{ uint32_t v = {step}; if (UNLIKELY(v - 5u < 3u)) {{ if (v == SV_EMPTY) {call} if (v == LN_END) {} }} {d} = v; }}", self.jump(i, target));
            }
            Op::IterClose { iter, flags } => { let x = self.u(i, iter); self.always(i, None, &format!("ln_iter_close($T, {x}, {flags}u)")); }
            Op::NewRestArray { dst, .. } => w!("{} = S[{}].v;", self.d(i, dst), self.rest_slot),
        }
    }
}

/// Put arguments in the first free root slots.
fn in_slots(args: &[String]) -> String { args.iter().enumerate().map(|(k, a)| format!("($T)[{k}].v = {a}, ")).collect() }
fn smi(n: f64) -> Option<u32> {
    let i = n as i32;
    (f64::from(i).to_bits() == n.to_bits() && (-(1 << 28)..1 << 28).contains(&i)).then_some(((i as u32) << 3) | 4)
}
fn int(n: impl Into<i32>) -> String { format!("{}u", ((n.into() as u32) << 3) | 4) }

/// Names that must survive instruction `i`.
fn across(fa: &FuncAnalysis, webs: &Webs, i: usize) -> BTreeSet<usize> {
    let pc = fa.insts[i].pc as u32;
    let mut regs: RegSet = fa.live_after[i];
    for &r in webs.output[i].keys() { regs.remove(r); }
    for h in fa.handlers.iter().filter(|h| (h.try_start..h.try_end).contains(&pc)) {
        let mut live = fa.live_in_at_pc(h.handler_pc as usize);
        if u32::from(h.exc_reg) < 256 { live.remove(h.exc_reg as u8); }
        regs = regs.union(live);
    }
    regs.iter().filter_map(|r| webs.input[i].get(&r).copied()).collect()
}
fn ctx_after(fa: &FuncAnalysis, ctx: &[[bool; 2]], i: usize) -> [bool; 2] {
    let inst = &fa.insts[i];
    let handlers = fa.handlers.iter().filter(|h| (h.try_start as usize..h.try_end as usize).contains(&inst.pc)).map(|h| fa.pc_to_idx[&(h.handler_pc as usize)]);
    op_normal_succs(inst.op, i, fa.insts.len(), &fa.pc_to_idx).into_iter().flatten().chain(handlers)
        .fold([false; 2], |v, s| [v[0] | ctx[s][0], v[1] | ctx[s][1]])
}

#[allow(clippy::too_many_arguments)]
fn function(prep: &PreparedModule<'_>, prefix: &str, body: &Body, lean: &BTreeSet<u32>, targets: &Targets, layouts: &Layouts, rets: &BTreeMap<u32, u8>, consts: &mut BTreeMap<u64, usize>, code: &[usize]) -> String {
    let fa = &body.fa;
    let webs = webs(fa);
    let again = again(body, &webs);
    let kinds = kinds::infer(fa, &webs, rets, &|web| targets.sure(prep, body, &webs, web));
    let ctx = live_context(fa, &webs, &again);
    let params = params(fa);
    let extra = params.saturating_sub(4);
    let mut slot: Vec<Option<(usize, usize)>> = vec![None; webs.regs.len()];
    // The slots of the registers of each copy. That of the rest array is not a register.
    let mut by_reg = vec![BTreeMap::new(); body.copies.len()];
    by_reg[0] = (0..extra).map(|k| (if k + 5 == params && rest(fa).is_some() { 256 } else { k + 4 }, k)).collect();
    let mut receiver_live = false;
    let calls = fa.insts.iter().any(|i| calls_functions(i.op));
    let leaves: Vec<bool> = (0..fa.insts.len()).map(|i| leaves(prep, targets, body, &webs, i)).collect();
    for i in (0..fa.insts.len()).filter(|&i| leaves[i]) {
        // Values of one register never live at the same time.
        for web in across(fa, &webs, i).into_iter().filter(|&w| again[w].is_none()) {
            let copy = webs.defs[web].first().filter(|&&d| d != usize::MAX).map_or(0, |&d| body.owner(d, webs.regs[web]));
            let next = by_reg[copy].len();
            slot[web] = Some((copy, *by_reg[copy].entry(usize::from(webs.regs[web])).or_insert(next)));
        }
        receiver_live |= ctx_after(fa, &ctx, i)[TV];
    }
    let mut nslots = by_reg[0].len();
    let mut ctx_slot = [None; 2];
    if receiver_live { ctx_slot[TV] = Some(nslots); nslots += 1; }
    let rest_slot = rest(fa).map_or(0, |_| (params - 1).checked_sub(4).unwrap_or_else(|| { nslots += 1; nslots - 1 }));
    // @ref LLP 0024#245-stack-traces — even a dead closure can be a stack cutoff.
    // Keep each body's closure in the last fixed slot of its room.
    ctx_slot[CL] = Some(nslots);
    nslots += 1;
    #[allow(clippy::single_range_in_vec_init)]
    let mut room = vec![0..nslots];
    for (copy, slots) in body.copies.iter().zip(&by_reg).skip(1) {
        let first = room[copy.up].end;
        room.push(first..first + slots.len() + 1);
    }
    let slot: Vec<Option<usize>> = slot.into_iter().map(|at| at.map(|(copy, k)| room[copy].start + k)).collect();
    let runs = runs(fa, &webs);
    let (mut groups, group) = groups(prep, body, &webs, &runs);
    for g in &mut groups { g.plan(layouts); }
    let alone = (0..fa.insts.len()).filter(|i| body.cold.contains(i) || matches!(fa.insts[*i].op, Op::GetById { atom, .. } if calls::is_builtin(prep, atom))).collect();
    // A store of a value that is never a cell needs no write barrier.
    let plain = (0..fa.insts.len()).filter(|&i| matches!(fa.insts[i].op, Op::PutById { val, .. } if kinds[webs.input[i][&val]] & !(UNDEFINED | NULL | BOOL | SMALL) == 0)).collect();
    let (before, after, reset, may_used) = facts(&leaves, body, &webs, &groups, &group, &runs.values().flat_map(|run| run.puts.iter().copied()).collect(), &alone, &plain);
    let fk = for_in_keys(prep, fa, &webs);
    let (flat, spreads) = (flat(fa, &webs), spreads(fa, &webs));
    let steps = (0..fa.insts.len()).filter_map(|i| if let Op::IterNext { iter, .. } = fa.insts[i].op { Some(webs.input[i][&iter]) } else { None })
        .filter(|&w| webs.defs[w].iter().all(|&d| fa.insts.get(d).is_some_and(|i| matches!(i.op, Op::IterOpen { .. })))).collect();
    let called = fa.insts.iter().zip(&webs.input).filter_map(|(inst, input)| input.get(&kinds::callee(inst.op)?).copied()).collect();
    let tables = switch::tables(fa, &webs);
    let mut l = Lean { unboxed: BTreeSet::new(), tables, steps, kinds, called, types: BTreeMap::new(), loops: Vec::new(), within: None, flat, spreads, targets, prep, prefix, body, fa, lean, consts, webs, again, groups, group, runs, before, after, reset, may_used, for_in_arrays: fk.arrays, for_in_flat: fk.flat, for_in_direct: fk.direct, for_in_key: fk.keys, plain, ctx, slot, ctx_slot, room, rest_slot, code, sites: Vec::new(), meths: Vec::new(), out: String::new() };
    l.unboxed = l.unboxed();
    l.types = l.types();
    l.loops = l.find_loops(&leaves);
    if l.loops.first().is_some_and(loops::Loop::is_whole) { l.out += "goto T0_0;\n"; }
    for i in 0..fa.insts.len() {
        let _ = write!(l.out, "F_{i}: ; ");
        l.inst(i);
    }
    l.out += "return SV_UNDEFINED;\n";
    l.copy_loops();
    for (k, h) in fa.handlers.iter().enumerate() {
        let to = fa.pc_to_idx[&(h.handler_pc as usize)];
        let exc = l.webs.exc[k];
        let names = l.webs.input[to].values().copied().filter(|&w| w != exc).collect();
        let a = l.around_names(to, names, l.ctx[to]);
        let code = format!("H_{k}: if (vm->status != DISPATCH_THROW) return SV_EMPTY; {{ uint32_t v; {}v = ln_catch({}); {}if (v == SV_EMPTY) return SV_EMPTY; {} = v; {} goto {}; }}\n", a.spill, a.top, a.reload, l.name(exc), l.charge(to, 1, "ln_refill"), l.label(to));
        l.out += &code;
    }

    let mut c = format!("static uint32_t {prefix}_lean_{}(LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3) {{\nLN_VM;\n", fa.fn_id);
    if !l.sites.is_empty() {
        let _ = write!(c, "static LSite sites[] = {{");
        for (f, atom, ic) in &l.sites { let _ = write!(c, "{{ .atom = {atom}, .fn = {f}, .ic = {ic} }},"); }
        c += "};\n";
    }
    if !l.meths.is_empty() {
        let _ = write!(c, "static LMeth meths[] = {{");
        for (f, atom, ic) in &l.meths { let _ = write!(c, "{{ {}.site = {{ .atom = {atom}, .fn = {f}, .ic = {ic} }} }},", calls::forms(prep, *atom)); }
        c += "};\n";
    }
    if !l.groups.is_empty() { let _ = writeln!(c, "static LFront H[] = {{ [0 ... {}] = {{ 0, &ln_nothing.v }} }};", l.groups.len() - 1); }
    for (k, g) in l.groups.iter().enumerate() {
        let mut atoms: Vec<_> = g.fields.iter().map(|(&key, &at)| (at, field(key))).collect();
        atoms.sort_unstable();
        let atoms: String = atoms.iter().map(|(_, atom)| format!("UINT64_C({atom}), ")).collect();
        let places: BTreeMap<u16, usize> = g.fields.iter().filter(|(_, at)| g.at[**at] != 0).map(|(&(atom, _), &at)| (atom, (g.at[at] - 16) / 4)).collect();
        let (names, slots): (String, String) = places.iter().map(|(name, slot)| (format!("{name}, "), format!("{slot}, "))).unzip();
        let plan = if places.is_empty() { String::new() } else { format!("static const uint16_t P{k}[] = {{ {names}}}; static const uint8_t Q{k}[] = {{ {slots}}}; ") };
        let of = if places.is_empty() { String::new() } else { format!(", .plan = {{ P{k}, Q{k}, {}u }}", places.len()) };
        let _ = writeln!(c, "static const uint64_t A{k}[] = {{ {atoms}}}; {plan}static LGroup G{k} = {{ .head = &H[{k}], .first = &ln_nothing.v, .atom = A{k}, .fields = {}u{of} }}; LView *g{k} = {}; uint8_t *b{k} = cage;", g.fields.len(), if places.is_empty() { "&ln_nothing.v" } else { "(LView *)1" });
    }
    for (k, names) in body.literals.iter().enumerate() {
        let names: String = names.iter().map(|id| format!("{id}, ")).collect();
        let _ = writeln!(c, "static const uint32_t N{k}[] = {{ {names}0 }}; static LLiteral L{k} = {{ .names = N{k} }};");
    }
    for first in l.runs.keys() { let _ = writeln!(c, "static LRun R{first}; uint64_t k{first} = 0;"); }
    if body.copies.len() > 1 { c += "uint32_t near = SV_EMPTY; (void)near;\n"; }
    let entry: BTreeMap<u8, usize> = l.webs.input.first().cloned().unwrap_or_default();
    let mut init = String::new();
    for (web, slot) in l.slot.iter().enumerate() {
        if slot.is_none() && l.again[web].is_none() { let _ = write!(c, "uint32_t r{web} = SV_UNDEFINED; "); }
    }
    for web in &l.unboxed { let _ = write!(c, "double d{web} = 0; "); }
    for web in &l.steps { let _ = write!(c, "LSteps e{web} = {{ 0 }}; "); }
    for web in &l.for_in_arrays { let _ = write!(c, "uint64_t kh{web} = 0; (void)kh{web}; "); }
    for web in &l.for_in_flat { let _ = write!(c, "uint64_t fh{web} = 0, fj{web} = ~(uint64_t)0; (void)fh{web}; (void)fj{web}; "); }
    c += &l.plain_names();
    let mut set: BTreeSet<usize> = (0..extra).collect();
    for (&reg, &web) in &entry {
        let r = usize::from(reg);
        let from = if r >= usize::from(fa.meta.num_params) { "SV_UNDEFINED".to_owned() } else if r < 4 { format!("a{r}") } else { format!("S[{}].v", r - 4) };
        if l.name(web) != from { let _ = write!(init, "{} = {from}; ", l.name(web)); }
        set.extend(l.slot[web]);
    }
    for which in [CL, TV] {
        if let Some(k) = l.ctx_slot[which] { let _ = write!(init, "S[{k}].v = {}; ", ["cl", "tv"][which]); set.insert(k); }
    }
    if rest(fa).is_some() && params <= 4 { let _ = write!(init, "S[{rest_slot}].v = a{}; ", params - 1); set.insert(rest_slot); }
    for k in l.room[0].clone().filter(|k| !set.contains(k)) { let _ = write!(init, "S[{k}].v = 0; "); }
    if calls { init += &format!("\nif (LN_STACK_FULL(S)) return ln_overflow(S + {nslots});"); }
    let _ = writeln!(c, "\n{init}\n{}", l.charge(0, 1, "ln_refill_first"));
    c += &l.out;
    c += "}\n";
    c
}

/// Functions of the module that this unit holds. The frame-based code has typed graphs, here of `members` functions,
/// whole-loop forms for numbers and elements, and typed `copies` of functions that such loops call. Programs that consist
/// of them to a good part stay there. In a tiny one a single such loop can be all the work. `IBEX_AOT_LEAN` overrides
/// that, and its value `stress` keeps this code under GC stress, where every allocation collects.
pub(crate) fn plan(prep: &PreparedModule<'_>, opts: &crate::EmitOptions, members: usize, copies: usize) -> BTreeSet<u32> {
    let fas = || prep.analyses.iter().flatten();
    let wanted = !opts.ordinary && match std::env::var("IBEX_AOT_LEAN").as_deref() {
        Ok("0") => false,
        Ok("1" | "stress") => true,
        _ => {
            let (all, count) = (fas().map(|fa| fa.insts.len()).sum::<usize>(), fas().count());
            let (mut looped, mut special, mut arithmetic) = (0, 0, 0);
            for fa in fas() {
                let (n, on_numbers) = in_loops(fa);
                looped += n;
                arithmetic += on_numbers;
                if n > 0 && crate::emit::has_special_loop(prep, fa, &opts.symbol_prefix) { special += n; }
            }
            // A host with its own `main` installs an interrupt handle, so `ln_enter` would never use this code. In a build
            // of selected functions many calls would leave it, and its helpers alone can exceed a limit on the size.
            opts.emit_main && opts.compile_mask.is_none() && members * 20 < count && (special == 0 || count >= 16 && special * 5 <= looped) && (copies == 0 || arithmetic * 100 < all * 7)
        }
    };
    if wanted { fas().filter(|fa| supported(fa)).map(|fa| fa.fn_id).collect() } else { BTreeSet::new() }
}
/// Instructions inside loops, and those of them that are arithmetic or element accesses.
fn in_loops(fa: &FuncAnalysis) -> (usize, usize) {
    let loops: Vec<_> = fa.insts.iter().filter_map(|i| i.op.jump_target().filter(|&t| t <= i.pc).map(|t| t..=i.pc)).collect();
    let inside = || fa.insts.iter().filter(|i| loops.iter().any(|l| l.contains(&i.pc)));
    (inside().count(), inside().filter(|i| is_arithmetic(i.op)).count())
}
fn is_arithmetic(op: Op) -> bool {
    matches!(op, Op::Add { .. } | Op::AddN { .. } | Op::Sub { .. } | Op::SubN { .. } | Op::Mul { .. } | Op::MulN { .. }
        | Op::Div { .. } | Op::DivN { .. } | Op::Mod { .. } | Op::BitAnd { .. } | Op::BitOr { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. }
        | Op::AddI8N { .. } | Op::BitAndI8N { .. } | Op::BitAndU16N { .. } | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } | Op::GetByVal { .. } | Op::PutByVal { .. })
}
/// Is a third of a function made of that and of functions of numbers? The rest is mostly moves, constants and jumps.
fn is_numeric(prep: &PreparedModule<'_>, fa: &FuncAnalysis) -> bool {
    let computes = |op: Op| is_arithmetic(op) || matches!(op, Op::Neg { .. }) || matches!(op, Op::GetById { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. } if calls::maths(prep, atom).is_some());
    fa.insts.iter().filter(|i| computes(i.op)).count() * 3 >= fa.insts.len()
}

pub(crate) fn emit(prep: &PreparedModule<'_>, prefix: &str, lean: &BTreeSet<u32>) -> String {
    let mut consts = BTreeMap::new();
    let targets = Targets::infer(prep, lean);
    let mut code = String::new();
    let fas = || lean.iter().map(|&id| prep.analyses[id as usize].as_ref().expect("a compiled function"));
    let bodies: Vec<_> = fas().map(|fa| { let body = inline::body(prep, &targets, lean, fa); let webs = webs(&body.fa); (body, webs) }).collect();
    let mut rets: BTreeMap<u32, u8> = lean.iter().map(|&id| (id, 0)).collect();
    loop {
        let mut changed = false;
        for (body, webs) in &bodies {
            let kind = kinds::returned(&body.fa, webs, &kinds::infer(&body.fa, webs, &rets, &|web| targets.sure(prep, body, webs, web)));
            changed |= rets.insert(body.fa.fn_id, kind) != Some(kind);
        }
        if !changed { break; }
    }
    let l = Layouts::new(prep, &targets);
    let mut fields = 1;
    for (body, webs) in &bodies {
        for g in groups(prep, body, webs, &runs(&body.fa, webs)).0 { fields = fields.max(g.fields.len()); }
    }
    let offsets: Vec<usize> = (0..prep.nf).scan(0, |at, id| { let here = *at; *at += prep.view.function_meta(id).map_or(0, |m| m.code_len as usize); Some(here) }).collect();
    for (body, _) in &bodies { code += &function(prep, prefix, body, lean, &targets, &l, &rets, &mut consts, &offsets); }
    // Reading a property without a site needs its name in the module.
    let name = |text: &[u8]| (0..prep.view.header.num_strings.min(0xffff)).find(|&id| prep.view.string_entry(id).is_some_and(|s| s.raw == text)).unwrap_or(u32::MAX);
    let (length, done, value, next) = (name(b"length"), name(b"done"), name(b"value"), name(b"next"));
    let stress = u32::from(std::env::var("IBEX_AOT_LEAN").is_ok_and(|v| v == "stress"));

    let mut out = format!("#define LN_FUNCS {}u\n#define LN_STRESS {stress}\n#define LN_LENGTH {length}u\n#define LN_DONE {done}u\n#define LN_VALUE {value}u\n#define LN_NEXT {next}u\n#define LN_FIELDS {fields}\n{}", prep.nf, concat!(include_str!("../../ibex-vm/src/dispatch_append_run.h"), include_str!("../../ibex-vm/src/dispatch_regexp_scan.h"), include_str!("append_loop.c"), include_str!("filtered_copy.c"), include_str!("lean.h"), include_str!("lean_values.h"), include_str!("lean_natives.h"), include_str!("lean_loops.h"), include_str!("lean_calls.h")));
    // The C compiler fits a function to its calls when it sees all of them. Copies of large ones cost more than they save.
    for id in lean { let _ = writeln!(out, "{} uint32_t {prefix}_lean_{id}(LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3);", if targets.is_private(*id) && !targets.is_only_once(*id) { "LN_NI" } else { "static" }); }
    out += &code;
    // The first entry is for all other functions.
    let mut passes = vec!["0".to_owned()];
    let mut flat_bits = |fa: &FuncAnalysis, flat: bool| {
        let at = targets.passed_on(fa).filter(|_| passes.len() < 1 << 15).map_or(0, |(of, key)| {
            let source = |s: Source| match s { Source::This => "LN_THIS".to_owned(), Source::Argument(k) => format!("LN_ARGUMENT, {k}"), Source::Captured(k) => format!("LN_CAPTURED, {k}"), Source::Variable(k, at) => format!("LN_VARIABLE, {k}, {at}") };
            passes.push(format!("{{ {} }}, {{ {} }}", source(of), key.map_or("0".to_owned(), source)));
            passes.len() - 1
        });
        at << 1 | usize::from(flat)
    };
    out += "static const LEntry ln_tab[LN_FUNCS] = {\n";
    let open = |fa: &FuncAnalysis| if targets.is_private(fa.fn_id) { "NULL".to_owned() } else { format!("{prefix}_lean_{}", fa.fn_id) };
    for (Body { fa, .. }, webs) in &bodies { let _ = writeln!(out, "[{}] = {{ {}, {}, {}, {}, {} }},", fa.fn_id, open(fa), params(fa), fa.meta.flags, rest(fa).map_or(0, |start| u16::from(start) + 1), flat_bits(fa, rest(fa).is_some() && !flat(fa, webs).is_empty())); }
    let _ = write!(out, "}};\nstatic const LPass ln_passes[] = {{ {{ {} }} }};\nstatic const LFn ln_quick[LN_FUNCS] = {{\n", passes.join(" }, { "));
    for fa in fas().filter(|fa| params(fa) <= 4 && targets::is_direct(fa) && !targets.is_private(fa.fn_id)) { let _ = writeln!(out, "[{}] = {prefix}_lean_{},", fa.fn_id, fa.fn_id); }
    out += "};\n";
    for id in lean {
        let _ = writeln!(out, "__attribute__((visibility(\"hidden\"))) int32_t {prefix}_enter_{id}(VmState *vm, CallFrame *fp, uint64_t *out) {{ return ln_enter(vm, fp, out, {prefix}_fn_{id}, {id}u, {}u); }}", consts.len());
    }
    out
}

#[test]
fn frame_readers_match_the_vm() {
    for (id, name) in READS_FRAME {
        assert_eq!(format!("{:?}", ibex_vm::builtin_ids::BuiltinId::from_u32(id.into())), name);
    }
}
