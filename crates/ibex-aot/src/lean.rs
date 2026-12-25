//! Whole functions over compact values: 32-bit `SmallValue`s in C locals, arguments in registers and
//! no published frame between compiled functions. `lean.h` holds the runtime half.
//!
//! @ref LLP 0024#24-compact-calling-convention-2026-12-22 — which functions qualify and what a call keeps
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, RegSet, op_normal_succs, op_use_def};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

const MAX_ARGS: u8 = 16;
/// The operator that also joins strings, beside the numeric ones of `ln_binop`.
const ADD: u32 = 11;

/// Lets evaluated code reach the variables of its caller.
const EVAL: u16 = 333;
/// Builtins that read the frame of their caller, with their names in `BuiltinId`.
const READS_FRAME: [(u16, &str); 13] = [
    (EVAL, "Eval"), (405, "HostCapResolve"), (412, "CallSuper"), (413, "CallSuperSpread"), (414, "CallArgc"), (415, "CallSuperForward"),
    (462, "GetNewTarget"), (502, "TagArgumentsObj"), (503, "SetGeneratorProto"), (565, "CacheTemplateObject"), (572, "AwaitPromiseThen"), (592, "SloppyArguments"),
    (602, "AsyncGenAwait"),
];

/// Is the whole body of `fa` expressible here?
fn supported(fa: &FuncAnalysis) -> bool {
    use ibex_bc::{FUNC_FLAG_ASYNC, FUNC_FLAG_DERIVED_CTOR, FUNC_FLAG_GENERATOR, FUNC_FLAG_NEEDS_ARGC};
    fa.meta.flags & (FUNC_FLAG_ASYNC | FUNC_FLAG_GENERATOR | FUNC_FLAG_DERIVED_CTOR) == 0
        && (fa.meta.flags & FUNC_FLAG_NEEDS_ARGC == 0 || rest(fa).is_some())
        && fa.insts.iter().all(|i| match i.op {
            // Only the first one, whose array the caller makes.
            Op::NewRestArray { .. } => rest(fa).is_some(),
            Op::CallBuiltin { bid, argc, .. } => argc <= MAX_ARGS && READS_FRAME.iter().all(|&(id, _)| id != bid),
            Op::Call { argc, .. } | Op::Construct { argc, .. } => argc <= MAX_ARGS,
            _ => true,
        })
}

/// The first of the arguments that the caller passes as one array, after the named parameters.
fn rest(fa: &FuncAnalysis) -> Option<u8> {
    let mut found = fa.insts.iter().filter_map(|i| match i.op { Op::NewRestArray { start, .. } => Some((i.pc, start)), _ => None });
    let (pc, start) = found.next()?;
    let once = fa.cfg_label_pcs.first().is_none_or(|&label| label > pc);
    let kept = fa.insts.iter().take_while(|i| i.pc < pc).all(|i| op_use_def(i.op, fa.meta.num_regs).1.iter().next().is_none());
    (found.next().is_none() && once && kept).then_some(start)
}
fn params(fa: &FuncAnalysis) -> usize { usize::from(fa.meta.num_params) + usize::from(rest(fa).is_some()) }

/// Does this operation always leave the generated code?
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

/// The closure and the receiver take part in liveness after the bytecode registers.
const CL: usize = 0;
const TV: usize = 1;

struct Webs {
    /// Name of each register on entry to each instruction, and of what the instruction defines.
    input: Vec<BTreeMap<u8, usize>>,
    output: Vec<BTreeMap<u8, usize>>,
    exc: Vec<usize>,
    /// Register and defining instructions of each name. `usize::MAX` stands for an argument or a caught value.
    regs: Vec<u8>,
    defs: Vec<Vec<usize>>,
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

/// A value that is cheaper to make again at each use than to keep.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again { Constant(&'static str), Capture(u32), This }

fn again(fa: &FuncAnalysis, webs: &Webs) -> Vec<Option<Again>> {
    webs.defs.iter().zip(&webs.regs).map(|(defs, &reg)| {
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
            Op::GetUpval { idx, .. } => Again::Capture(24 + u32::from(idx) * 4),
            Op::GetUpvals { dst, start, .. } => Again::Capture(24 + u32::from(start + reg - dst) * 4),
            _ => return None,
        })
    }).collect()
}

/// Is the closure or the receiver read later?
fn live_context(fa: &FuncAnalysis, webs: &Webs, again: &[Option<Again>]) -> Vec<[bool; 2]> {
    let n = fa.insts.len();
    let mut live = vec![[false; 2]; n + 1];
    loop {
        let mut changed = false;
        for i in (0..n).rev() {
            let inst = &fa.insts[i];
            let mut v = [matches!(inst.op, Op::GetUpval { .. } | Op::GetUpvals { .. }), matches!(inst.op, Op::LoadThis(_))];
            for web in webs.input[i].values() {
                match again[*web] { Some(Again::Capture(_)) => v[0] = true, Some(Again::This) => v[1] = true, _ => {} }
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

/// What a register, an upvalue or a box holds besides `undefined`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Held {
    #[default]
    Nothing,
    Closure(u32),
    /// A cell, or an array that only holds variables, made at one place. Boxes that meet are one.
    Boxed(usize),
    Anything,
}

/// Straight-line pushes after each `NewArray`: how often each runs and its first index. Short loops
/// fill a range of variables with `undefined` or with new boxes.
fn pushes(fa: &FuncAnalysis) -> (BTreeMap<usize, usize>, BTreeMap<usize, u16>) {
    let (mut runs, mut index) = (BTreeMap::new(), BTreeMap::new());
    for (at, made) in fa.insts.iter().enumerate() {
        let Op::NewArray { dst: array, .. } = made.op else { continue };
        let mut constant = BTreeMap::new();
        let (mut next, mut times, mut end) = (0usize, 1, 0);
        for (i, inst) in fa.insts.iter().enumerate().skip(at + 1) {
            if fa.cfg_label_pcs.contains(&inst.pc) {
                let back = fa.insts[i..].iter().take(3).position(|p| matches!(p.op, Op::IncAndJLessN { target, .. } if target == inst.pc));
                let Some(back) = back else { break };
                let Op::IncAndJLessN { ra, rb, .. } = fa.insts[i + back].op else { break };
                let (Some(&a), Some(&b)) = (constant.get(&ra), constant.get(&rb)) else { break };
                let body = &fa.insts[i..i + back];
                if b <= a || i64::from(b) - i64::from(a) > 256 || !body.iter().all(|p| matches!(p.op, Op::NewArrayWithBuffer { .. } | Op::ArrayPush { .. })) { break; }
                (times, end) = ((b - a) as usize, i + back);
            }
            match inst.op {
                Op::ArrayPush { arr, .. } if arr == array => {
                    let (Ok(k), Ok(_)) = (u16::try_from(next), u16::try_from(next + times)) else { break };
                    index.insert(i, k);
                    runs.insert(i, times);
                    next += times;
                }
                Op::NewArrayWithBuffer { .. } => { runs.entry(i).or_insert(times); }
                Op::IncAndJLessN { .. } if i == end => times = 1,
                op if op.jump_target().is_some() => break,
                _ => {}
            }
            let defs = op_use_def(inst.op, fa.meta.num_regs).1;
            if defs.contains(array) { break; }
            for d in defs.iter() { constant.remove(&d); }
            match inst.op {
                Op::LoadZero(dst) => { constant.insert(dst, 0i32); }
                Op::LoadI8 { dst, imm } => { constant.insert(dst, i32::from(imm)); }
                Op::LoadI32 { dst, imm } => { constant.insert(dst, imm); }
                _ => {}
            }
        }
    }
    (runs, index)
}

/// The function behind each callee that is known from how closures and boxes are made.
#[derive(Default)]
struct Targets {
    upvals: BTreeMap<(u32, u8), Held>,
    boxes: BTreeMap<(usize, u16), Held>,
    /// Boxes with a use that is not followed. They can hold anything.
    loose: Vec<bool>,
    same: Vec<usize>,
    made: BTreeMap<(u32, usize), usize>,
    pushed: BTreeMap<(u32, usize), (u16, usize)>,
    changed: bool,
}

impl Targets {
    fn infer(prep: &PreparedModule<'_>) -> Self {
        let mut skipped: Vec<FuncAnalysis> = Vec::new();
        for id in (0..prep.nf).filter(|&id| prep.analyses[id as usize].is_none()) {
            let Ok(fa) = crate::analyze::analyze_function(&prep.view, id) else { return Self::default() };
            skipped.push(fa);
        }
        let fns: Vec<(&FuncAnalysis, Webs)> = prep.analyses.iter().flatten().chain(&skipped).map(|fa| (fa, webs(fa))).collect();
        // Evaluated code reaches the variables of its caller.
        if fns.iter().any(|(fa, _)| fa.insts.iter().any(|i| matches!(i.op, Op::CallBuiltin { bid: EVAL, .. }))) { return Self::default(); }
        let mut t = Self { changed: true, ..Self::default() };
        for (fa, _) in &fns {
            let (runs, index) = pushes(fa);
            for (i, &k) in &index { t.pushed.insert((fa.fn_id, *i), (k, runs[i])); }
            for (i, inst) in fa.insts.iter().enumerate() {
                let undefined = |tid| prep.view.arr_template_bounded(tid, 1).is_some_and(|t| t.iter().all(|v| matches!(v, ibex_bc::LiteralConst::Undefined)));
                if !matches!(inst.op, Op::NewCell { .. } | Op::NewArray { .. }) && !matches!(inst.op, Op::NewArrayWithBuffer { tid, .. } if undefined(tid)) { continue; }
                t.made.insert((fa.fn_id, i), t.same.len());
                for _ in 0..runs.get(&i).copied().unwrap_or(1) {
                    t.same.push(t.same.len());
                    t.loose.push(false);
                }
            }
        }
        let mut values: Vec<Vec<Held>> = fns.iter().map(|(_, w)| {
            (0..w.regs.len()).map(|web| if w.defs[web].contains(&usize::MAX) { Held::Anything } else { Held::Nothing }).collect()
        }).collect();
        while std::mem::take(&mut t.changed) {
            for ((fa, w), values) in fns.iter().zip(&mut values) {
                for i in 0..fa.insts.len() {
                    if !t.step(fa, i, w, values) { return Self::default(); }
                }
            }
        }
        t
    }
    fn meet(&mut self, a: Held, b: Held) -> Held {
        match (a, b) {
            (Held::Nothing, x) | (x, Held::Nothing) => x,
            (Held::Boxed(x), Held::Boxed(y)) => {
                let (x, y) = (find(&mut self.same, x), find(&mut self.same, y));
                if x != y {
                    self.same[y] = x;
                    self.changed = true;
                    if self.loose[x] || self.loose[y] { self.lose(Held::Boxed(x)); }
                    for ((_, k), v) in self.boxes.clone().range((y, 0)..=(y, u16::MAX)) { self.fill(x, *k, *v); }
                }
                Held::Boxed(x)
            }
            (x, y) if x == y => x,
            _ => { self.lose(a); self.lose(b); Held::Anything }
        }
    }
    fn lose(&mut self, v: Held) {
        let Held::Boxed(b) = v else { return };
        let b = find(&mut self.same, b);
        if std::mem::replace(&mut self.loose[b], true) { return; }
        self.changed = true;
        for v in self.boxes.clone().range((b, 0)..=(b, u16::MAX)).map(|(_, v)| *v) { self.lose(v); }
    }
    fn step(&mut self, fa: &FuncAnalysis, i: usize, w: &Webs, values: &mut [Held]) -> bool {
        let id = fa.fn_id;
        let op = fa.insts[i].op;
        let get = |r: u8, values: &[Held]| w.input[i].get(&r).map_or(Held::Nothing, |&web| values[web]);
        let put = |t: &mut Self, r: u8, v: Held, values: &mut [Held]| {
            let web = w.output[i][&r];
            let new = t.meet(values[web], v);
            t.changed |= new != values[web];
            values[web] = new;
        };
        match op {
            Op::LoadUndef(_) => {}
            Op::Mov { dst, src } => { let v = get(src, values); put(self, dst, v, values); }
            Op::NewClosure { dst, fn_id, .. } => put(self, dst, Held::Closure(u32::from(fn_id)), values),
            Op::NewClosure1 { dst, fn_id, uv } => {
                self.capture(u32::from(fn_id), 0, get(uv, values));
                put(self, dst, Held::Closure(u32::from(fn_id)), values);
            }
            Op::SetClosureUpval { cl, idx, val } => {
                let made = fa.insts[..i].iter().rev().take_while(|p| !fa.cfg_label_pcs.contains(&(p.pc + p.len)))
                    .find(|p| op_use_def(p.op, fa.meta.num_regs).1.contains(cl)).map(|p| p.op);
                match (made, get(cl, values)) {
                    (Some(Op::NewClosure { fn_id, .. }), _) => self.capture(u32::from(fn_id), idx, get(val, values)),
                    (_, Held::Closure(f)) => self.capture(f, idx, get(val, values)),
                    (_, Held::Nothing) => {}
                    _ => return false,
                }
            }
            Op::GetUpval { dst, idx } => { let v = self.upvals.get(&(id, idx)).copied().unwrap_or_default(); put(self, dst, v, values); }
            Op::GetUpvals { dst, start, count } => for k in 0..count {
                let v = self.upvals.get(&(id, start + k)).copied().unwrap_or_default();
                put(self, dst + k, v, values);
            },
            Op::NewCell { dst, src } => {
                let c = self.made[&(id, i)];
                self.fill(c, 0, get(src, values));
                put(self, dst, Held::Boxed(c), values);
            }
            Op::NewArray { dst, .. } | Op::NewArrayWithBuffer { dst, .. } => {
                let v = self.made.get(&(id, i)).map_or(Held::Anything, |&c| Held::Boxed(c));
                put(self, dst, v, values);
            }
            Op::StoreCell { cell, val } => self.store(get(cell, values), 0, get(val, values)),
            Op::PutByIdx { obj, val, idx } => self.store(get(obj, values), idx, get(val, values)),
            Op::ArrayPush { arr, val } => {
                let v = get(val, values);
                let Some(&(k, times)) = self.pushed.get(&(id, i)) else { self.lose(get(arr, values)); self.lose(v); return true };
                for n in 0..times {
                    // Each round of a loop makes its own box.
                    let v = match w.defs[w.input[i][&val]].as_slice() {
                        &[at] if times > 1 && at + 1 == i => self.made.get(&(id, at)).map_or(v, |b| Held::Boxed(b + n)),
                        _ => v,
                    };
                    self.store(get(arr, values), k + n as u16, v);
                }
            }
            Op::LoadCell { dst, cell } => { let v = self.load(get(cell, values), 0); put(self, dst, v, values); }
            Op::GetByIdx { dst, obj, idx } => { let v = self.load(get(obj, values), idx); put(self, dst, v, values); }
            _ => {
                for r in op_use_def(op, fa.meta.num_regs).0.iter() { self.lose(get(r, values)); }
                let defs: Vec<u8> = w.output[i].keys().copied().collect();
                for r in defs { put(self, r, Held::Anything, values); }
                if let Op::IterNext { dst, .. } = op {
                    let web = w.input[i][&dst];
                    self.changed |= values[web] != Held::Anything;
                    values[web] = Held::Anything;
                }
            }
        }
        true
    }
    fn capture(&mut self, f: u32, idx: u8, v: Held) {
        let old = self.upvals.get(&(f, idx)).copied().unwrap_or_default();
        let new = self.meet(old, v);
        self.changed |= new != old;
        self.upvals.insert((f, idx), new);
    }
    fn store(&mut self, to: Held, k: u16, v: Held) {
        match to {
            Held::Boxed(b) => self.fill(b, k, v),
            Held::Nothing => {}
            _ => self.lose(v),
        }
    }
    fn load(&self, from: Held, k: u16) -> Held {
        let Held::Boxed(mut b) = from else { return if from == Held::Nothing { from } else { Held::Anything } };
        while self.same[b] != b { b = self.same[b]; }
        if self.loose[b] { Held::Anything } else { self.boxes.get(&(b, k)).copied().unwrap_or_default() }
    }
    fn fill(&mut self, b: usize, k: u16, v: Held) {
        let b = find(&mut self.same, b);
        if self.loose[b] { return self.lose(v); }
        let old = self.boxes.get(&(b, k)).copied().unwrap_or_default();
        let new = self.meet(old, v);
        self.changed |= new != old;
        self.boxes.insert((find(&mut self.same, b), k), new);
    }
}

/// Named fields read or written through one object. They share one shape check until a call.
struct Group { web: usize, fields: BTreeMap<(u16, bool), usize> }

/// The group behind each name that holds a grouped object.
fn groups(fa: &FuncAnalysis, webs: &Webs, runs: &BTreeMap<usize, Run>) -> (Vec<Group>, Vec<Option<usize>>) {
    // A copy stands for its source while the source keeps its value.
    let live_after = |i: usize, web: usize| op_normal_succs(fa.insts[i].op, i, fa.insts.len(), &fa.pc_to_idx).into_iter().flatten()
        .any(|s| webs.input[s].values().any(|&w| w == web));
    let mut root: Vec<usize> = (0..webs.regs.len()).collect();
    for _ in 0..4 {
        for web in 0..root.len() {
            let &[i] = webs.defs[web].as_slice() else { continue };
            let Some(Op::Mov { src, .. }) = fa.insts.get(i).map(|i| i.op) else { continue };
            let from = root[webs.input[i][&src]];
            if from != web && webs.defs[from].iter().all(|&d| d == usize::MAX || (d != i && !live_after(d, web))) && fa.handlers.is_empty() { root[web] = from; }
        }
    }
    let mut fields: BTreeMap<usize, BTreeMap<(u16, bool), usize>> = BTreeMap::new();
    let in_run: BTreeSet<usize> = runs.values().flat_map(|run| run.puts.iter().copied()).collect();
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, inst) in fa.insts.iter().enumerate().filter(|(i, _)| !in_run.contains(i)) {
        let (obj, key) = match inst.op {
            Op::GetById { obj, atom, .. } => (obj, (atom, false)),
            Op::PutById { obj, atom, .. } => (obj, (atom, true)),
            _ => continue,
        };
        let web = root[webs.input[i][&obj]];
        *uses.entry(web).or_default() += 1;
        let of = fields.entry(web).or_default();
        let next = of.len();
        of.entry(key).or_insert(next);
    }
    let groups: Vec<Group> = fields.into_iter().filter(|(web, _)| uses[web] > 1).map(|(web, fields)| Group { web, fields }).collect();
    let of = root.iter().map(|root| groups.iter().position(|g| g.web == *root)).collect();
    (groups, of)
}

/// Stores that build one object: the instructions from a first `PutById` to the last one, with nothing
/// between them that can leave the generated code.
struct Run { puts: Vec<usize>, web: usize }

fn runs(fa: &FuncAnalysis, webs: &Webs) -> BTreeMap<usize, Run> {
    let mut found = BTreeMap::new();
    let mut i = 0;
    while i < fa.insts.len() {
        let Op::PutById { obj, .. } = fa.insts[i].op else { i += 1; continue };
        let web = webs.input[i][&obj];
        let mut puts = vec![i];
        for (j, inst) in fa.insts.iter().enumerate().skip(i + 1) {
            if fa.cfg_label_pcs.contains(&inst.pc) || webs.output[j].values().any(|&w| w == web) { break; }
            match inst.op {
                Op::PutById { obj, .. } if webs.input[j][&obj] == web => puts.push(j),
                Op::Mov { .. } | Op::LoadUndef(_) | Op::LoadNull(_) | Op::LoadTrue(_) | Op::LoadFalse(_) | Op::LoadZero(_) | Op::LoadI8 { .. }
                    | Op::LoadThis(_) | Op::GetUpval { .. } | Op::GetUpvals { .. } | Op::LoadCell { .. } => {}
                _ => break,
            }
        }
        let next = puts[puts.len() - 1] + 1;
        // Only constructors add one property after another often.
        let mut from = web;
        while let &[d] = webs.defs[from].as_slice() && let Some(Op::Mov { src, .. }) = fa.insts.get(d).map(|i| i.op) { from = webs.input[d][&src]; }
        let this = matches!(webs.defs[from].as_slice(), &[d] if d != usize::MAX && matches!(fa.insts[d].op, Op::LoadThis(_)));
        if this && puts.len() > 2 { found.insert(i, Run { puts, web }); }
        i = next;
    }
    found
}

/// What the fast copy knows before each instruction: the groups with a checked shape and, as `true`,
/// those whose object needs no write barrier. A call can change both.
type Facts = BTreeSet<(usize, bool)>;

fn facts(fa: &FuncAnalysis, webs: &Webs, group: &[Option<usize>], in_run: &BTreeSet<usize>) -> (Vec<Facts>, Vec<Facts>) {
    let n = fa.insts.len();
    let live: Vec<BTreeSet<usize>> = (0..n).map(|i| across(fa, webs, i).into_iter().filter_map(|w| group[w]).collect()).collect();
    let mut before: Vec<Option<Facts>> = vec![None; n];
    let mut after = vec![Facts::new(); n];
    before[0] = Some(Facts::new());
    for h in &fa.handlers { before[fa.pc_to_idx[&(h.handler_pc as usize)]] = Some(Facts::new()); }
    let mut todo: BTreeSet<usize> = (0..n).filter(|&i| before[i].is_some()).collect();
    while let Some(i) = todo.pop_first() {
        let mut known = before[i].clone().unwrap_or_default();
        let op = fa.insts[i].op;
        match op {
            Op::GetById { obj, .. } if !in_run.contains(&i) => known.extend(group[webs.input[i][&obj]].map(|g| (g, false))),
            Op::PutById { obj, .. } if !in_run.contains(&i) => known.extend(group[webs.input[i][&obj]].into_iter().flat_map(|g| [(g, false), (g, true)])),
            _ if is_call(op) => known.clear(),
            _ => {}
        }
        known.retain(|(g, _)| live[i].contains(g) && !webs.output[i].values().any(|&w| group[w] == Some(*g)));
        after[i].clone_from(&known);
        for s in op_normal_succs(op, i, n, &fa.pc_to_idx).into_iter().flatten() {
            let new = before[s].as_ref().map_or_else(|| known.clone(), |old| old & &known);
            if before[s].as_ref() != Some(&new) { before[s] = Some(new); todo.insert(s); }
        }
    }
    (before.into_iter().map(Option::unwrap_or_default).collect(), after)
}

struct Lean<'a> {
    targets: &'a Targets,
    prep: &'a PreparedModule<'a>,
    prefix: &'a str,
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
    /// Emitting the copy that knows nothing and runs after a check has failed.
    plain: bool,
    ctx: Vec<[bool; 2]>,
    /// Root slot of each name that lives across a call.
    slot: Vec<Option<usize>>,
    ctx_slot: [Option<usize>; 2],
    nslots: usize,
    rest_slot: usize,
    /// Bytes of code in the functions before this one. With an offset in this one that names a position.
    code: usize,
    sites: Vec<(u16, u8)>,
    out: String,
}

/// C code around an operation that can collect.
struct Around { spill: String, top: String, reload: String }

impl Lean<'_> {
    fn name(&self, web: usize) -> String {
        match self.again[web] {
            Some(Again::Constant(c)) => return c.to_owned(),
            Some(Again::Capture(at)) => return format!("LF({} + {at}u)", self.context(CL)),
            Some(Again::This) => return self.context(TV),
            None => {}
        }
        self.slot[web].map_or_else(|| format!("r{web}"), |k| format!("S[{k}].v"))
    }
    fn u(&self, i: usize, reg: u8) -> String { self.name(self.webs.input[i][&reg]) }
    fn d(&self, i: usize, reg: u8) -> String { self.name(self.webs.output[i][&reg]) }
    fn context(&self, which: usize) -> String {
        self.ctx_slot[which].map_or_else(|| ["cl", "tv"][which].to_owned(), |k| format!("S[{k}].v"))
    }

    /// Names in `regs` before instruction `i`, plus the live context, as spill and reload code.
    /// @ref LLP 0024#245-stack-traces — the position follows the closure, before temporary spills.
    fn around_names(&self, i: usize, names: BTreeSet<usize>, ctx: [bool; 2]) -> Around {
        let mut locals: Vec<String> = names.into_iter().filter(|&w| self.slot[w].is_none() && self.again[w].is_none()).map(|w| self.name(w)).collect();
        for which in [CL, TV] {
            if ctx[which] && self.ctx_slot[which].is_none() { locals.push(self.context(which)); }
        }
        let mut a = Around { spill: String::new(), top: format!("S + {}", self.nslots + locals.len() + 1), reload: String::new() };
        for (k, l) in locals.iter().enumerate() {
            let _ = write!(a.spill, "S[{}].v = {l}; ", self.nslots + 1 + k);
            let _ = write!(a.reload, "{l} = S[{}].v; ", self.nslots + 1 + k);
        }
        let _ = write!(a.spill, "S[{}].v = LN_MARK({}u, 0u); ", self.nslots, self.code + self.fa.insts[i].pc);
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
    /// `v = call` out of line, where `T` in `call` is the first free root slot.
    fn slow(&self, i: usize, call: &str) -> String {
        let a = self.across(i);
        format!("{{ {}v = {}; {}if (UNLIKELY(v == SV_EMPTY)) {} {}}}", a.spill, call.replace("$T", &a.top), a.reload, self.throw(i), self.recheck(i))
    }
    fn slow_cond(&self, i: usize, call: &str) -> String {
        let a = self.across(i);
        format!("{{ {}t = {}; {}if (UNLIKELY(t == 2u)) {} {}}}", a.spill, call.replace("$T", &a.top), a.reload, self.throw(i), self.recheck(i))
    }
    /// Establish again what the fast copy knows after instruction `i`.
    fn recheck(&self, i: usize) -> String {
        if self.plain { return String::new(); }
        let names = across(self.fa, &self.webs, i);
        self.after[i].iter().map(|&(g, young)| {
            let o = self.name(*names.iter().find(|&&w| self.group[w] == Some(g)).expect("a live name"));
            if young { format!("ln_remember(vm, {o}); ") } else { format!("ok &= ln_check(cage, {o}, G{g}.key.key); ") }
        }).collect()
    }
    /// Where to go on from instruction `i` in this copy.
    fn at(&self, i: usize) -> String { if self.plain && !self.before[i].is_empty() { format!("P_{i}") } else { format!("F_{i}") } }
    fn site(&mut self, atom: u16, ic: u8) -> String {
        let k = self.sites.iter().position(|s| *s == (atom, ic)).unwrap_or_else(|| { self.sites.push((atom, ic)); self.sites.len() - 1 });
        format!("&sites[{k}]")
    }
    fn backedge(&self, pc: usize) -> String {
        let i = self.fa.pc_to_idx[&pc];
        let a = self.around_names(i, self.webs.input[i].values().copied().collect(), self.ctx[i]);
        // Running out of fuel is not catchable.
        format!("if (UNLIKELY(--vm->fuel_budget_left == 0)) {{ uint32_t v; {}v = ln_refill(vm, {}); {}if (v == SV_EMPTY) return SV_EMPTY; }} ", a.spill, a.top, a.reload)
    }
    fn jump(&self, i: usize, target: usize) -> String {
        let charge = if target <= self.fa.insts[i].pc { self.backedge(target) } else { String::new() };
        let to = self.fa.pc_to_idx[&target];
        let lost = if self.plain || self.before[to].is_empty() { String::new() } else { format!("if (UNLIKELY(!ok)) goto P_{to}; ") };
        format!("{{ {charge}{lost}goto {}; }}", self.at(to))
    }

    /// The only function that `web` can hold.
    fn target(&self, web: usize, depth: usize) -> Held {
        if depth > 8 { return Held::Anything; }
        let mut held = Held::Nothing;
        for &i in &self.webs.defs[web] {
            if i == usize::MAX { return Held::Anything; }
            let upval = |idx: u8| self.targets.upvals.get(&(self.fa.fn_id, idx)).copied().unwrap_or(Held::Anything);
            let v = match self.fa.insts[i].op {
                Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. } => Held::Closure(u32::from(fn_id)),
                Op::Mov { src, .. } => if self.webs.input[i][&src] == web { Held::Nothing } else { self.target(self.webs.input[i][&src], depth + 1) },
                Op::GetUpval { idx, .. } => upval(idx),
                Op::GetUpvals { dst, start, .. } => upval(start + self.webs.regs[web] - dst),
                Op::LoadCell { cell, .. } => self.targets.load(self.target(self.webs.input[i][&cell], depth + 1), 0),
                Op::GetByIdx { obj, idx, .. } => self.targets.load(self.target(self.webs.input[i][&obj], depth + 1), idx),
                Op::LoadUndef(_) => Held::Nothing,
                Op::NewCell { .. } | Op::NewArray { .. } | Op::NewArrayWithBuffer { .. } => self.targets.made.get(&(self.fa.fn_id, i)).map_or(Held::Anything, |&c| Held::Boxed(c)),
                _ => Held::Anything,
            };
            held = match (held, v) {
                (Held::Nothing, v) | (v, Held::Nothing) => v,
                (a, b) if a == b => a,
                _ => return Held::Anything,
            };
        }
        held
    }
    /// The function that `web` most likely holds.
    fn callee(&self, web: usize, depth: usize) -> Option<u32> {
        let &[i] = self.webs.defs[web].as_slice() else { return None };
        if i == usize::MAX || depth > 8 { return None; }
        let input = |r: u8| self.webs.input[i][&r];
        match self.fa.insts[i].op {
            Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. } => Some(u32::from(fn_id)),
            Op::Mov { src, .. } => self.callee(input(src), depth + 1),
            Op::LoadCell { cell, .. } | Op::GetByIdx { obj: cell, idx: 0, .. } => self.callee(input(cell), depth + 1),
            Op::NewCell { src, .. } => {
                let mut found: BTreeSet<_> = self.fa.insts.iter().enumerate().filter_map(|(j, inst)| match inst.op {
                    Op::StoreCell { cell, val } if self.webs.input[j].get(&cell) == Some(&web) => Some(self.callee(self.webs.input[j][&val], depth + 1)),
                    _ => None,
                }).collect();
                found.extend(self.callee(input(src), depth + 1).map(Some));
                if found.len() == 1 { found.pop_first().flatten() } else { None }
            }
            Op::GetUpval { dst, idx } => self.upval(idx, dst, dst),
            Op::GetUpvals { dst, start, .. } => self.upval(start, dst, self.webs.regs[web]),
            Op::GetById { atom, .. } | Op::GetGlobalById { atom, .. } => self.prep.view.string_entry(u32::from(atom))
                .filter(|se| !se.is_two_byte).and_then(|se| self.prep.unique_fn_by_name.get(se.raw).copied()),
            _ => None,
        }
    }
    fn upval(&self, start: u8, dst: u8, reg: u8) -> Option<u32> {
        self.prep.upval_fn_hints.get(&(self.fa.fn_id, start + (reg - dst))).copied()
    }

    fn call(&mut self, i: usize, dst: u8, callee: u8, this: Option<u8>, args: &[u8]) {
        let (cv, tv) = (self.u(i, callee), this.map_or("SV_UNDEFINED".to_owned(), |r| self.u(i, r)));
        let args: Vec<String> = args.iter().map(|&r| self.u(i, r)).collect();
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let generic = if args.len() <= 3 {
            format!("ln_call(vm, $T, {cv}, {tv}, {}, {}, {}, {})", arg(0), arg(1), arg(2), args.len())
        } else {
            format!("({}ln_calln(vm, $T + {}, {cv}, {tv}, &($T)->v, {}))", in_slots(&args), args.len(), args.len())
        };
        let web = self.webs.input[i][&callee];
        let sure = match self.target(web, 0) { Held::Closure(id) => Some(id), _ => None }.filter(|id| self.lean.contains(id));
        let hint = sure.or_else(|| self.callee(web, 0).filter(|id| self.lean.contains(id)))
            .filter(|&id| rest(self.prep.analyses[id as usize].as_ref().unwrap()).is_none());
        let mut code = "{ uint32_t v; ".to_owned();
        if let Some(id) = hint {
            let meta = &self.prep.analyses[id as usize].as_ref().unwrap().meta;
            if meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR == 0 {
                let rest: String = (4..meta.num_params as usize).map(|k| format!("($T)[{}].v = {}; ", k - 4, arg(k))).collect();
                let passed = |k: usize| if k < meta.num_params as usize { arg(k) } else { "0" };
                let direct = format!("{}_lean_{id}(vm, $T, {cv}, {tv}, {}, {}, {}, {})", self.prefix, passed(0), passed(1), passed(2), passed(3));
                let _ = write!(code, "if (ln_is(vm, cage, {cv}, {id}u)) {{ {} }} else ", self.slow(i, &direct).replacen("{ ", &format!("{{ {rest}").replace("$T", &self.across(i).top), 1));
            }
        }
        let _ = writeln!(code, "{} {} = v; }}", self.slow(i, &generic), self.d(i, dst));
        self.out += &code;
    }

    fn call_prop(&mut self, i: usize, dst: u8, obj: u8, atom: u16, ic: u8, args: &[u8]) {
        let site = self.site(atom, ic);
        let o = self.u(i, obj);
        let args: Vec<String> = args.iter().map(|&r| self.u(i, r)).collect();
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let slow = self.slow(i, &format!("ln_callprop(vm, $T, {o}, {}, {}, c, {})", arg(0), arg(1), args.len()));
        let hit = self.slow(i, &format!("ln_call(vm, $T, LF({o} + c->off), {o}, {}, {}, SV_UNDEFINED, {})", arg(0), arg(1), args.len()));
        let _ = writeln!(self.out, "{{ uint32_t v; LSite *c = {site}; if (ln_hit(cage, {o}, c)) {hit} else {slow} {} = v; }}", self.d(i, dst));
    }

    fn binop(&mut self, i: usize, dst: u8, fast: Option<&str>, op: u32, a: String, b: String) {
        let call = if op == ADD { format!("ln_add_slow(vm, $T, {a}, {b})") } else if (5..=7).contains(&op) { format!("ln_bits(vm, $T, {op}u, {a}, {b})") } else { format!("ln_binop(vm, $T, {op}u, {a}, {b})") };
        let slow = self.slow(i, &call);
        let fast = fast.filter(|_| !self.plain).map_or_else(|| "SV_EMPTY".to_owned(), |f| format!("{f}({a}, {b})"));
        let _ = writeln!(self.out, "{{ uint32_t v = {fast}; if (UNLIKELY(v == SV_EMPTY)) {slow} {} = v; }}", self.d(i, dst));
    }
    /// `call` always runs and its result goes to `dst`.
    fn always(&mut self, i: usize, dst: Option<u8>, call: &str) {
        let dst = dst.map_or_else(String::new, |r| format!("{} = v; ", self.d(i, r)));
        let _ = writeln!(self.out, "{{ uint32_t v; {} {dst}}}", self.slow(i, call));
    }
    /// `fast` runs first, and `call` when it returns SV_EMPTY.
    fn alloc(&mut self, i: usize, dst: u8, fast: &str, call: &str) {
        if self.plain { return self.always(i, Some(dst), call); }
        let _ = writeln!(self.out, "{{ uint32_t v = {fast}; if (UNLIKELY(v == SV_EMPTY)) {} {} = v; }}", self.slow(i, call), self.d(i, dst));
    }
    fn number(&mut self, i: usize, dst: u8, n: f64) {
        let d = self.d(i, dst);
        if let Some(smi) = smi(n) {
            let _ = writeln!(self.out, "{d} = {smi}u;");
            return;
        }
        let bits = crate::loop_opt::canonical_f64_bits(n);
        let next = self.consts.len();
        // The constants leave most of the root area to calls.
        if next >= 1 << 14 && !self.consts.contains_key(&bits) { return self.always(i, Some(dst), &format!("ln_box(vm, $T, u64_to_f64(UINT64_C(0x{bits:x})))")); }
        let k = *self.consts.entry(bits).or_insert(next);
        let _ = writeln!(self.out, "{{ uint32_t v = vm->lean_base[{k}]; if (UNLIKELY(v == 0)) {} {d} = v; }}", self.slow(i, &format!("ln_const(vm, $T, {k}u, UINT64_C(0x{bits:x}))")));
    }
    fn branch(&mut self, i: usize, cond: &str, target: usize) {
        let _ = writeln!(self.out, "if ({cond}) {}", self.jump(i, target));
    }
    /// `a === b` before instruction `i`. The name of a type is not worth making to compare it.
    fn strict_eq(&self, i: usize, a: u8, b: u8) -> String {
        self.type_test(i, a, b).or_else(|| self.type_test(i, b, a)).or_else(|| self.text_test(i, a, b)).or_else(|| self.text_test(i, b, a)).unwrap_or_else(|| format!("ln_seq(vm, {}, {})", self.u(i, a), self.u(i, b)))
    }
    fn type_test(&self, i: usize, value: u8, name: u8) -> Option<String> {
        let only = |r: u8| match self.webs.defs[self.webs.input[i][&r]].as_slice() { &[d] if d != usize::MAX => Some(d), _ => None };
        let (at, named) = (only(value)?, only(name)?);
        let (Op::TypeOf { src, .. }, Op::LoadStr { sid, .. }) = (self.fa.insts[at].op, self.fa.insts[named].op) else { return None };
        let tag = ["undefined", "object", "boolean", "number", "string", "symbol", "bigint", "function"].iter().position(|t| self.prep.view.string_entry(sid).is_some_and(|s| !s.is_two_byte && s.raw == t.as_bytes()))?;
        let kept = |j: usize| !self.fa.cfg_label_pcs.contains(&self.fa.insts[j].pc) && (j == i || !self.webs.output[j].contains_key(&src))
            && !matches!(self.fa.insts[j].op, Op::IterNext { dst, .. } if dst == src);
        // Only a value that is still live here is updated by a collection in between.
        (at < i && value != src && self.webs.input[i].contains_key(&src) && (at..=i).all(kept)).then(|| format!("ln_typeof(vm, cage, {}, {tag}u)", self.u(i, src)))
    }
    /// A comparison with a short literal reads only the other string.
    fn text_test(&self, i: usize, value: u8, text: u8) -> Option<String> {
        let &[d] = self.webs.defs[self.webs.input[i][&text]].as_slice() else { return None };
        let Op::LoadStr { sid, .. } = self.fa.insts.get(d)?.op else { return None };
        let s = self.prep.view.string_entry(sid).filter(|s| !s.is_two_byte && (1..=8).contains(&s.raw.len()))?;
        let bits = s.raw.iter().rev().fold(0u64, |v, &c| v << 8 | u64::from(c)) << (64 - s.raw.len() * 8);
        Some(format!("ln_literal(vm, {}, {}, {}u, UINT64_C(0x{bits:x}))", self.u(i, value), self.u(i, text), s.raw.len()))
    }
    fn compare(&mut self, i: usize, op: u32, a: u8, b: u8) {
        let (a, b) = (self.u(i, a), self.u(i, b));
        let slow = self.slow_cond(i, &format!("ln_cmp_slow(vm, $T, {op}u, {a}, {b})"));
        let _ = write!(self.out, "{{ uint32_t t = ln_cmp({op}u, {a}, {b}); if (UNLIKELY(t == 3u)) {slow} ");
    }

    /// Load or check the group of the object in `obj`: its number and that of `key` there.
    fn grouped(&self, i: usize, obj: u8, key: (u16, bool)) -> Option<(usize, usize)> {
        let g = self.group[self.webs.input[i][&obj]]?;
        Some((g, *self.groups[g].fields.get(&key)?))
    }

    fn inst(&mut self, i: usize) {
        if !self.plain { self.run(i); }
        let _ = write!(self.out, "{{ int ok = 1; ");
        self.operation(i);
        let next = i + 1 < self.fa.insts.len() && op_normal_succs(self.fa.insts[i].op, i, self.fa.insts.len(), &self.fa.pc_to_idx).contains(&Some(i + 1));
        if next && !self.plain && !self.before[i + 1].is_empty() { let _ = write!(self.out, "if (UNLIKELY(!ok)) goto P_{}; ", i + 1); }
        self.out += "}\n";
        for (first, run) in &self.runs {
            if self.plain || run.puts[run.puts.len() - 1] != i { continue; }
            let _ = writeln!(self.out, "ln_run_learn(vm, &R{first}, k{first}, {}, {}u); D_{first}: ;", self.first_site(run), run.puts.len());
        }
    }
    fn first_site(&self, run: &Run) -> String {
        let at = |i: usize| match self.fa.insts[i].op { Op::PutById { atom, ic, .. } => self.sites.iter().position(|s| *s == (atom, ic)), _ => None };
        format!("&sites[{}]", at(run.puts[0]).expect("a site"))
    }
    /// All stores of a run at once, when it has built the same object before.
    fn run(&mut self, first: usize) {
        let Some(run) = self.runs.remove(&first) else { return };
        let sites = self.sites.len();
        for &i in &run.puts { if let Op::PutById { atom, ic, .. } = self.fa.insts[i].op { let _ = self.site(atom, ic); } }
        // The stores of a large function can share a site, and `ln_run_learn` reads one after another.
        if self.sites.len() != sites + run.puts.len() { return; }
        let o = self.name(run.web);
        let last = run.puts[run.puts.len() - 1];
        let _ = writeln!(self.out, "k{first} = TAG({o}) == 0 ? LH({o}) & LMASK : 0; if (LIKELY(k{first} == R{first}.key) && LIKELY(R{first}.epoch == vm->proto_epoch) && LIKELY({o} - vm->nursery_start < vm->nursery_size)) {{ uint32_t p = {o} + R{first}.off;");
        for i in first..=last {
            if let Op::PutById { val, .. } = self.fa.insts[i].op {
                let k = run.puts.iter().position(|&p| p == i).expect("a store of the run");
                let _ = writeln!(self.out, "LF(p + {}u) = {};", k * 4, self.u(i, val));
            } else { self.operation(i); }
        }
        let _ = writeln!(self.out, "LH({o}) = (uint32_t)LH({o}) | ((uint64_t)R{first}.last << 32); goto D_{first}; }}");
        self.runs.insert(first, run);
    }

    #[allow(clippy::too_many_lines)]
    fn operation(&mut self, i: usize) {
        let inst = self.fa.insts[i].clone();
        let made = &self.webs.output[i];
        if !made.is_empty() && !matches!(inst.op, Op::IterNext { .. }) && made.values().all(|&w| self.again[w].is_some()) { return; }
        macro_rules! w { ($($t:tt)*) => {{ let _ = writeln!(self.out, $($t)*); }} }
        match inst.op {
            Op::Ret(r) => w!("return {};", self.u(i, r)),
            Op::RetUndef => w!("return SV_UNDEFINED;"),
            Op::Mov { dst, src } => w!("{} = {};", self.d(i, dst), self.u(i, src)),
            Op::LoadUndef(d) => w!("{} = SV_UNDEFINED;", self.d(i, d)),
            Op::LoadNull(d) => w!("{} = SV_NULL;", self.d(i, d)),
            Op::LoadTrue(d) => w!("{} = SV_TRUE;", self.d(i, d)),
            Op::LoadFalse(d) => w!("{} = SV_FALSE;", self.d(i, d)),
            Op::LoadZero(d) => self.number(i, d, 0.0),
            Op::LoadI8 { dst, imm } => self.number(i, dst, f64::from(imm)),
            Op::LoadI32 { dst, imm } => self.number(i, dst, f64::from(imm)),
            Op::LoadConstF64 { dst, idx } => self.number(i, dst, self.prep.view.const_f64(idx).unwrap_or(f64::NAN)),
            Op::LoadStr { dst, sid } => {
                let slow = self.slow(i, &format!("ln_str(vm, $T, {sid}u)"));
                w!("{{ uint32_t v = vm->mod_strings[{sid}u] | STAG_STRING; if (UNLIKELY(v == STAG_STRING)) {slow} {} = v; }}", self.d(i, dst));
            }
            Op::LoadGlobal(d) => w!("{} = vm->global_obj;", self.d(i, d)),
            Op::LoadThis(d) => w!("{} = {};", self.d(i, d), self.context(TV)),

            Op::Add { dst, a, b } => self.binop(i, dst, Some("ln_add"), ADD, self.u(i, a), self.u(i, b)),
            Op::AddN { dst, a, b } => self.binop(i, dst, Some("ln_add"), 0, self.u(i, a), self.u(i, b)),
            Op::Sub { dst, a, b } | Op::SubN { dst, a, b } => self.binop(i, dst, Some("ln_sub"), 1, self.u(i, a), self.u(i, b)),
            Op::Mul { dst, a, b } | Op::MulN { dst, a, b } => self.binop(i, dst, Some("ln_mul"), 2, self.u(i, a), self.u(i, b)),
            Op::Div { dst, a, b } | Op::DivN { dst, a, b } => self.binop(i, dst, None, 3, self.u(i, a), self.u(i, b)),
            Op::Mod { dst, a, b } => self.binop(i, dst, None, 4, self.u(i, a), self.u(i, b)),
            Op::BitAnd { dst, a, b } => self.binop(i, dst, Some("ln_and"), 5, self.u(i, a), self.u(i, b)),
            Op::BitOr { dst, a, b } => self.binop(i, dst, Some("ln_or"), 6, self.u(i, a), self.u(i, b)),
            Op::BitXor { dst, a, b } => self.binop(i, dst, Some("ln_xor"), 7, self.u(i, a), self.u(i, b)),
            Op::Shl { dst, a, b } => self.binop(i, dst, Some("ln_shl"), 8, self.u(i, a), self.u(i, b)),
            Op::Shr { dst, a, b } => self.binop(i, dst, Some("ln_shr"), 9, self.u(i, a), self.u(i, b)),
            Op::UShr { dst, a, b } => self.binop(i, dst, Some("ln_ushr"), 10, self.u(i, a), self.u(i, b)),
            Op::AddI8N { dst, src, imm } => self.binop(i, dst, Some("ln_add"), 0, self.u(i, src), int(imm)),
            Op::BitAndI8N { dst, src, imm } => self.binop(i, dst, Some("ln_and"), 5, self.u(i, src), int(imm)),
            Op::BitAndU16N { dst, src, imm } => self.binop(i, dst, Some("ln_and"), 5, self.u(i, src), int(imm)),
            Op::ShlI8 { dst, src, imm } => self.binop(i, dst, Some("ln_shl"), 8, self.u(i, src), int(imm & 31)),
            Op::ShrI8 { dst, src, imm } => self.binop(i, dst, Some("ln_shr"), 9, self.u(i, src), int(imm & 31)),
            Op::UShrI8 { dst, src, imm } => self.binop(i, dst, Some("ln_ushr"), 10, self.u(i, src), int(imm & 31)),
            Op::Neg { dst, src } => { let a = self.u(i, src); self.always(i, Some(dst), &format!("ln_unop(vm, $T, 0u, {a})")); }
            Op::BitNot { dst, src } => {
                let a = self.u(i, src);
                self.alloc(i, dst, &format!("TAG({a}) == STAG_SMI ? {a} ^ ~7u : SV_EMPTY"), &format!("ln_unop(vm, $T, 1u, {a})"));
            }
            Op::IncDec { dst, old, delta } => {
                let a = self.u(i, old);
                self.alloc(i, dst, &format!("ln_add({a}, {})", int(delta)), &format!("ln_incdec(vm, $T, {a}, {delta})"));
            }
            Op::Not { dst, src } => w!("{} = SVB(!ln_truthy(vm, {}));", self.d(i, dst), self.u(i, src)),
            Op::TypeOf { dst, src } => w!("{} = ln_typeof_val(vm, {});", self.d(i, dst), self.u(i, src)),

            Op::Eq { dst, a, b } | Op::Neq { dst, a, b } => {
                let (a, b, not) = (self.u(i, a), self.u(i, b), u32::from(matches!(inst.op, Op::Neq { .. })));
                let slow = self.slow_cond(i, &format!("ln_eq_slow(vm, $T, {a}, {b})"));
                w!("{{ uint32_t t = ln_eq({a}, {b}); if (UNLIKELY(t == 3u)) {slow} {} = SVB(t ^ {not}u); }}", self.d(i, dst));
            }
            Op::StrictEq { dst, a, b } => w!("{} = SVB({});", self.d(i, dst), self.strict_eq(i, a, b)),
            Op::StrictNeq { dst, a, b } => w!("{} = SVB(!{});", self.d(i, dst), self.strict_eq(i, a, b)),
            Op::Lt { dst, a, b } | Op::Le { dst, a, b } | Op::Gt { dst, a, b } | Op::Ge { dst, a, b } => {
                let op = match inst.op { Op::Lt { .. } => 0, Op::Le { .. } => 1, Op::Gt { .. } => 2, _ => 3 };
                self.compare(i, op, a, b);
                w!("{} = SVB(t); }}", self.d(i, dst));
            }
            Op::Jmp { target } | Op::Jmp32 { target } => w!("{}", self.jump(i, target)),
            Op::JTrue { cond, target } => self.branch(i, &format!("ln_truthy(vm, {})", self.u(i, cond)), target),
            Op::JFalse { cond, target } => self.branch(i, &format!("!ln_truthy(vm, {})", self.u(i, cond)), target),
            Op::JNullish { cond, target } => self.branch(i, &format!("ln_nullish({})", self.u(i, cond)), target),
            Op::JNotNullish { cond, target } => self.branch(i, &format!("!ln_nullish({})", self.u(i, cond)), target),
            Op::JTypeOf { src, tag, target } => self.branch(i, &format!("ln_typeof(vm, cage, {}, {tag}u)", self.u(i, src)), target),
            Op::JLess { a, b, target } | Op::JLessN { a, b, target } | Op::JLeN { a, b, target } => {
                self.compare(i, u32::from(matches!(inst.op, Op::JLeN { .. })), a, b);
                w!("if (t) {} }}", self.jump(i, target));
            }
            Op::JStrictEq { a, b, target } => self.branch(i, &self.strict_eq(i, a, b), target),
            Op::JStrictNeq { a, b, target } => self.branch(i, &format!("!{}", self.strict_eq(i, a, b)), target),
            Op::JStrictEqI8 { a, imm, target } => self.branch(i, &format!("ln_seq(vm, {}, {})", self.u(i, a), int(imm)), target),
            Op::JStrictNeqI8 { a, imm, target } => self.branch(i, &format!("!ln_seq(vm, {}, {})", self.u(i, a), int(imm)), target),
            Op::IncAndJLessN { ra, rb, target } => {
                let (a, b, d) = (self.u(i, ra), self.u(i, rb), self.d(i, ra));
                let slow = self.slow_cond(i, &format!("ln_incjl(vm, $T, {a}, {b}, &v)"));
                w!("{{ uint32_t v = ln_add({a}, {}), t = v == SV_EMPTY ? 3u : ln_cmp(0u, v, {b}); if (UNLIKELY(t == 3u)) {slow} {d} = v; if (t) {} }}", int(1), self.jump(i, target));
            }

            Op::NewObject { dst, cap } => {
                let c = cap.max(4);
                self.alloc(i, dst, &format!("ln_new_object(vm, cage, {c}u)"), &format!("ln_new_object_slow(vm, $T, {c}u)"));
            }
            Op::NewObjectWithBuffer { dst, tid } => self.alloc(i, dst, &format!("ln_new_literal(vm, cage, {tid}u)"), &format!("ln_new_literal_slow(vm, $T, {tid}u)")),
            Op::NewObjectWithProto { dst, proto, cap } => { let p = self.u(i, proto); self.always(i, Some(dst), &format!("ln_new_with_proto(vm, $T, {p}, {cap}u)")); }
            Op::NewArray { dst, cap } => self.always(i, Some(dst), &format!("ln_new_array(vm, $T, {}u)", cap.max(4))),
            Op::NewArrayWithBuffer { dst, tid } => self.always(i, Some(dst), &format!("ln_new_array_buf(vm, $T, {tid}u)")),
            Op::NewCell { dst, src } => {
                let v = self.u(i, src);
                self.alloc(i, dst, &format!("ln_new_cell(vm, cage, {v})"), &format!("ln_new_cell_slow(vm, $T, {v})"));
            }
            Op::NewClosure { dst, fn_id, nuv } => self.alloc(i, dst, &format!("ln_new_closure(vm, cage, {fn_id}u, {nuv}u, SV_UNDEFINED)"), &format!("ln_new_closure_slow(vm, $T, {fn_id}u, {nuv}u, SV_UNDEFINED)")),
            Op::NewClosure1 { dst, fn_id, uv } => {
                let v = self.u(i, uv);
                self.alloc(i, dst, &format!("ln_new_closure(vm, cage, {fn_id}u, 1u, {v})"), &format!("ln_new_closure_slow(vm, $T, {fn_id}u, 1u, {v})"));
            }
            Op::GetById { dst, obj, atom, ic } => {
                let (site, o) = (self.site(atom, ic), self.u(i, obj));
                if self.plain { self.always(i, Some(dst), &format!("ln_get(vm, $T, {o}, {site})")); return; }
                if let Some((g, k)) = self.grouped(i, obj, (atom, false)) {
                    let slow = self.slow(i, &format!("ln_get_in(vm, $T, {o}, {site}, &G{g}.key, {k}u)"));
                    let check = if self.before[i].contains(&(g, false)) { String::new() } else { format!("ln_check(cage, {o}, G{g}.key.key) && ") };
                    w!("{{ uint32_t v, f; if ({check}LIKELY((f = G{g}.off[{k}]) != 0)) v = LF({o} + f); else {slow} {} = v; }}", self.d(i, dst));
                    return;
                }
                let slow = self.slow(i, &format!("ln_get(vm, $T, {o}, c)"));
                w!("{{ uint32_t v; LSite *c = {site}; if (ln_hit(cage, {o}, c)) v = LF({o} + c->off); else {slow} {} = v; }}", self.d(i, dst));
            }
            Op::PutById { obj, val, atom, ic } => {
                let (site, o, x) = (self.site(atom, ic), self.u(i, obj), self.u(i, val));
                if self.plain { self.always(i, None, &format!("ln_put(vm, $T, {o}, {x}, {site})")); return; }
                if let Some((g, k)) = self.grouped(i, obj, (atom, true)) {
                    let slow = self.slow(i, &format!("ln_put_in(vm, $T, {o}, {x}, {site}, &G{g}.key, {k}u)"));
                    let check = if self.before[i].contains(&(g, false)) { String::new() } else { format!("ln_check(cage, {o}, G{g}.key.key) && ") };
                    let barrier = if self.before[i].contains(&(g, true)) { String::new() } else { format!("ln_remember(vm, {o}); ") };
                    w!("{{ uint32_t v, f; if ({check}LIKELY((f = G{g}.off[{k}]) != 0)) {{ LF({o} + f) = {x}; {barrier}}} else {slow} }}");
                    return;
                }
                let slow = self.slow(i, &format!("ln_put(vm, $T, {o}, {x}, c)"));
                w!("{{ uint32_t v; LSite *c = {site}; if (UNLIKELY(!ln_put_hit(vm, cage, {o}, {x}, c))) {slow} }}");
            }
            Op::GetGlobalById { dst, atom, ic } => { let site = self.site(atom, ic); self.alloc(i, dst, &format!("ln_global(vm, cage, {site})"), &format!("ln_gget(vm, $T, {site})")); }
            Op::PutGlobalById { val, atom, ic } => { let (site, x) = (self.site(atom, ic), self.u(i, val)); self.always(i, None, &format!("ln_put_global(vm, $T, {x}, {site})")); }
            Op::GetByVal { dst, obj, key } => {
                let (o, k) = (self.u(i, obj), self.u(i, key));
                self.alloc(i, dst, &format!("ln_at(cage, {o}, {k})"), &format!("ln_gbv(vm, $T, {o}, {k})"));
            }
            Op::GetByIdx { dst, obj, idx } => {
                let o = self.u(i, obj);
                self.alloc(i, dst, &format!("ln_elem(cage, {o}, {idx}u)"), &format!("ln_gbv(vm, $T, {o}, {})", int(idx)));
            }
            Op::PutByVal { obj, key, val } => { let (o, k, x) = (self.u(i, obj), self.u(i, key), self.u(i, val)); self.always(i, None, &format!("ln_pbv(vm, $T, {o}, {k}, {x})")); }
            Op::PutByIdx { obj, val, idx } => { let (o, x) = (self.u(i, obj), self.u(i, val)); self.always(i, None, &format!("ln_pbv(vm, $T, {o}, {}, {x})", int(idx))); }
            Op::ArrayPush { arr, val } => { let (o, x) = (self.u(i, arr), self.u(i, val)); self.always(i, None, &format!("ln_push(vm, $T, {o}, {x})")); }
            Op::GetLength { dst, obj } => { let o = self.u(i, obj); self.alloc(i, dst, &format!("ln_len(cage, {o})"), &format!("ln_len_slow(vm, $T, {o})")); }
            Op::PutOwnBySlot { obj, slot, val } => {
                let (o, x) = (self.u(i, obj), self.u(i, val));
                let slow = self.slow(i, &format!("ln_own_slot(vm, $T, {o}, {slot}u, {x})"));
                w!("{{ uint32_t v, h = TAG({o}) == 0 ? (uint32_t)LH({o}) : 0; if (LIKELY((h & (0xffu | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO)) == CELL_OBJECT && {slot}u < (h >> 16))) ln_store(vm, cage, {o}, {}u, {x}); else {slow} }}", 16 + usize::from(slot) * 4);
            }
            Op::DeleteById { dst, obj, atom } => { let o = self.u(i, obj); self.always(i, Some(dst), &format!("ln_delete_id(vm, $T, {o}, {atom}u)")); }
            Op::DeleteByVal { dst, obj, key } => { let (o, k) = (self.u(i, obj), self.u(i, key)); self.always(i, Some(dst), &format!("ln_delete(vm, $T, {o}, {k})")); }
            Op::DefineOwn { obj, key, val, flags } => { let (o, k, x) = (self.u(i, obj), self.u(i, key), self.u(i, val)); self.always(i, None, &format!("ln_define(vm, $T, {o}, {k}, {x}, {flags}u)")); }
            Op::InstanceOf { dst, lhs, rhs } => { let (a, b) = (self.u(i, lhs), self.u(i, rhs)); self.always(i, Some(dst), &format!("ln_instanceof(vm, $T, {a}, {b})")); }
            Op::In { dst, key, obj } => { let (k, o) = (self.u(i, key), self.u(i, obj)); self.always(i, Some(dst), &format!("ln_in(vm, $T, {k}, {o})")); }

            Op::SetClosureUpval { cl, idx, val } => w!("ln_store(vm, cage, {}, {}u, {});", self.u(i, cl), 24 + usize::from(idx) * 4, self.u(i, val)),
            Op::GetUpval { dst, idx } => w!("{} = LF({} + {}u);", self.d(i, dst), self.context(CL), 24 + usize::from(idx) * 4),
            Op::GetUpvals { dst, start, count } => {
                for k in 0..count {
                    if self.again[self.webs.output[i][&(dst + k)]].is_none() { w!("{} = LF({} + {}u);", self.d(i, dst + k), self.context(CL), 24 + usize::from(start + k) * 4); }
                }
            }
            Op::LoadCell { dst, cell } => w!("{} = LF({} - STAG_CELL + 8u);", self.d(i, dst), self.u(i, cell)),
            Op::StoreCell { cell, val } => w!("ln_store(vm, cage, {} - STAG_CELL, 8u, {});", self.u(i, cell), self.u(i, val)),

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
            Op::Construct { dst, base, argc } => {
                let args: Vec<String> = (0..argc).map(|k| self.u(i, base + 2 + k)).collect();
                let cv = self.u(i, base);
                self.always(i, Some(dst), &format!("({}ln_new(vm, $T + {argc}, {cv}, &($T)->v, {argc}u))", in_slots(&args)));
            }
            Op::CallBuiltin { dst, bid, base, argc } => {
                if let Some(c) = crate::filtered_copy::find(self.fa, &self.prep.view, i) {
                    let ids: String = c.excluded.iter().map(|id| format!("{id}, ")).collect();
                    w!("if ({} == {} && ln_copy(vm, UINT64_C({}), {}, {}, {}, {}u, {}u, {}u, (const uint32_t[]){{ {ids}}}, {}u)) {}", self.u(i, c.argument), self.u(i, c.source), c.site,
                        self.u(i, c.source), self.u(i, c.dest), self.u(i, c.holder), c.atom, self.fa.fn_id, c.ic, c.excluded.len(), self.jump(i, c.after));
                }
                let args: Vec<String> = (0..argc).map(|k| self.u(i, base + k)).collect();
                self.always(i, Some(dst), &format!("({}ln_builtin(vm, $T + {argc}, {bid}u, &($T)->v, {argc}u))", in_slots(&args)));
            }
            Op::Throw(r) => w!("ln_throw(vm, {}); {}", self.u(i, r), self.throw(i)),
            Op::ThrowError { kind, msg } => self.always(i, None, &format!("ln_throw_error(vm, $T, {kind}u, {msg}u)")),
            Op::RequireObject { src } => {
                let slow = self.slow(i, "ln_require(vm, $T)");
                w!("if (UNLIKELY(ln_nullish({}))) {{ uint32_t v; {slow} }}", self.u(i, src));
            }
            Op::IterOpen { dst, src } => { let x = self.u(i, src); self.always(i, Some(dst), &format!("ln_iter_open(vm, $T, {x})")); }
            Op::IterNext { dst, iter, next, target } => {
                let (it, nx, d) = (self.u(i, iter), self.u(i, next), self.u(i, dst));
                let call = self.slow_cond(i, &format!("ln_iter_next(vm, $T, {it}, {nx}, &x)"));
                w!("{{ uint32_t v, t, x = SV_UNDEFINED; {call} if (t) {} {d} = x; }}", self.jump(i, target));
            }
            Op::IterClose { iter, flags } => { let x = self.u(i, iter); self.always(i, None, &format!("ln_iter_close(vm, $T, {x}, {flags}u)")); }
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

fn function(prep: &PreparedModule<'_>, prefix: &str, fa: &FuncAnalysis, lean: &BTreeSet<u32>, targets: &Targets, consts: &mut BTreeMap<u64, usize>, code: usize) -> String {
    let webs = webs(fa);
    let again = again(fa, &webs);
    let ctx = live_context(fa, &webs, &again);
    let params = params(fa);
    let extra = params.saturating_sub(4);
    let mut slot = vec![None; webs.regs.len()];
    // The slot of the rest array is not a register.
    let mut by_reg: BTreeMap<usize, usize> = (0..extra).map(|k| (if k + 5 == params && rest(fa).is_some() { 256 } else { k + 4 }, k)).collect();
    let mut receiver_live = false;
    let mut calls = false;
    for i in (0..fa.insts.len()).filter(|&i| is_call(fa.insts[i].op)) {
        calls = true;
        // Values of one register never live at the same time.
        for web in across(fa, &webs, i).into_iter().filter(|&w| again[w].is_none()) {
            let next = by_reg.len();
            slot[web] = Some(*by_reg.entry(usize::from(webs.regs[web])).or_insert(next));
        }
        receiver_live |= ctx_after(fa, &ctx, i)[TV];
    }
    let mut nslots = by_reg.len();
    let mut ctx_slot = [None; 2];
    if receiver_live { ctx_slot[TV] = Some(nslots); nslots += 1; }
    let rest_slot = rest(fa).map_or(0, |_| (params - 1).checked_sub(4).unwrap_or_else(|| { nslots += 1; nslots - 1 }));
    // @ref LLP 0024#245-stack-traces — even a dead closure can be a stack cutoff.
    // Keep it adjacent to the position regardless of the spill count at the next call.
    ctx_slot[CL] = Some(nslots);
    nslots += 1;
    let runs = runs(fa, &webs);
    let (groups, group) = groups(fa, &webs, &runs);
    let (before, after) = facts(fa, &webs, &group, &runs.values().flat_map(|run| run.puts.iter().copied()).collect());
    let mut l = Lean { targets, prep, prefix, fa, lean, consts, webs, again, groups, group, runs, before, after, plain: false, ctx, slot, ctx_slot, nslots, rest_slot, code, sites: Vec::new(), out: String::new() };
    for i in 0..fa.insts.len() {
        let _ = write!(l.out, "F_{i}: ; ");
        l.inst(i);
    }
    l.out += "return SV_UNDEFINED;\n";
    l.plain = true;
    let mut todo: BTreeSet<usize> = (0..fa.insts.len()).filter(|&i| !l.before[i].is_empty()).collect();
    while let Some(i) = todo.pop_first() {
        let _ = write!(l.out, "P_{i}: ; ");
        l.inst(i);
        if op_normal_succs(fa.insts[i].op, i, fa.insts.len(), &fa.pc_to_idx).contains(&Some(i + 1)) { let _ = writeln!(l.out, "goto {};", l.at(i + 1)); }
    }
    for (k, h) in fa.handlers.iter().enumerate() {
        let to = fa.pc_to_idx[&(h.handler_pc as usize)];
        let exc = l.webs.exc[k];
        let names = l.webs.input[to].values().copied().filter(|&w| w != exc).collect();
        let a = l.around_names(to, names, l.ctx[to]);
        let code = format!("H_{k}: if (vm->status != DISPATCH_THROW) return SV_EMPTY; {{ uint32_t v; {}v = ln_catch(vm, {}); {}if (v == SV_EMPTY) return SV_EMPTY; {} = v; {} goto F_{}; }}\n", a.spill, a.top, a.reload, l.name(exc), l.backedge(h.handler_pc as usize), to);
        l.out += &code;
    }

    let mut c = format!("static uint32_t {prefix}_lean_{}(VmState *vm, LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3) {{\nuint8_t *cage = vm->cage_base;\n", fa.fn_id);
    if !l.sites.is_empty() {
        let _ = write!(c, "static LSite sites[] = {{");
        for (atom, ic) in &l.sites { let _ = write!(c, "{{ .atom = {atom}, .fn = {}, .ic = {ic} }},", fa.fn_id); }
        c += "};\n";
    }
    for (k, g) in l.groups.iter().enumerate() {
        let _ = writeln!(c, "static struct {{ LShape key; uint32_t off[{}]; }} G{k} = {{ {{ .fields = {}u }} }};", g.fields.len(), g.fields.len());
    }
    for first in l.runs.keys() { let _ = writeln!(c, "static LRun R{first} = {{ 1 }}; uint64_t k{first} = 0;"); }
    let entry: BTreeMap<u8, usize> = l.webs.input.first().cloned().unwrap_or_default();
    let mut init = String::new();
    for (web, slot) in l.slot.iter().enumerate() {
        if slot.is_none() && l.again[web].is_none() { let _ = write!(c, "uint32_t r{web} = SV_UNDEFINED; "); }
    }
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
    for k in (0..nslots).filter(|k| !set.contains(k)) { let _ = write!(init, "S[{k}].v = 0; "); }
    if calls { init += &format!("\nif (LN_STACK_FULL(S)) return ln_overflow(vm, S + {nslots});"); }
    let _ = writeln!(c, "\n{init}\n{{ uint32_t v; {}}}", { let a = l.around_names(0, entry.values().copied().collect(), l.ctx[0]);
        format!("if (UNLIKELY(--vm->fuel_budget_left == 0)) {{ uint32_t v; {}v = ln_refill(vm, {}); {}if (v == SV_EMPTY) return SV_EMPTY; }} ", a.spill, a.top, a.reload) });
    c += &l.out;
    c += "}\n";
    c
}

/// Functions of the module that this unit holds. The frame-based code has whole-loop forms for numbers
/// and elements, so only large programs without many such loops come here. `IBEX_AOT_LEAN` overrides that,
/// and its value `stress` keeps this code under GC stress, where every allocation collects.
pub(crate) fn plan(prep: &PreparedModule<'_>, opts: &crate::EmitOptions) -> BTreeSet<u32> {
    let fas = || prep.analyses.iter().flatten();
    let wanted = match std::env::var("IBEX_AOT_LEAN").as_deref() {
        Ok("0") => false,
        Ok("1" | "stress") => true,
        _ => {
            let total: usize = fas().map(|fa| fa.insts.len()).sum();
            // Only the interpreter charges the traps of a proxy as it should.
            let proxies = (0..prep.view.header.num_strings).any(|id| prep.view.string_entry(id).is_some_and(|s| s.raw == b"Proxy"));
            // A host with its own `main` installs an interrupt handle, so `ln_enter` would never use this code.
            opts.emit_main && !proxies && fas().count() >= 320 && fas().map(loop_arithmetic).sum::<usize>() * 20 < total
        }
    };
    if wanted { fas().filter(|fa| supported(fa)).map(|fa| fa.fn_id).collect() } else { BTreeSet::new() }
}
/// Arithmetic and element accesses inside loops.
fn loop_arithmetic(fa: &FuncAnalysis) -> usize {
    let loops: Vec<_> = fa.insts.iter().filter_map(|i| i.op.jump_target().filter(|&t| t <= i.pc).map(|t| t..=i.pc)).collect();
    fa.insts.iter().filter(|i| loops.iter().any(|l| l.contains(&i.pc)) && matches!(i.op, Op::Add { .. } | Op::AddN { .. } | Op::Sub { .. } | Op::SubN { .. } | Op::Mul { .. } | Op::MulN { .. }
        | Op::Div { .. } | Op::DivN { .. } | Op::Mod { .. } | Op::BitAnd { .. } | Op::BitOr { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. }
        | Op::AddI8N { .. } | Op::BitAndI8N { .. } | Op::BitAndU16N { .. } | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } | Op::GetByVal { .. } | Op::PutByVal { .. })).count()
}

pub(crate) fn emit(prep: &PreparedModule<'_>, prefix: &str, lean: &BTreeSet<u32>) -> String {
    let mut consts = BTreeMap::new();
    let targets = Targets::infer(prep);
    let mut code = String::new();
    let fas = || lean.iter().map(|&id| prep.analyses[id as usize].as_ref().expect("a compiled function"));
    let (mut before, mut counted) = (0, 0);
    for fa in fas() {
        before += (counted..fa.fn_id).filter_map(|id| prep.view.function_meta(id)).map(|m| m.code_len as usize).sum::<usize>();
        counted = fa.fn_id;
        code += &function(prep, prefix, fa, lean, &targets, &mut consts, before);
    }
    let stress = u32::from(std::env::var("IBEX_AOT_LEAN").is_ok_and(|v| v == "stress"));
    let mut out = format!("#define LN_FUNCS {}u\n#define LN_STRESS {stress}\n{}", prep.nf, concat!(include_str!("../../ibex-vm/src/dispatch_append_run.h"), include_str!("append_loop.c"), include_str!("filtered_copy.c"), include_str!("lean.h")));
    for id in lean { let _ = writeln!(out, "static uint32_t {prefix}_lean_{id}(VmState *vm, LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3);"); }
    out += &code;
    out += "static const LEntry ln_tab[LN_FUNCS] = {\n";
    for fa in fas() { let _ = writeln!(out, "[{}] = {{ {prefix}_lean_{}, {}, {}, {} }},", fa.fn_id, fa.fn_id, params(fa), fa.meta.flags, rest(fa).map_or(0, |start| u16::from(start) + 1)); }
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
