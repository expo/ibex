//! Copies of small functions inside the functions that call them.
//!
//! @ref LLP 0024#2410-copied-functions — which calls get a copy, and what guards it
use super::known::{self, To, Way};
use super::targets::{Held, Targets};
use super::{GENERATOR, Lean, Part, Webs, calls, field, is_numeric, rest, webs};
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, Inst, RegSet, op_use_def};
use ibex_bc::liveness::compute_liveness;
use std::collections::{BTreeMap, BTreeSet};

/// The largest function to copy, twice of it for one that mostly computes, the limit for a private function with one
/// call site, how deep copies nest, and the size of a function that takes no more of them.
const SMALL: usize = 24;
const ONCE: usize = 60;
const DEPTH: usize = 4;
const LARGE: usize = 1500;

/// A function with copies of others in the place of calls. Each copy keeps the call behind it, for any other callee.
#[derive(Clone)]
pub(super) struct Body {
    pub fa: FuncAnalysis,
    /// The copy that each instruction belongs to, where 0 is the function itself, and its position in the original.
    pub of: Vec<usize>,
    pub at: Vec<usize>,
    pub copies: Vec<Copied>,
    pub forms: BTreeMap<usize, Form>,
    /// Calls that run when a guard fails.
    pub cold: BTreeSet<usize>,
    /// The names of the properties of objects that ways make.
    pub literals: Vec<Vec<u32>>,
}
#[derive(Clone)]
pub(super) struct Copied {
    pub fn_id: u32,
    /// What is known about its closure.
    pub closure: Held,
    /// The copy with the call, and the position of the call there.
    pub up: usize,
    pub call: usize,
    /// Its registers follow those of the caller.
    pub first: usize,
    pub regs: usize,
}
/// What an instruction stands for that no bytecode has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Form {
    /// `GetByIdx`: a variable that the closure `obj` has captured.
    Captured,
    /// `JNullish`: go to the call unless this is the function in `cond`. It can be nothing else when `sure`.
    Is { f: u32, sure: bool },
    /// `JNullish`: go to the call unless `cond` is this function, or any compiled one, with the usual `call` or `apply`.
    Through(Option<u32>, &'static str),
    /// `JNullish`: go to the call unless the property of the object in `cond` is this method or getter.
    Has(u16, Part),
    /// `LoadGlobal`: the function that the guard before has found.
    Found,
    /// `Jmp` to the next instruction, where this copy starts. A way pays its fuel later.
    Enter(usize),
    Room(usize),
    /// `Jmp` to the next instruction: take fuel for so many functions and rounds of loops.
    Spend(u32),
    /// The result is empty where the instruction would call something.
    Quiet,
    /// `GetById`: the callee of a method call.
    Method,
    /// `JNullish`: go to the call when `cond` is empty.
    Missed,
    /// `JNullish`: go to the call unless `cond` is `Object.prototype.hasOwnProperty`.
    Own,
    /// `NewObject` with all of these properties, which the next instructions set.
    Literal(usize),
    /// `LoadGlobal`: a number with these bits.
    Number(u64),
    /// `Throw`: call the `undefined` in it, which can only fail.
    Refused,
}

impl Body {
    pub fn new(fa: &FuncAnalysis) -> Self {
        let regs = usize::from(fa.meta.num_regs);
        Self {
            fa: fa.clone(), of: vec![0; fa.insts.len()], at: fa.insts.iter().map(|i| i.pc).collect(),
            copies: vec![Copied { fn_id: fa.fn_id, closure: Held::Closure(fa.fn_id), up: 0, call: 0, first: 0, regs }], forms: BTreeMap::new(), cold: BTreeSet::new(), literals: Vec::new(),
        }
    }
    /// The function that instruction `i` comes from.
    pub fn origin(&self, i: usize) -> u32 { self.copies[self.of[i]].fn_id }
    pub fn part(&self, i: usize) -> Option<(u16, Part)> { if let Some(&Form::Has(atom, part)) = self.forms.get(&i) { Some((atom, part)) } else { None } }
    /// The copy that owns register `r` at instruction `i`.
    pub fn owner(&self, i: usize, r: u8) -> usize {
        let mut copy = self.of[i];
        while usize::from(r) < self.copies[copy].first { copy = self.copies[copy].up; }
        copy
    }
    /// Instruction `i` and the calls around it as `(copy, fn_id, pc)` from the outside.
    pub fn trail(&self, i: usize) -> Vec<(usize, u32, usize)> {
        let (mut copy, mut at, mut trail) = (self.of[i], self.at[i], Vec::new());
        loop {
            let c = &self.copies[copy];
            trail.push((copy, c.fn_id, at));
            if copy == 0 { break; }
            (copy, at) = (c.up, c.call);
        }
        trail.reverse();
        trail
    }
}

/// Can `f` be copied into a call with `argc` arguments? A copy has another closure.
fn copyable(prep: &PreparedModule<'_>, f: &FuncAnalysis, argc: usize, sites: usize) -> bool {
    let limit = if sites == 1 { ONCE } else if is_numeric(prep, f) { 2 * SMALL } else { SMALL };
    f.insts.len() <= limit && f.handlers.is_empty() && (!f.has_loops || sites == 1) && f.meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR == 0
        && !f.insts.iter().any(|i| matches!(i.op, Op::CallBuiltin { bid: GENERATOR, .. }))
        && rest(f).is_none_or(|start| argc <= usize::from(start) + 2 && applies(prep, f).is_some())
}

/// The registers of the array of further arguments, and the calls `g.apply(this, list)` with it, when it has no other
/// use. A copy passes the arguments themselves.
fn applies(prep: &PreparedModule<'_>, f: &FuncAnalysis) -> Option<BTreeSet<usize>> {
    let webs = webs(f);
    let made = f.insts.iter().position(|i| matches!(i.op, Op::NewRestArray { .. }))?;
    let mut names: BTreeSet<usize> = webs.output[made].values().copied().collect();
    let mut found = BTreeSet::from([made]);
    for (i, inst) in f.insts.iter().enumerate().skip(made + 1) {
        let named = |r: u8| webs.input[i].get(&r).is_some_and(|web| names.contains(web));
        match inst.op {
            Op::Mov { dst, src } if named(src) => { names.insert(webs.output[i][&dst]); }
            Op::CallProp2 { obj, a0, a1, atom, .. } if named(a1) && !named(obj) && !named(a0) && calls::named(prep, atom) == Some(b"apply") => {}
            op if op_use_def(op, f.meta.num_regs).0.iter().any(named) => return None,
            _ => continue,
        }
        found.insert(i);
    }
    names.iter().all(|&web| webs.defs[web].len() == 1).then_some(found)
}

/// The callee, receiver, arguments and result of a call. The callee of a method call is known to its site.
pub(super) type CallParts = (Option<u8>, Option<u8>, Vec<u8>, u8);
pub(super) fn call_parts(op: Op) -> Option<CallParts> {
    Some(match op {
        Op::Call { dst, base, argc } => (Some(base), Some(base + 1), (0..argc).map(|k| base + 2 + k).collect(), dst),
        Op::Call0 { dst, callee } => (Some(callee), None, vec![], dst),
        Op::Call1 { dst, callee, a0 } => (Some(callee), None, vec![a0], dst),
        Op::Call2 { dst, callee, a0, a1 } => (Some(callee), None, vec![a0, a1], dst),
        Op::Call3 { dst, callee, a0, a1, a2 } => (Some(callee), None, vec![a0, a1, a2], dst),
        Op::CallThis0 { dst, callee, this_r } => (Some(callee), Some(this_r), vec![], dst),
        Op::CallThis1 { dst, callee, this_r, a0 } => (Some(callee), Some(this_r), vec![a0], dst),
        Op::CallThis2 { dst, callee, this_r, a0, a1 } => (Some(callee), Some(this_r), vec![a0, a1], dst),
        Op::CallProp0 { dst, obj, .. } => (None, Some(obj), vec![], dst),
        Op::CallProp1 { dst, obj, a0, .. } => (None, Some(obj), vec![a0], dst),
        Op::CallProp2 { dst, obj, a0, a1, .. } => (None, Some(obj), vec![a0, a1], dst),
        Op::GetById { dst, obj, .. } => (None, Some(obj), vec![], dst),
        _ => return None,
    })
}
/// The same for a call with this guard: `f.call(this, ...args)` calls `f`.
pub(super) fn guarded_parts(op: Op, form: Form) -> CallParts {
    let (callee, this, mut args, dst) = call_parts(op).expect("a call");
    if !matches!(form, Form::Through(..)) { return (callee, this, args, dst); }
    let own = (!args.is_empty()).then(|| args.remove(0));
    (this, own, args, dst)
}

/// The function to copy in the place of instruction `i`, its closure and its guard.
pub(super) fn chosen(prep: &PreparedModule<'_>, targets: &Targets, body: &Body, webs: &Webs, i: usize) -> Option<(u32, Held, Form)> {
    let op = body.fa.insts[i].op;
    let (callee, ..) = call_parts(op)?;
    let held = |r: u8| {
        let held = targets.of(prep, body, webs, webs.input[i][&r], 0);
        let f = held.likely()?;
        let sure = held.closure().is_some() && targets.is_sure(f);
        Some((f, if sure { held } else { Held::Closure(f) }, sure))
    };
    Some(match op {
        Op::GetById { atom, .. } => { let f = targets.getter(atom)?; (f, Held::Closure(f), Form::Has(atom, Part::Getter(f))) }
        Op::CallProp0 { obj, atom, .. } | Op::CallProp1 { obj, atom, .. } | Op::CallProp2 { obj, atom, .. } if calls::named(prep, atom) == Some(b"call") => {
            let (f, closure, _) = held(obj)?;
            (f, closure, Form::Through(Some(f), "call"))
        }
        Op::CallProp0 { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. } => {
            if calls::is_builtin(prep, atom) { return None; }
            let f = targets.method(prep, atom)?;
            (f, Held::Closure(f), Form::Has(atom, Part::Method(f)))
        }
        _ => { let (f, closure, sure) = held(callee?)?; (f, closure, Form::Is { f, sure }) }
    })
}

/// Read a method first when a getter most likely gives it, as for the exports of a module. That makes its callee known.
fn split(prep: &PreparedModule<'_>, targets: &Targets, mut body: Body) -> Body {
    let callee = body.copies[0].regs as u8;
    let reads: BTreeMap<usize, (Op, Op)> = body.fa.insts.iter().enumerate().filter_map(|(i, inst)| {
        let (obj, atom, ic, call) = match inst.op {
            Op::CallProp0 { dst, obj, atom, ic } => (obj, atom, ic, Op::CallThis0 { dst, callee, this_r: obj }),
            Op::CallProp1 { dst, obj, a0, atom, ic } => (obj, atom, ic, Op::CallThis1 { dst, callee, this_r: obj, a0 }),
            Op::CallProp2 { dst, obj, a0, a1, atom, ic } => (obj, atom, ic, Op::CallThis2 { dst, callee, this_r: obj, a0, a1 }),
            _ => return None,
        };
        (callee < 200 && targets.is_exported(atom)).then_some((i, (Op::GetById { dst: callee, obj, atom, ic }, call)))
    }).collect();
    if reads.is_empty() { return body; }
    body.copies[0].regs += 1;
    splice(prep, &body, &BTreeMap::new(), &BTreeMap::new(), &reads)
}

/// Instructions outside try handlers whose every path ends in `Throw`.
fn cold_throws(fa: &FuncAnalysis) -> BTreeSet<usize> {
    let n = fa.insts.len();
    let handled = |pc: usize| fa.handlers.iter().any(|h| (h.try_start..h.try_end).contains(&(pc as u32)));
    let mut cold: BTreeSet<usize> = (0..n).filter(|&i| matches!(fa.insts[i].op, Op::Throw(_) | Op::ThrowError { .. }) && !handled(fa.insts[i].pc)).collect();
    if cold.is_empty() { return cold; }
    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..n).rev() {
            if cold.contains(&i) || handled(fa.insts[i].pc) { continue; }
            let op = fa.insts[i].op;
            if matches!(op, Op::Ret(_) | Op::RetUndef) { continue; }
            let falls = !matches!(op, Op::Jmp { .. } | Op::Jmp32 { .. } | Op::Throw(_) | Op::ThrowError { .. });
            let next_ok = !falls || (i + 1 < n && cold.contains(&(i + 1)));
            let jump_ok = op.jump_target().is_none_or(|t| fa.pc_to_idx.get(&t).is_some_and(|&j| cold.contains(&j)));
            if next_ok && jump_ok { cold.insert(i); changed = true; }
        }
    }
    cold
}

/// `id` with copies of the small functions that it most likely calls.
pub(super) fn body(prep: &PreparedModule<'_>, targets: &Targets, lean: &BTreeSet<u32>, fa: &FuncAnalysis) -> Body {
    let mut body = split(prep, targets, Body::new(fa));
    for round in 0..DEPTH {
        body.cold.extend(cold_throws(&body.fa));
        let webs = webs(&body.fa);
        let ways = if round == 0 { known::ways(prep, targets, lean, &mut body, &webs) } else { BTreeMap::new() };
        let mut taken: BTreeMap<usize, (&FuncAnalysis, Held, Form)> = BTreeMap::new();
        let mut size = body.fa.insts.len() + ways.values().map(|way| way.steps.len()).sum::<usize>();
        for i in 0..body.fa.insts.len() {
            if body.cold.contains(&i) || body.forms.contains_key(&i) || ways.contains_key(&i) { continue; }
            let Some((f, closure, form)) = chosen(prep, targets, &body, &webs, i) else { continue };
            let argc = guarded_parts(body.fa.insts[i].op, form).2.len();
            let sites = if body.of[i] == 0 || targets.call_sites(body.origin(i)) == 1 { targets.call_sites(f) } else { usize::MAX };
            let Some(g) = prep.analyses[f as usize].as_ref().filter(|g| lean.contains(&f) && copyable(prep, g, argc, sites)) else { continue };
            let c = &body.copies[body.of[i]];
            if size > LARGE || c.first + c.regs + usize::from(g.meta.num_regs) + 1 > 250 || body.trail(i).iter().any(|&(_, up, _)| up == f) { continue; }
            size += g.insts.len();
            taken.insert(i, (g, closure, form));
        }
        if taken.is_empty() && ways.is_empty() { break; }
        body = splice(prep, &body, &taken, &ways, &BTreeMap::new());
    }
    body
}

/// A body that grows instruction by instruction.
struct Growing { new: Body, ops: Vec<Op> }
impl Growing {
    fn put(&mut self, op: Op, form: Option<Form>, of: usize, at: usize) -> usize {
        let i = self.ops.len();
        self.ops.push(op);
        self.new.of.push(of);
        self.new.at.push(at);
        if let Some(form) = form { self.new.forms.insert(i, form); }
        i
    }
}
/// Where a jump goes: an old instruction, or a position of a copy, whose end is `usize::MAX`.
type Place = Result<usize, (usize, usize)>;

/// Put the functions in `taken` and the `ways` before the calls at those instructions, and both of `reads` in their place.
fn splice(prep: &PreparedModule<'_>, body: &Body, taken: &BTreeMap<usize, (&FuncAnalysis, Held, Form)>, ways: &BTreeMap<usize, Way>, reads: &BTreeMap<usize, (Op, Op)>) -> Body {
    let old = &body.fa;
    // A literal that only a way reads: what fills it, which stays in registers.
    let left: BTreeMap<usize, Option<Op>> = ways.values().flat_map(|way| &way.given)
        .flat_map(|g| g.stores.iter().map(|s| (s.at, (s.again.is_none() && s.kept != s.val).then_some(Op::Mov { dst: s.kept, src: s.val }))).chain([(g.made, None)])).collect();
    let mut to = Growing { new: Body { of: Vec::new(), at: Vec::new(), forms: BTreeMap::new(), cold: BTreeSet::new(), ..body.clone() }, ops: Vec::new() };
    let mut moved = Vec::new();
    let mut inside = BTreeMap::new();
    let mut jumps: Vec<(usize, Place)> = Vec::new();
    for (i, inst) in old.insts.iter().enumerate() {
        moved.push(to.ops.len());
        if let Some(&op) = left.get(&i) {
            if let Some(op) = op { to.put(op, None, body.of[i], body.at[i]); }
            continue;
        }
        if let Some(way) = ways.get(&i) { follow(&mut to, body, i, way, &mut inside, &mut jumps); }
        if let Some(&(f, closure, form)) = taken.get(&i) {
            copy(prep, &mut to, body, i, (f, closure, form), &mut inside, &mut jumps);
            to.new.cold.insert(to.ops.len());
            if let (Form::Is { sure: true, .. }, Some((Some(callee), ..))) = (form, call_parts(inst.op)) {
                to.put(Op::Throw(callee), Some(Form::Refused), body.of[i], body.at[i]);
                continue;
            }
        }
        if body.cold.contains(&i) { to.new.cold.insert(to.ops.len()); }
        if let Some(&(read, call)) = reads.get(&i) {
            to.put(read, Some(Form::Method), body.of[i], body.at[i]);
            to.put(call, None, body.of[i], body.at[i]);
            continue;
        }
        if let Some(target) = inst.op.jump_target() { jumps.push((to.ops.len(), Ok(old.pc_to_idx[&target]))); }
        to.put(inst.op, body.forms.get(&i).copied(), body.of[i], body.at[i]);
    }
    for (i, place) in jumps { to.ops[i] = aimed(to.ops[i], match place { Ok(i) => moved[i], Err(at) => inside[&at] }); }
    let place = |pc: u32| moved.get(old.insts.partition_point(|i| i.pc < pc as usize)).map_or(to.ops.len(), |&i| i) as u32;
    let handlers: Vec<_> = old.handlers.iter().map(|h| ibex_bc::ExceptionHandler { try_start: place(h.try_start), try_end: place(h.try_end), handler_pc: place(h.handler_pc), ..*h }).collect();
    let insts: Vec<Inst> = to.ops.iter().enumerate().map(|(pc, &op)| Inst { pc, len: 1, op }).collect();
    let mut new = to.new;
    let fa = &mut new.fa;
    fa.meta.num_regs = new.copies.iter().map(|c| c.first + c.regs).max().unwrap_or(0) as u16;
    (fa.live_in, fa.live_after, fa.pc_to_idx) = compute_liveness(&insts, &handlers, fa.meta.num_regs);
    fa.cfg_label_pcs = insts.iter().filter_map(|i| i.op.jump_target()).chain(handlers.iter().map(|h| h.handler_pc as usize)).collect();
    (fa.insts, fa.handlers) = (insts, handlers);
    new
}

/// The steps of `way` in the place of call `i`, and the literals that the call needs when it runs after all.
fn follow(to: &mut Growing, body: &Body, i: usize, way: &Way, inside: &mut BTreeMap<(usize, usize), usize>, jumps: &mut Vec<(usize, Place)>) {
    let (up, call, n) = (body.of[i], body.at[i], to.new.copies.len());
    to.new.copies.extend(way.copies.iter().enumerate().map(|(k, c)| if k == 0 { Copied { up, call, ..c.clone() } } else { Copied { up: n + c.up, ..c.clone() } }));
    let lits: Vec<usize> = way.literals.iter().map(|names| {
        to.new.literals.iter().position(|old| old == names).unwrap_or_else(|| { to.new.literals.push(names.clone()); to.new.literals.len() - 1 })
    }).collect();
    for (k, step) in way.steps.iter().enumerate() {
        inside.insert((n, k), to.ops.len());
        if step.dead { continue; }
        let form = step.form.map(|form| match form { Form::Literal(k) => Form::Literal(lits[k]), Form::Room(k) => Form::Room(n + k), form => form });
        match step.to {
            Some(To::Call) => jumps.push((to.ops.len(), Err((n, usize::MAX)))),
            Some(To::End) => jumps.push((to.ops.len(), Ok(i + 1))),
            Some(To::Step(k)) => jumps.push((to.ops.len(), Err((n, k)))),
            None => {}
        }
        let (of, at) = step.copy.map_or((up, call), |copy| (n + copy, step.at));
        let op = match (form, step.op) {
            (Some(Form::Room(_)), Op::JNullish { cond, .. }) => Op::JNullish { cond, target: to.ops.len() + 1 },
            (_, Op::Jmp { .. }) => Op::Jmp { target: to.ops.len() + 1 },
            (_, op) => op,
        };
        to.put(op, form, of, at);
    }
    inside.insert((n, usize::MAX), to.ops.len());
    let cold = |to: &mut Growing, op| { to.new.cold.insert(to.ops.len()); to.put(op, None, up, call); };
    for g in &way.given {
        cold(to, Op::NewObjectWithBuffer { dst: g.reg, tid: g.tid });
        for s in &g.stores {
            let val = if let Some(op) = s.again { cold(to, renamed(op, &|_| way.first as u8)); way.first as u8 } else { s.kept };
            cold(to, Op::PutOwnBySlot { obj: g.reg, slot: s.slot, val });
        }
    }
    to.new.cold.insert(to.ops.len());
}

/// The guard, the arguments and the instructions of `f` in the place of call `i`.
fn copy(prep: &PreparedModule<'_>, to: &mut Growing, body: &Body, i: usize, (f, held, form): (&FuncAnalysis, Held, Form), inside: &mut BTreeMap<(usize, usize), usize>, jumps: &mut Vec<(usize, Place)>) {
    let (callee, this, args, dst) = guarded_parts(body.fa.insts[i].op, form);
    let (up, call, n) = (body.of[i], body.at[i], to.new.copies.len());
    let first = body.copies[up].first + body.copies[up].regs;
    // The last register holds the function when only the site knows it.
    let regs = usize::from(f.meta.num_regs) + 1;
    to.new.copies.push(Copied { fn_id: f.fn_id, closure: held, up, call, first, regs });
    let own = |r: u8| r + first as u8;
    let tested = if let Form::Has(..) = form { this } else { callee }.expect("a callee or a receiver");
    jumps.push((to.put(Op::JNullish { cond: tested, target: 0 }, Some(form), up, call), Err((n, usize::MAX))));
    let closure = callee.unwrap_or(own(f.meta.num_regs as u8));
    if callee.is_none() {
        to.put(Op::LoadGlobal(closure), Some(Form::Found), n, 0);
    }
    to.put(Op::JNullish { cond: closure, target: to.ops.len() + 1 }, Some(Form::Enter(n)), n, 0);

    let (mut writes, mut ranged) = (BTreeMap::<u8, usize>::new(), RegSet::EMPTY);
    for j in &f.insts {
        let (used, defined) = op_use_def(j.op, f.meta.num_regs);
        for r in defined.iter() { *writes.entry(r).or_default() += 1; }
        // Registers that a call reads as a range stay one.
        if let Op::Call { .. } | Op::Construct { .. } | Op::CallBuiltin { .. } = j.op { ranged = ranged.union(used); }
    }
    // A value of the caller keeps its register, which nothing in the copy writes.
    let mut same: BTreeMap<u8, u8> = BTreeMap::new();
    for r in f.live_in[0].iter() {
        match args.get(usize::from(r)).filter(|_| u16::from(r) < f.meta.num_params) {
            Some(&a) if !writes.contains_key(&r) && !ranged.contains(r) => { same.insert(r, a); }
            Some(&a) => { to.put(Op::Mov { dst: own(r), src: a }, None, n, 0); }
            None => { to.put(Op::LoadUndef(own(r)), None, n, 0); }
        }
    }
    for j in &f.insts {
        if let (Op::LoadThis(r), Some(this)) = (j.op, this) && u16::from(r) >= f.meta.num_params && writes[&r] == 1 && !ranged.contains(r) { same.insert(r, this); }
    }
    let name = |r: u8| same.get(&r).copied().unwrap_or(own(r));
    let list = rest(f).map(|start| (args.get(usize::from(start)..).unwrap_or_default(), applies(prep, f).expect("a copyable function")));
    for (k, j) in f.insts.iter().enumerate() {
        inside.insert((n, j.pc), to.ops.len());
        if let Some((list, _)) = list.as_ref().filter(|(_, at)| at.contains(&k)) {
            let Op::CallProp2 { dst, obj, a0, a1, .. } = j.op else { continue };
            // `g.apply(this, list)`: a compiled function gets the arguments, and any other the array.
            let (callee, this_r, array) = (name(obj), name(a0), own(a1));
            let (slow, done) = ((n, j.pc | 1 << 40), (n, j.pc | 1 << 41));
            jumps.push((to.put(Op::JNullish { cond: callee, target: 0 }, Some(Form::Through(None, "apply")), n, j.pc), Err(slow)));
            to.put(match *list {
                [] => Op::CallThis0 { dst: own(dst), callee, this_r },
                &[a0] => Op::CallThis1 { dst: own(dst), callee, this_r, a0 },
                &[a0, a1, ..] => Op::CallThis2 { dst: own(dst), callee, this_r, a0, a1 },
            }, None, n, j.pc);
            jumps.push((to.put(Op::Jmp { target: 0 }, None, n, j.pc), Err(done)));
            inside.insert(slow, to.ops.len());
            let made = std::iter::once(Op::NewArray { dst: array, cap: list.len() as u16 }).chain(list.iter().map(|&val| Op::ArrayPush { arr: array, val }));
            for op in made.chain([renamed(j.op, &|r| if r == a1 { array } else { name(r) })]) {
                to.new.cold.insert(to.ops.len());
                to.put(op, None, n, j.pc);
            }
            inside.insert(done, to.ops.len());
            continue;
        }
        match j.op {
            Op::Ret(_) | Op::RetUndef => {
                to.put(if let Op::Ret(r) = j.op { Op::Mov { dst, src: name(r) } } else { Op::LoadUndef(dst) }, None, n, j.pc);
                jumps.push((to.put(Op::Jmp { target: 0 }, None, n, j.pc), Ok(i + 1)));
            }
            Op::LoadThis(r) if same.contains_key(&r) => {}
            Op::LoadThis(r) => { to.put(this.map_or(Op::LoadUndef(own(r)), |this| Op::Mov { dst: own(r), src: this }), None, n, j.pc); }
            Op::GetUpval { dst, idx } => { to.put(Op::GetByIdx { dst: own(dst), obj: closure, idx: idx.into() }, Some(Form::Captured), n, j.pc); }
            Op::GetUpvals { dst, start, count } => for k in 0..count {
                to.put(Op::GetByIdx { dst: own(dst + k), obj: closure, idx: (start + k).into() }, Some(Form::Captured), n, j.pc);
            },
            op => {
                if let Some(target) = op.jump_target() { jumps.push((to.ops.len(), Err((n, target)))); }
                to.put(renamed(op, &name), None, n, j.pc);
            }
        }
    }
    inside.insert((n, usize::MAX), to.ops.len());
}

/// `op` with another target.
fn aimed(op: Op, target: usize) -> Op {
    macro_rules! aim { ($($name:ident { $($field:ident),* }),*) => { match op { $(Op::$name { $($field,)* .. } => Op::$name { $($field,)* target },)* op => op } } }
    aim!(Jmp {}, Jmp32 {}, JTrue { cond }, JFalse { cond }, JLess { a, b }, JLessN { a, b }, JLeN { a, b }, JStrictEq { a, b }, JStrictNeq { a, b }, IncAndJLessN { ra, rb },
        JStrictEqI8 { a, imm }, JStrictNeqI8 { a, imm }, JTypeOf { src, tag }, IterNext { dst, iter, next }, JNullish { cond }, JNotNullish { cond })
}
/// `op` with register `m(r)` for each register `r`. A range keeps its order when `m` moves all of it by the same number.
pub(super) fn renamed(op: Op, m: &dyn Fn(u8) -> u8) -> Op {
    macro_rules! rename {
        ($($one:ident)*; $($name:ident { $($reg:ident),* $(; $($rest:ident),*)? }),*) => { match op {
            $(Op::$one(r) => Op::$one(m(r)),)*
            $(Op::$name { $($reg,)* $($($rest,)*)? } => Op::$name { $($reg: m($reg),)* $($($rest,)*)? },)*
            Op::RetUndef | Op::Jmp { .. } | Op::Jmp32 { .. } | Op::ThrowError { .. } => op,
        } };
    }
    rename!(Ret LoadUndef LoadNull LoadTrue LoadFalse LoadZero LoadGlobal LoadThis Throw;
        Mov { dst, src }, LoadI8 { dst; imm }, LoadI32 { dst; imm }, LoadConstF64 { dst; idx }, LoadStr { dst; sid },
        Add { dst, a, b }, AddN { dst, a, b }, Sub { dst, a, b }, SubN { dst, a, b }, Mul { dst, a, b }, MulN { dst, a, b }, Div { dst, a, b }, DivN { dst, a, b }, Mod { dst, a, b },
        BitAnd { dst, a, b }, BitOr { dst, a, b }, BitXor { dst, a, b }, Shl { dst, a, b }, Shr { dst, a, b }, UShr { dst, a, b },
        Eq { dst, a, b }, Neq { dst, a, b }, StrictEq { dst, a, b }, StrictNeq { dst, a, b }, Lt { dst, a, b }, Le { dst, a, b }, Gt { dst, a, b }, Ge { dst, a, b },
        Neg { dst, src }, BitNot { dst, src }, Not { dst, src }, TypeOf { dst, src }, NewCell { dst, src }, IterOpen { dst, src }, RequireObject { src }, IncDec { dst, old; delta },
        AddI8N { dst, src; imm }, BitAndI8N { dst, src; imm }, ShlI8 { dst, src; imm }, ShrI8 { dst, src; imm }, UShrI8 { dst, src; imm }, BitAndU16N { dst, src; imm },
        JTrue { cond; target }, JFalse { cond; target }, JNullish { cond; target }, JNotNullish { cond; target }, JTypeOf { src; tag, target }, JStrictEqI8 { a; imm, target }, JStrictNeqI8 { a; imm, target },
        JLess { a, b; target }, JLessN { a, b; target }, JLeN { a, b; target }, JStrictEq { a, b; target }, JStrictNeq { a, b; target }, IncAndJLessN { ra, rb; target },
        NewObject { dst; cap }, NewObjectWithBuffer { dst; tid }, NewObjectWithProto { dst, proto; cap }, NewArray { dst; cap }, NewArrayWithBuffer { dst; tid }, NewRestArray { dst; start },
        GetById { dst, obj; atom, ic }, PutById { obj, val; atom, ic }, GetGlobalById { dst; atom, ic }, PutGlobalById { val; atom, ic }, GetByVal { dst, obj, key }, PutByVal { obj, key, val },
        GetByIdx { dst, obj; idx }, PutByIdx { obj, val; idx }, ArrayPush { arr, val }, GetLength { dst, obj }, PutOwnBySlot { obj, val; slot }, DefineOwn { obj, key, val; flags },
        DeleteById { dst, obj; atom }, DeleteByVal { dst, obj, key }, InstanceOf { dst, lhs, rhs }, In { dst, key, obj },
        NewClosure { dst; fn_id, nuv }, NewClosure1 { dst, uv; fn_id }, SetClosureUpval { cl, val; idx }, GetUpval { dst; idx }, GetUpvals { dst; start, count }, LoadCell { dst, cell }, StoreCell { cell, val },
        Call { dst, base; argc }, Construct { dst, base; argc }, CallBuiltin { dst, base; bid, argc }, Call0 { dst, callee }, Call1 { dst, callee, a0 }, Call2 { dst, callee, a0, a1 }, Call3 { dst, callee, a0, a1, a2 },
        CallThis0 { dst, callee, this_r }, CallThis1 { dst, callee, this_r, a0 }, CallThis2 { dst, callee, this_r, a0, a1 },
        CallProp0 { dst, obj; atom, ic }, CallProp1 { dst, obj, a0; atom, ic }, CallProp2 { dst, obj, a0, a1; atom, ic }, IterNext { dst, iter, next; target }, IterClose { iter; flags })
}

impl Lean<'_> {
    pub(super) fn form(&mut self, i: usize, form: Form) {
        let code = match (form, self.fa.insts[i].op) {
            (Form::Captured, Op::GetByIdx { dst, obj, idx }) => format!("{} = LC({} + {}u);", self.d(i, dst), self.u(i, obj), 24 + usize::from(idx) * 4),
            (Form::Is { f, sure }, Op::JNullish { cond, target }) => format!("if (UNLIKELY(!{}(vm, cage, {}, {f}u))) goto {};", if sure { "ln_sure" } else { "ln_is" }, self.u(i, cond), self.label(target)),
            (Form::Through(f, name), Op::JNullish { cond, target }) => {
                let o = self.u(i, cond);
                let test = f.map_or_else(|| format!("ln_kind(cage, {o}, CELL_CLOSURE)"), |f| format!("ln_is(vm, cage, {o}, {f}u)"));
                format!("if (UNLIKELY(!({test} && LN_STANDARD({o}, LQ_{name})))) goto {};", self.label(target))
            }
            (Form::Has(atom, part), Op::JNullish { cond, target }) => {
                let (o, (g, at)) = (self.u(i, cond), self.grouped(i, cond, (atom, part)).expect("a group"));
                let (at, want) = (at >> 16, field((atom, part)));
                format!("{}{{ LView *w = {}; uint32_t v = ln_member(vm, cage, {o}, &LN_PART(w, {at}u), LN_WANT(UINT64_C({want}))); if (UNLIKELY(TAG(v) != 0)) {{ if (v == SV_EMPTY) v = ln_near({o}, w, {at}u, UINT64_C({want})); if (TAG(v) != 0) goto {}; }} near = v; }}", self.look(i, g, &o), self.view(g), self.label(target))
            }
            (Form::Found, Op::LoadGlobal(dst)) => format!("{} = near;", self.d(i, dst)),
            (Form::Enter(n) | Form::Room(n), Op::JNullish { cond, .. }) => {
                let cl_slot = self.room[n].end - 1;
                let set: Vec<usize> = self.webs.input[i + 1].values().filter_map(|&web| self.slot[web]).collect();
                let empty: String = self.room[n].clone().filter(|&k| k != cl_slot && !set.contains(&k)).map(|k| format!("S[{k}].v = 0; ")).collect();
                let enter = format!("S[{cl_slot}].v = {}; {empty}", self.u(i, cond));
                if let Form::Enter(_) = form { enter + &self.charge(i + 1, 1, "ln_refill") } else { enter }
            }
            (Form::Spend(units), _) => self.charge(i + 1, units, "ln_refill"),
            (Form::Missed, Op::JNullish { cond, target }) => format!("if (UNLIKELY({} == SV_EMPTY)) goto {};", self.u(i, cond), self.label(target)),
            (Form::Own, Op::JNullish { cond, target }) => format!("if (UNLIKELY(!ln_is_native(cage, {}, BID_OBJECT_PROTO_HAS_OWN))) goto {};", self.u(i, cond), self.label(target)),
            (Form::Number(bits), Op::LoadGlobal(dst)) => return self.number(i, dst, f64::from_bits(bits)),
            (Form::Refused, Op::Throw(callee)) => self.fails(i, &format!("ln_call($T, {}, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, 0)", self.u(i, callee))),
            _ => unreachable!("{form:?}"),
        };
        self.out += &code;
        self.out.push('\n');
    }
}
