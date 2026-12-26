//! One way through a called function, worked out from what its caller passes. Objects and lists that only the call sees
//! are never made, and loops over them unroll. Whatever the way does not cover goes to the call itself, which is
//! possible until the first effect.
//!
//! @ref LLP 0024#2413-one-way-through-a-call — what a way may leave out, and when the call can still run
use super::inline::{Body, Copied, Form, call_parts, chosen, guarded_parts, renamed};
use super::kinds::{self, ANY, BOOL, NULL, NUMBER, OBJECT, OTHER, STRING, UNDEFINED, WIDE};
use super::targets::{Held, Targets};
use super::{PLAIN, Webs, calls, rest};
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, op_use_def};
use ibex_bc::LiteralConst;
use std::collections::{BTreeMap, BTreeSet};

/// How many instructions a way keeps, how many a second end does, how many the walk looks at, how deep calls nest, and
/// how many properties or elements a value has at most.
const LONG: usize = 96;
const SHORT: usize = 4;
const LOOKS: usize = 4000;
const DEEP: usize = 5;
const WIDTH: usize = 32;
/// What objects and strings inherit. The realm of compact code is locked down, so nothing adds to that.
const INHERITED: [&str; 12] = ["constructor", "hasOwnProperty", "propertyIsEnumerable", "isPrototypeOf", "toLocaleString", "toString", "valueOf", "__proto__",
    "__defineGetter__", "__defineSetter__", "__lookupGetter__", "__lookupSetter__"];
const OF_STRINGS: [&str; 49] = ["length", "slice", "substring", "substr", "indexOf", "lastIndexOf", "includes", "startsWith", "endsWith", "split", "trim", "trimStart", "trimEnd",
    "trimLeft", "trimRight", "padStart", "padEnd", "toLowerCase", "toUpperCase", "toLocaleLowerCase", "toLocaleUpperCase", "charAt", "charCodeAt", "codePointAt", "at", "repeat",
    "replace", "replaceAll", "concat", "match", "matchAll", "search", "localeCompare", "isWellFormed", "toWellFormed", "normalize",
    // Only a VM with the web APIs has these.
    "anchor", "big", "blink", "bold", "fixed", "fontcolor", "fontsize", "italics", "link", "small", "strike", "sub", "sup"];
/// Names that the global object always holds for the same builtin.
const GLOBALS: [&[u8]; 9] = [b"Array", b"Object", b"Math", b"Number", b"String", b"Boolean", b"JSON", b"Reflect", b"Symbol"];

/// An object literal of the caller that only this call sees, and the stores that fill it.
#[derive(Clone)]
pub(super) struct Given { pub made: usize, pub reg: u8, pub tid: u16, pub stores: Vec<Stored> }
/// `kept` holds the value at the call. `again` makes a constant there instead.
#[derive(Clone, Copy)]
pub(super) struct Stored { pub at: usize, pub slot: u8, pub val: u8, pub kept: u8, pub again: Option<Op> }

pub(super) struct Way { pub steps: Vec<Step>, pub copies: Vec<Copied>, pub literals: Vec<Vec<u32>>, pub given: Vec<Given>, pub first: usize }
/// An instruction of a way. `copy` is a function on it, or none for the caller, and `at` a position there.
#[derive(Clone, Copy)]
pub(super) struct Step { pub op: Op, pub form: Option<Form>, pub copy: Option<usize>, pub at: usize, pub to: Option<To>, pub pure: bool, pub dead: bool }
#[derive(Clone, Copy)]
pub(super) enum To { Call, End, Step(usize) }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    Undefined, Null, Bool(bool), Int(i32), Double(u64), Text(u32),
    /// An element that is not there.
    Hole,
    /// A register that nothing on the way writes again.
    Reg(u8),
    /// An object or a list that only the way has seen.
    Made(usize),
}
/// An object with properties of these names, or a list without any. `reg` holds it once something else can see it.
#[derive(Clone)]
struct Thing { names: Option<Vec<u32>>, vals: Vec<Val>, reg: Option<u8>, making: bool }
#[derive(Clone)]
struct Frame { f: u32, copy: usize, closure: u8, held: Held, this: Val, args: Vec<Val>, regs: Vec<Val>, at: usize, dst: u8, forked: BTreeSet<usize> }
#[derive(Clone, Default)]
struct State {
    frames: Vec<Frame>,
    things: Vec<Thing>,
    kinds: BTreeMap<u8, u8>,
    held: BTreeMap<u8, Held>,
    globals: BTreeMap<u8, u16>,
    /// What a guard has found: a function, or one with the usual `call` or `apply`.
    tested: BTreeSet<(u8, &'static str)>,
    loaded: Vec<(Val, u8)>,
    /// What was read since the last effect.
    reads: Vec<(Op, bool, u8)>,
    /// Can the call still run instead?
    open: bool,
    /// Fuel that the way has not paid yet.
    units: u32,
}
impl State {
    fn val(&self, r: u8) -> Val { self.now(self.frames[self.frames.len() - 1].regs[usize::from(r)]) }
    fn now(&self, v: Val) -> Val { if let Val::Made(k) = v && let Some(r) = self.things[k].reg { Val::Reg(r) } else { v } }
    fn set(&mut self, r: u8, v: Val) { let top = self.frames.len() - 1; self.frames[top].regs[usize::from(r)] = v; }
    fn make(&mut self, names: Option<Vec<u32>>, vals: Vec<Val>) -> Val { self.things.push(Thing { names, vals, reg: None, making: false }); Val::Made(self.things.len() - 1) }
    fn kind(&self, v: Val) -> u8 {
        match v {
            Val::Undefined | Val::Hole => UNDEFINED,
            Val::Null => NULL,
            Val::Bool(_) => BOOL,
            Val::Int(n) => kinds::of_int(n),
            Val::Double(_) => WIDE,
            Val::Text(_) => STRING,
            Val::Made(_) => OBJECT,
            Val::Reg(r) => self.kinds.get(&r).copied().unwrap_or(ANY),
        }
    }
    /// The value in `r` is of one of these kinds.
    fn narrow(&mut self, r: u8, kinds: u8) {
        let kind = self.kind(Val::Reg(r)) & kinds;
        self.kinds.insert(r, kind);
        let v = match kind { UNDEFINED => Val::Undefined, NULL => Val::Null, _ => return };
        let all = self.frames.iter_mut().flat_map(|f| f.regs.iter_mut().chain(&mut f.args).chain([&mut f.this])).chain(self.things.iter_mut().flat_map(|t| &mut t.vals));
        for old in all { if *old == Val::Reg(r) { *old = v; } }
    }
}
/// What an instruction that stays can do: nothing, leave its result to the call, or anything.
#[derive(Clone, Copy, PartialEq)]
enum How { Pure, Quiet, Effect }
/// A jump that only the running program can decide, and the kinds of the value in `reg` on both sides.
struct Fork { op: Op, reg: Option<u8>, taken: u8, on: u8, target: usize }
struct Entry { f: u32, held: Held, closure: u8, form: Form, this: Val, args: Vec<Val>, dst: u8, op: Op }
enum Go { On, To(usize), Fork(Fork), Enter(Entry), End }

struct Walk<'a> {
    prep: &'a PreparedModule<'a>,
    targets: &'a Targets,
    lean: &'a BTreeSet<u32>,
    around: Vec<u32>,
    steps: Vec<Step>,
    copies: Vec<Copied>,
    literals: Vec<Vec<u32>>,
    next: usize,
    looked: usize,
    limit: usize,
    dst: u8,
    /// How many objects and lists every end leaves out.
    saved: usize,
}

fn number(n: f64) -> Val { let i = n as i32; if f64::from(i).to_bits() == n.to_bits() { Val::Int(i) } else { Val::Double(n.to_bits()) } }
fn literal(v: LiteralConst) -> Val {
    match v { LiteralConst::Undefined => Val::Undefined, LiteralConst::Null => Val::Null, LiteralConst::Bool(b) => Val::Bool(b), LiteralConst::F64(n) => number(n), LiteralConst::Str(s) => Val::Text(s) }
}
fn constant(prep: &PreparedModule<'_>, op: Op) -> Option<Val> {
    Some(match op {
        Op::LoadUndef(_) => Val::Undefined,
        Op::LoadNull(_) => Val::Null,
        Op::LoadTrue(_) => Val::Bool(true),
        Op::LoadFalse(_) => Val::Bool(false),
        Op::LoadZero(_) => Val::Int(0),
        Op::LoadI8 { imm, .. } => Val::Int(imm.into()),
        Op::LoadI32 { imm, .. } => Val::Int(imm),
        Op::LoadConstF64 { idx, .. } => number(prep.view.const_f64(idx)?),
        Op::LoadStr { sid, .. } => Val::Text(sid),
        _ => return None,
    })
}
/// The kinds that `JTypeOf` looks for, and whether every value of them has the type.
fn typed(tag: u8) -> (u8, bool) {
    match tag & 0x7f { 0 => (UNDEFINED, true), 1 => (OBJECT | NULL, false), 2 => (BOOL, true), 3 => (NUMBER, true), 4 => (STRING, true), 7 => (OBJECT, false), 8 => (OBJECT, true), _ => (OTHER, false) }
}
fn opposite(op: Op) -> Op {
    match op {
        Op::JTrue { cond, target } => Op::JFalse { cond, target },
        Op::JFalse { cond, target } => Op::JTrue { cond, target },
        Op::JNullish { cond, target } => Op::JNotNullish { cond, target },
        Op::JNotNullish { cond, target } => Op::JNullish { cond, target },
        Op::JTypeOf { src, tag, target } => Op::JTypeOf { src, tag: tag ^ 0x80, target },
        Op::JStrictEq { a, b, target } => Op::JStrictNeq { a, b, target },
        Op::JStrictNeq { a, b, target } => Op::JStrictEq { a, b, target },
        op => unreachable!("{op:?}"),
    }
}

impl<'a> Walk<'a> {
    fn function(&self, f: u32) -> &'a FuncAnalysis { self.prep.analyses[f as usize].as_ref().expect("a compiled function") }
    fn text(&self, sid: u32) -> Option<&'a [u8]> { self.prep.view.string_entry(sid).filter(|s| !s.is_two_byte).map(|s| s.raw) }
    fn is(&self, sid: u32, name: &str) -> bool { self.text(sid) == Some(name.as_bytes()) }
    /// A name that no array index and no `__proto__` can be.
    fn plain(&self, sid: u32) -> bool { self.text(sid).is_some_and(|t| t != b"__proto__" && !t.first().is_some_and(u8::is_ascii_digit)) }
    fn fresh(&mut self) -> Option<u8> { self.next += 1; u8::try_from(self.next - 1).ok().filter(|&r| r < 250) }
    fn put(&mut self, s: &State, op: Op, form: Option<Form>, to: Option<To>) -> usize {
        let (copy, at) = s.frames.last().map_or((0, 0), |f| (f.copy, self.function(f.f).insts[f.at.saturating_sub(1)].pc));
        self.steps.push(Step { op, form, copy: Some(copy), at, to, pure: false, dead: false });
        self.steps.len() - 1
    }
    /// The same for an instruction that can go when nothing reads its result.
    fn put_pure(&mut self, s: &State, op: Op, form: Option<Form>) { let k = self.put(s, op, form, None); self.steps[k].pure = true; }

    /// A register with `v`.
    fn reg(&mut self, s: &mut State, v: Val) -> Option<u8> {
        let v = s.now(v);
        match v { Val::Reg(r) => return Some(r), Val::Made(k) => return self.make(s, k), Val::Hole => return None, _ => {} }
        if let Some(&(_, r)) = s.loaded.iter().find(|(w, _)| *w == v) { return Some(r); }
        let dst = self.fresh()?;
        let (op, form) = match v {
            Val::Undefined => (Op::LoadUndef(dst), None),
            Val::Null => (Op::LoadNull(dst), None),
            Val::Bool(b) => (if b { Op::LoadTrue(dst) } else { Op::LoadFalse(dst) }, None),
            Val::Int(imm) => (Op::LoadI32 { dst, imm }, None),
            Val::Text(sid) => (Op::LoadStr { dst, sid }, None),
            Val::Double(bits) => (Op::LoadGlobal(dst), Some(Form::Number(bits))),
            _ => return None,
        };
        self.put_pure(s, op, form);
        s.kinds.insert(dst, s.kind(v));
        s.loaded.push((v, dst));
        Some(dst)
    }
    /// Make the object or list after all because something else can see it now.
    fn make(&mut self, s: &mut State, k: usize) -> Option<u8> {
        // One that holds itself stays with the call.
        if std::mem::replace(&mut s.things[k].making, true) { return None; }
        let Thing { names, vals, .. } = s.things[k].clone();
        let vals = vals.into_iter().map(|v| self.reg(s, v)).collect::<Option<Vec<u8>>>()?;
        let dst = self.fresh()?;
        if let Some(names) = names {
            self.literals.push(names);
            self.put(s, Op::NewObject { dst, cap: 0 }, Some(Form::Literal(self.literals.len() - 1)), None);
            for (slot, val) in vals.into_iter().enumerate() { self.put(s, Op::PutOwnBySlot { obj: dst, slot: slot as u8, val }, None, None); }
        } else {
            self.put(s, Op::NewArray { dst, cap: vals.len() as u16 }, None, None);
            for val in vals { self.put(s, Op::ArrayPush { arr: dst, val }, None, None); }
        }
        s.things[k].reg = Some(dst);
        s.kinds.insert(dst, OBJECT);
        Some(dst)
    }

    /// Go on from `s` to the end.
    fn run(&mut self, mut s: State) -> Option<()> {
        loop {
            self.looked += 1;
            if self.looked > LOOKS || self.steps.len() > self.limit { return None; }
            let top = s.frames.last_mut()?;
            let inst = self.function(top.f).insts[top.at].clone();
            top.at += 1;
            match self.step(&mut s, inst.op)? {
                Go::On => {}
                Go::To(target) => self.jump(&mut s, target),
                Go::Fork(fork) => return self.fork(s, fork),
                Go::Enter(entry) => {
                    let (mark, op) = (self.mark(), entry.op);
                    if self.enter(s.clone(), entry).is_some() { return Some(()); }
                    self.back_to(mark);
                    self.keep(&mut s, op, How::Effect)?;
                }
                Go::End => return (self.steps.len() <= self.limit).then_some(()),
            }
        }
    }
    fn mark(&self) -> [usize; 5] { [self.steps.len(), self.copies.len(), self.literals.len(), self.next, self.saved] }
    fn back_to(&mut self, [steps, copies, literals, next, saved]: [usize; 5]) {
        self.steps.truncate(steps);
        self.copies.truncate(copies);
        self.literals.truncate(literals);
        (self.next, self.saved) = (next, saved);
    }
    fn jump(&mut self, s: &mut State, target: usize) {
        let top = s.frames.last_mut().expect("a frame");
        let to = self.function(top.f).pc_to_idx[&target];
        s.units += u32::from(to < top.at);
        top.at = to;
    }
    /// Follow both sides of a jump. A second end has to be short, or the call takes it over.
    fn fork(&mut self, mut s: State, fork: Fork) -> Option<()> {
        let top = s.frames.last_mut()?;
        let (f, at) = (self.function(top.f), top.at - 1);
        // A loop that only the running program ends is no way.
        let head = f.pc_to_idx[&fork.target];
        if !top.forked.insert(at) || head <= at || f.insts[head..].iter().any(|i| i.op.jump_target() == Some(fork.target)) { return None; }
        let j = self.put(&s, fork.op, None, Some(To::Call));
        let mark = self.mark();
        let mut taken = s.clone();
        if let Some(r) = fork.reg { s.narrow(r, fork.on); taken.narrow(r, fork.taken); }
        self.jump(&mut taken, fork.target);
        let open = taken.open;
        if self.run(s).is_some() {
            let (mark, limit, to) = (self.mark(), self.limit, self.steps.len());
            if open { self.limit = limit.min(to + SHORT); }
            let done = self.run(taken);
            self.limit = limit;
            if done.is_some() { self.steps[j].to = Some(To::Step(to)); } else if open { self.back_to(mark); } else { return None; }
            return Some(());
        }
        self.back_to(mark);
        if !open { return None; }
        self.steps[j].op = opposite(fork.op);
        self.run(taken)
    }
    fn enter(&mut self, mut s: State, e: Entry) -> Option<()> {
        if s.tested.insert((e.closure, through(e.form))) { self.put(&s, Op::JNullish { cond: e.closure, target: 0 }, Some(e.form), Some(To::Call)); }
        let f = self.function(e.f);
        let top = s.frames.last()?;
        let call = self.function(top.f).insts[top.at - 1].pc;
        self.copies.push(Copied { fn_id: e.f, closure: e.held, up: top.copy, call, first: 0, regs: 0 });
        let copy = self.copies.len() - 1;
        s.frames.push(Self::frame(f, copy, e.closure, e.held, e.this, e.args, e.dst));
        self.put(&s, Op::JNullish { cond: e.closure, target: 0 }, Some(Form::Room(copy)), None);
        s.units += 1;
        self.run(s)
    }
    fn frame(f: &FuncAnalysis, copy: usize, closure: u8, held: Held, this: Val, args: Vec<Val>, dst: u8) -> Frame {
        let given = usize::from(f.meta.num_params);
        let regs = (0..usize::from(f.meta.num_regs)).map(|r| if r < given { args.get(r).copied().unwrap_or(Val::Undefined) } else { Val::Undefined }).collect();
        Frame { f: f.fn_id, copy, closure, held, this, args, regs, at: 0, dst, forked: BTreeSet::new() }
    }
    /// The way ends with `v`.
    fn end(&mut self, s: &mut State, v: Val) -> Option<Go> {
        let src = self.reg(s, v)?;
        self.pay(s);
        self.put(s, Op::Mov { dst: self.dst, src }, None, None);
        self.put(s, Op::Jmp { target: 0 }, None, Some(To::End));
        self.saved = self.saved.min(s.things.iter().filter(|t| t.reg.is_none()).count());
        Some(Go::End)
    }
    fn pay(&mut self, s: &mut State) {
        let units = std::mem::take(&mut s.units);
        if units > 0 { self.put(s, Op::Jmp { target: 0 }, Some(Form::Spend(units)), None); }
    }

    /// Keep `op` with the registers of the way, and give its result.
    fn keep(&mut self, s: &mut State, op: Op, how: How) -> Option<Option<u8>> {
        let regs = self.function(s.frames.last()?.f).meta.num_regs;
        let (used, defined) = op_use_def(op, regs);
        let mut names: BTreeMap<u8, u8> = BTreeMap::new();
        for r in used.iter() { let v = s.val(r); names.insert(r, self.reg(s, v)?); }
        let read = matches!(op, Op::GetById { .. } | Op::GetByVal { .. } | Op::GetByIdx { .. } | Op::GetLength { .. } | Op::LoadCell { .. } | Op::In { .. });
        let dst = defined.iter().next();
        let key = renamed(op, &|r| if Some(r) == dst && !names.contains_key(&r) { 0 } else { names.get(&r).copied().unwrap_or(0) });
        let key = if let Op::GetById { dst, obj, atom, .. } = key { Op::GetById { dst, obj, atom, ic: 0 } } else { key };
        let unnamed = |op: Op| match op { Op::GetById { obj, atom, ic, .. } => Op::GetById { dst: 0, obj, atom, ic }, Op::GetByVal { obj, key, .. } => Op::GetByVal { dst: 0, obj, key }, Op::GetByIdx { obj, idx, .. } => Op::GetByIdx { dst: 0, obj, idx }, Op::GetLength { obj, .. } => Op::GetLength { dst: 0, obj }, Op::LoadCell { cell, .. } => Op::LoadCell { dst: 0, cell }, Op::In { key, obj, .. } => Op::In { dst: 0, key, obj }, op => op };
        let key = unnamed(key);
        if read && let Some(&(_, _, r)) = s.reads.iter().find(|(k, captured, _)| *k == key && !captured) { s.set(dst?, Val::Reg(r)); return Some(Some(r)); }
        let quiet = how == How::Quiet && s.open;
        if how != How::Pure && !quiet { self.pay(s); s.open = false; s.reads.clear(); }
        // A call takes its operands one after another.
        let low = names.keys().next().copied().unwrap_or(0);
        let first = self.next;
        if matches!(op, Op::Call { .. } | Op::Construct { .. } | Op::CallBuiltin { .. }) {
            let high = names.keys().last().copied().unwrap_or(0);
            for _ in low..=high { self.fresh()?; }
            for (&r, reg) in &mut names { let dst = (first + usize::from(r - low)) as u8; self.put_pure(s, Op::Mov { dst, src: *reg }, None); *reg = dst; }
        } else if let Some(d) = dst && let Some(&src) = names.get(&d) {
            let dst = self.fresh()?;
            self.put_pure(s, Op::Mov { dst, src }, None);
            names.insert(d, dst);
        }
        if let Some(d) = dst && !names.contains_key(&d) { let to = self.fresh()?; names.insert(d, to); }
        let op = renamed(op, &|r| names.get(&r).copied().unwrap_or(first as u8));
        let k = self.put(s, op, quiet.then_some(Form::Quiet), None);
        self.steps[k].pure = how == How::Pure && dst.is_some();
        let to = dst.map(|d| names[&d]);
        if let (Some(d), Some(to)) = (dst, to) {
            if quiet { self.put(s, Op::JNullish { cond: to, target: 0 }, Some(Form::Missed), Some(To::Call)); }
            let kind = kinds::result(op, &|r| s.kind(Val::Reg(r)), &|_| false);
            s.kinds.insert(to, if kind == 0 { ANY } else { kind });
            let of = |r: u8| s.held.get(&r).copied().unwrap_or(Held::Anything);
            let held = match op {
                Op::GetById { atom, .. } => self.targets.by_name(self.prep, atom),
                Op::GetByIdx { obj, idx, .. } => self.targets.load(of(obj), idx),
                Op::LoadCell { cell, .. } => self.targets.load(of(cell), 0),
                Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. } => Held::Closure(fn_id.into()),
                _ => Held::Anything,
            };
            s.held.insert(to, held);
            if read { s.reads.push((key, false, to)); }
            s.set(d, Val::Reg(to));
        }
        Some(to)
    }
    /// The variable `idx` of the running function.
    fn captured(&mut self, s: &mut State, idx: u8) -> Option<Val> {
        let top = s.frames.last()?;
        let (obj, held) = (top.closure, self.targets.captured(top.held, idx));
        let key = Op::GetByIdx { dst: 0, obj, idx: idx.into() };
        if let Some(&(_, _, r)) = s.reads.iter().find(|(k, captured, _)| *k == key && *captured) { return Some(Val::Reg(r)); }
        let dst = self.fresh()?;
        self.put_pure(s, Op::GetByIdx { dst, obj, idx: idx.into() }, Some(Form::Captured));
        s.held.insert(dst, held);
        s.reads.push((key, true, dst));
        Some(Val::Reg(dst))
    }

    /// The property `sid` of the object `k`, or nothing when that is not sure.
    fn field(&self, s: &State, k: usize, sid: u32) -> Option<Val> {
        let names = s.things[k].names.as_ref()?;
        if let Some(at) = names.iter().position(|&n| n == sid) { return Some(s.things[k].vals[at]); }
        (self.plain(sid) && !INHERITED.iter().any(|n| self.is(sid, n))).then_some(Val::Undefined)
    }
    /// Set it. `own` defines one that hides what the object inherits.
    fn set_field(&self, s: &mut State, k: usize, sid: u32, v: Val, own: bool) -> Option<()> {
        if !self.plain(sid) || !own && self.field(s, k, sid).is_none() { return None; }
        let Thing { names: Some(names), vals, .. } = &mut s.things[k] else { return None };
        if let Some(at) = names.iter().position(|&n| n == sid) { vals[at] = v; return Some(()); }
        names.push(sid);
        vals.push(v);
        (names.len() <= WIDTH).then_some(())
    }
    /// Read property `sid` of `obj`, as `op` does.
    fn read(&mut self, s: &mut State, op: Op, dst: u8, obj: Val, sid: u32) -> Option<Go> {
        let known = match obj {
            Val::Made(k) if s.things[k].names.is_some() => Some(self.field(s, k, sid)?),
            Val::Made(k) if self.is(sid, "length") => Some(Val::Int(s.things[k].vals.len() as i32)),
            Val::Text(t) if self.is(sid, "length") => self.text(t).map(|t| Val::Int(t.len() as i32)),
            Val::Text(_) if self.plain(sid) && !INHERITED.iter().chain(&OF_STRINGS).any(|n| self.is(sid, n)) => Some(Val::Undefined),
            Val::Undefined | Val::Null => return None,
            _ => None,
        };
        if let Some(v) = known { s.set(dst, v); } else { self.keep(s, op, How::Quiet)?; }
        Some(Go::On)
    }
    fn item(&self, s: &State, k: usize, at: i32) -> Option<Val> {
        if s.things[k].names.is_some() { return None; }
        Some(usize::try_from(at).ok().and_then(|at| s.things[k].vals.get(at)).map_or(Val::Undefined, |&v| if v == Val::Hole { Val::Undefined } else { v }))
    }

    fn truth(&self, s: &State, v: Val) -> Option<bool> {
        match v {
            Val::Undefined | Val::Null | Val::Hole => Some(false),
            Val::Bool(b) => Some(b),
            Val::Int(n) => Some(n != 0),
            Val::Double(bits) => Some(f64::from_bits(bits) != 0.0 && !f64::from_bits(bits).is_nan()),
            Val::Text(t) => self.prep.view.string_entry(t).map(|t| !t.raw.is_empty()),
            Val::Made(_) => Some(true),
            Val::Reg(_) => match s.kind(v) { OBJECT => Some(true), k if k & !(UNDEFINED | NULL) == 0 => Some(false), _ => None },
        }
    }
    fn same(&self, s: &State, a: Val, b: Val) -> Option<bool> {
        let (x, y) = (s.kind(a), s.kind(b));
        if x & y == 0 && (x & NUMBER == 0 || y & NUMBER == 0) { return Some(false); }
        match (a, b) {
            (Val::Reg(p), Val::Reg(q)) => (p == q && x & WIDE == 0).then_some(true),
            (Val::Reg(_), Val::Made(_)) | (Val::Made(_), Val::Reg(_)) => Some(false),
            (Val::Reg(_), _) | (_, Val::Reg(_)) => ((x | y) == UNDEFINED || (x | y) == NULL).then_some(true),
            (Val::Double(_), _) | (_, Val::Double(_)) => None,
            (Val::Undefined | Val::Hole, Val::Undefined | Val::Hole) => Some(true),
            _ => Some(a == b),
        }
    }
    /// Jump to `target` if the test holds. `yes` are the kinds of `v` that can pass, `no` those that can fail.
    fn when(&mut self, s: &mut State, known: Option<bool>, v: Val, (yes, no): (u8, u8), target: usize, op: impl FnOnce(&mut Self, &mut State) -> Option<Op>) -> Option<Go> {
        let kind = s.kind(v);
        let known = known.or(if kind & yes == 0 { Some(false) } else if kind & no == 0 { Some(true) } else { None });
        match known { Some(true) => return Some(Go::To(target)), Some(false) => return Some(Go::On), None => {} }
        let op = op(self, s)?;
        Some(Go::Fork(Fork { op, reg: if let Val::Reg(r) = v { Some(r) } else { None }, taken: yes, on: no, target }))
    }
    fn branch(&mut self, s: &mut State, v: Val, want: bool, target: usize) -> Option<Go> {
        let (full, empty) = (ANY & !(UNDEFINED | NULL), ANY & !OBJECT);
        self.when(s, self.truth(s, v).map(|t| t == want), v, if want { (full, empty) } else { (empty, full) }, target, |w, s| {
            let cond = w.reg(s, v)?;
            Some(if want { Op::JTrue { cond, target: 0 } } else { Op::JFalse { cond, target: 0 } })
        })
    }
    fn equal(&mut self, s: &mut State, a: Val, b: Val, want: bool, target: usize) -> Option<Go> {
        let (v, other) = if matches!(a, Val::Reg(_)) { (a, b) } else { (b, a) };
        let kind = s.kind(other);
        let passes = if kind & NUMBER != 0 { kind | NUMBER } else { kind };
        let fails = if matches!(other, Val::Undefined | Val::Null) { ANY & !kind } else { ANY };
        self.when(s, self.same(s, a, b).map(|t| t == want), v, if want { (passes, fails) } else { (fails, passes) }, target, |w, s| {
            let (a, b) = (w.reg(s, a)?, w.reg(s, b)?);
            Some(if want { Op::JStrictEq { a, b, target: 0 } } else { Op::JStrictNeq { a, b, target: 0 } })
        })
    }
    fn nullish(&mut self, s: &mut State, v: Val, want: bool, target: usize) -> Option<Go> {
        let (yes, no) = (UNDEFINED | NULL, ANY & !(UNDEFINED | NULL));
        self.when(s, None, v, if want { (yes, no) } else { (no, yes) }, target, |w, s| {
            let cond = w.reg(s, v)?;
            Some(if want { Op::JNullish { cond, target: 0 } } else { Op::JNotNullish { cond, target: 0 } })
        })
    }
    /// Compare numbers: 0 to 3 are `<`, `<=`, `>` and `>=`.
    fn order(op: u32, a: i32, b: i32) -> bool { match op { 0 => a < b, 1 => a <= b, 2 => a > b, _ => a >= b } }
    fn less(&mut self, s: &mut State, op: u32, a: u8, b: u8, target: usize) -> Option<Go> {
        if let (Val::Int(a), Val::Int(b)) = (s.val(a), s.val(b)) { return Some(if Self::order(op, a, b) { Go::To(target) } else { Go::On }); }
        let (x, y, dst) = (s.val(a), s.val(b), self.fresh()?);
        let (a, b) = (self.reg(s, x)?, self.reg(s, y)?);
        let quiet = s.open;
        if !quiet { self.pay(s); s.reads.clear(); }
        self.put(s, if op == 0 { Op::Lt { dst, a, b } } else { Op::Le { dst, a, b } }, quiet.then_some(Form::Quiet), None);
        if quiet { self.put(s, Op::JNullish { cond: dst, target: 0 }, Some(Form::Missed), Some(To::Call)); }
        s.kinds.insert(dst, BOOL);
        Some(Go::Fork(Fork { op: Op::JTrue { cond: dst, target: 0 }, reg: None, taken: ANY, on: ANY, target }))
    }
    fn arithmetic(&mut self, s: &mut State, op: Op, dst: u8, a: Val, b: Val, f: impl Fn(i32, i32) -> Option<i32>) -> Option<Go> {
        if let (Val::Int(a), Val::Int(b)) = (a, b) && let Some(n) = f(a, b) { s.set(dst, Val::Int(n)); return Some(Go::On); }
        self.keep(s, op, How::Quiet)?;
        Some(Go::On)
    }

    /// The function that `r` most likely holds, and whether it can be no other.
    fn known(&self, s: &State, r: u8) -> Option<(u32, Held, bool)> {
        let held = s.held.get(&r).copied()?;
        let f = held.likely()?;
        let sure = held.closure().is_some() && self.targets.is_sure(f);
        Some((f, if sure { held } else { Held::Closure(f) }, sure))
    }
    /// Can the way go through `f`?
    fn enters(&self, s: &State, f: u32) -> bool {
        self.lean.contains(&f) && s.frames.len() < DEEP && !self.around.contains(&f) && !s.frames.iter().any(|up| up.f == f) && passable(self.function(f))
    }
    /// What a builtin gives for values that the way knows. The instruction may also stay.
    fn builtin(&mut self, s: &mut State, op: Op, callee: Option<Val>, this: Val, args: &[Val], dst: u8) -> Option<bool> {
        let name = match op { Op::CallProp0 { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. } => calls::named(self.prep, atom), _ => None };
        let global = |s: &State, v: Val| if let Val::Reg(r) = v { s.globals.get(&r).and_then(|&atom| calls::named(self.prep, atom)) } else { None };
        let own = |s: &State, k: usize, sid: u32| s.things[k].names.as_ref().map(|names| Val::Bool(names.contains(&sid)));
        let v = match (name, args) {
            (None, _) if callee.is_some_and(|c| global(s, c) == Some(b"Array")) => match *args {
                [Val::Int(n)] if (0..=WIDTH as i32).contains(&n) => s.make(None, vec![Val::Hole; n as usize]),
                [_] => return Some(false),
                _ => s.make(None, args.to_vec()),
            },
            (Some(b"call"), &[Val::Made(k), Val::Text(sid)]) if s.open && let Val::Reg(r) = this && let Some(&Held::Read(atom)) = s.held.get(&r) && calls::named(self.prep, atom) == Some(b"hasOwnProperty") => {
                let Some(v) = own(s, k, sid) else { return Some(false) };
                if s.tested.insert((r, "own")) { self.put(s, Op::JNullish { cond: r, target: 0 }, Some(Form::Own), Some(To::Call)); }
                v
            }
            (Some(b"hasOwnProperty"), &[Val::Text(sid)]) if let Val::Made(k) = this && s.things[k].names.as_ref().is_some_and(|names| !names.iter().any(|&n| self.is(n, "hasOwnProperty"))) => own(s, k, sid)?,
            (Some(b"isArray"), &[v]) if global(s, this) == Some(b"Array") => match v {
                Val::Made(k) => Val::Bool(s.things[k].names.is_none()),
                v if s.kind(v) & OBJECT == 0 => Val::Bool(false),
                _ => { self.keep(s, op, How::Quiet)?; return Some(true); }
            },
            (Some(b"push"), args) if let Val::Made(k) = this && s.things[k].names.is_none() && s.things[k].vals.len() + args.len() <= WIDTH => {
                s.things[k].vals.extend(args);
                Val::Int(s.things[k].vals.len() as i32)
            }
            _ => return Some(false),
        };
        s.set(dst, v);
        Some(true)
    }
    fn call(&mut self, s: &mut State, op: Op) -> Option<Go> {
        let (callee, this, args, dst) = call_parts(op)?;
        let (mut target, mut this) = (callee.map(|r| s.val(r)), this.map_or(Val::Undefined, |r| s.val(r)));
        let mut args: Vec<Val> = args.into_iter().map(|r| s.val(r)).collect();
        if self.builtin(s, op, target, this, &args, dst)? { return Some(Go::On); }
        let by = match op {
            Op::CallProp0 { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. } => match calls::named(self.prep, atom) { Some(b"call") => Some("call"), Some(b"apply") => Some("apply"), _ => None },
            _ => None,
        };
        let mut whole = true;
        if let Some(name) = by {
            target = Some(this);
            this = if args.is_empty() { Val::Undefined } else { args.remove(0) };
            if name == "apply" {
                match args.first().copied() {
                    None | Some(Val::Undefined | Val::Null) => args.clear(),
                    Some(Val::Made(k)) if s.things[k].names.is_none() => args = s.things[k].vals.iter().map(|&v| if v == Val::Hole { Val::Undefined } else { v }).collect(),
                    _ => whole = false,
                }
            }
        }
        if whole && let Some(Val::Reg(closure)) = target && let Some((f, held, sure)) = self.known(s, closure) && (s.open || s.tested.contains(&(closure, by.unwrap_or_default()))) && self.enters(s, f) {
            let form = by.map_or(Form::Is { f, sure }, |name| Form::Through(Some(f), name));
            return Some(Go::Enter(Entry { f, held, closure, form, this, args, dst, op }));
        }
        self.keep(s, op, How::Effect)?;
        Some(Go::On)
    }

    #[allow(clippy::too_many_lines)]
    fn step(&mut self, s: &mut State, op: Op) -> Option<Go> {
        if let (Some(v), Some(d)) = (constant(self.prep, op), op_use_def(op, 256).1.iter().next()) { s.set(d, v); return Some(Go::On); }
        match op {
            Op::Mov { dst, src } => { let v = s.val(src); s.set(dst, v); }
            Op::LoadThis(d) => { let v = s.frames.last()?.this; s.set(d, v); }
            Op::GetUpval { dst, idx } => { let v = self.captured(s, idx)?; s.set(dst, v); }
            Op::GetUpvals { dst, start, count } => for k in 0..count { let v = self.captured(s, start + k)?; s.set(dst + k, v); },
            Op::GetGlobalById { dst, atom, .. } if calls::named(self.prep, atom).is_some_and(|n| GLOBALS.contains(&n)) => {
                if let Some((&r, _)) = s.globals.iter().find(|(_, name)| **name == atom) { s.set(dst, Val::Reg(r)); return Some(Go::On); }
                let to = self.keep(s, op, How::Pure)??;
                s.globals.insert(to, atom);
                s.kinds.insert(to, OBJECT);
            }

            Op::Jmp { target } | Op::Jmp32 { target } => return Some(Go::To(target)),
            Op::JTrue { cond, target } => return self.branch(s, s.val(cond), true, target),
            Op::JFalse { cond, target } => return self.branch(s, s.val(cond), false, target),
            Op::JNullish { cond, target } => return self.nullish(s, s.val(cond), true, target),
            Op::JNotNullish { cond, target } => return self.nullish(s, s.val(cond), false, target),
            Op::JStrictEq { a, b, target } => return self.equal(s, s.val(a), s.val(b), true, target),
            Op::JStrictNeq { a, b, target } => return self.equal(s, s.val(a), s.val(b), false, target),
            Op::JStrictEqI8 { a, imm, target } => return self.equal(s, s.val(a), Val::Int(imm.into()), true, target),
            Op::JStrictNeqI8 { a, imm, target } => return self.equal(s, s.val(a), Val::Int(imm.into()), false, target),
            Op::JTypeOf { src, tag, target } => {
                let (v, (has, exact)) = (s.val(src), typed(tag));
                let (yes, no) = (has, if exact { ANY & !has } else { ANY & !(has & NULL) });
                // Neither an object nor a list of the way is a function.
                let known = if let Val::Made(_) = v { Some((matches!(tag & 0x7f, 1 | 8)) == (tag < 0x80)) } else { None };
                return self.when(s, known, v, if tag < 0x80 { (yes, no) } else { (no, yes) }, target, |w, s| { let src = w.reg(s, v)?; Some(Op::JTypeOf { src, tag, target: 0 }) });
            }
            Op::JLess { a, b, target } | Op::JLessN { a, b, target } => return self.less(s, 0, a, b, target),
            Op::JLeN { a, b, target } => return self.less(s, 1, a, b, target),
            Op::IncAndJLessN { ra, rb, target } => {
                self.arithmetic(s, Op::AddI8N { dst: ra, src: ra, imm: 1 }, ra, s.val(ra), Val::Int(1), i32::checked_add)?;
                return self.less(s, 0, ra, rb, target);
            }
            Op::Lt { dst, a, b } | Op::Le { dst, a, b } | Op::Gt { dst, a, b } | Op::Ge { dst, a, b } => {
                let order = match op { Op::Lt { .. } => 0, Op::Le { .. } => 1, Op::Gt { .. } => 2, _ => 3 };
                if let (Val::Int(a), Val::Int(b)) = (s.val(a), s.val(b)) { s.set(dst, Val::Bool(Self::order(order, a, b))); } else { self.keep(s, op, How::Quiet)?; }
            }
            Op::Not { dst, src } => if let Some(b) = self.truth(s, s.val(src)) { s.set(dst, Val::Bool(!b)); } else { self.keep(s, op, How::Pure)?; },
            Op::StrictEq { dst, a, b } | Op::StrictNeq { dst, a, b } => {
                let not = matches!(op, Op::StrictNeq { .. });
                if let Some(t) = self.same(s, s.val(a), s.val(b)) { s.set(dst, Val::Bool(t != not)); } else { self.keep(s, op, How::Pure)?; }
            }
            Op::Eq { dst, a, b } | Op::Neq { dst, a, b } => {
                let (a, b, not, none) = (s.val(a), s.val(b), matches!(op, Op::Neq { .. }), UNDEFINED | NULL);
                let known = match (s.kind(a), s.kind(b)) {
                    (x, y) if x & !none == 0 && y & !none == 0 => Some(true),
                    (x, y) if x & !none == 0 && y & none == 0 || y & !none == 0 && x & none == 0 => Some(false),
                    (x, y) if x == y => self.same(s, a, b),
                    _ => None,
                };
                if let Some(t) = known { s.set(dst, Val::Bool(t != not)); } else { self.keep(s, op, How::Quiet)?; }
            }
            Op::TypeOf { dst, src } => {
                let name = match (s.val(src), s.kind(s.val(src))) { (Val::Made(_), _) | (_, NULL) => "object", (_, UNDEFINED) => "undefined", (_, BOOL) => "boolean", (_, STRING) => "string", (_, k) if k & !NUMBER == 0 => "number", _ => "" };
                let sid = if name.is_empty() { None } else { (0..self.prep.view.header.num_strings).find(|&sid| self.is(sid, name)) };
                if let Some(sid) = sid { s.set(dst, Val::Text(sid)); } else { self.keep(s, op, How::Pure)?; }
            }

            Op::Add { dst, a, b } => {
                let (x, y) = (s.val(a), s.val(b));
                let empty = |v: Val| matches!(v, Val::Text(t) if self.text(t) == Some(b""));
                if empty(x) && s.kind(y) == STRING { s.set(dst, y); } else if empty(y) && s.kind(x) == STRING { s.set(dst, x); } else { return self.arithmetic(s, op, dst, x, y, i32::checked_add); }
            }
            Op::AddN { dst, a, b } => return self.arithmetic(s, op, dst, s.val(a), s.val(b), i32::checked_add),
            Op::Sub { dst, a, b } | Op::SubN { dst, a, b } => return self.arithmetic(s, op, dst, s.val(a), s.val(b), i32::checked_sub),
            Op::AddI8N { dst, src, imm } => return self.arithmetic(s, op, dst, s.val(src), Val::Int(imm.into()), i32::checked_add),
            Op::IncDec { dst, old, delta } => return self.arithmetic(s, op, dst, s.val(old), Val::Int(delta.into()), i32::checked_add),
            Op::BitAnd { dst, a, b } => return self.arithmetic(s, op, dst, s.val(a), s.val(b), |a, b| Some(a & b)),
            Op::BitOr { dst, a, b } => return self.arithmetic(s, op, dst, s.val(a), s.val(b), |a, b| Some(a | b)),
            Op::BitAndI8N { dst, src, imm } => return self.arithmetic(s, op, dst, s.val(src), Val::Int(imm.into()), |a, b| Some(a & b)),
            Op::Mul { .. } | Op::MulN { .. } | Op::Div { .. } | Op::DivN { .. } | Op::Mod { .. } | Op::BitXor { .. } | Op::Shl { .. } | Op::Shr { .. } | Op::UShr { .. }
            | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } | Op::BitAndU16N { .. } | Op::BitNot { .. } => { self.keep(s, op, How::Quiet)?; }

            Op::NewObject { dst, .. } => { let v = s.make(Some(Vec::new()), Vec::new()); s.set(dst, v); }
            Op::NewObjectWithBuffer { dst, tid } => { let v = self.template(s, tid)?; s.set(dst, v); }
            Op::NewArray { dst, .. } => { let v = s.make(None, Vec::new()); s.set(dst, v); }
            Op::NewArrayWithBuffer { dst, tid } => {
                let vals = self.prep.view.arr_template_bounded(tid, WIDTH)?.into_iter().map(literal).collect();
                let v = s.make(None, vals);
                s.set(dst, v);
            }
            Op::NewRestArray { dst, start } => { let vals = s.frames.last()?.args.get(usize::from(start)..).unwrap_or_default().to_vec(); let v = s.make(None, vals); s.set(dst, v); }
            Op::PutOwnBySlot { obj, slot, val } => match s.val(obj) {
                Val::Made(k) => { let v = s.val(val); *s.things[k].vals.get_mut(usize::from(slot))? = v; }
                _ => { self.keep(s, op, How::Effect)?; }
            },
            Op::ArrayPush { arr, val } => match s.val(arr) {
                Val::Made(k) if s.things[k].names.is_none() && s.things[k].vals.len() < WIDTH => { let v = s.val(val); s.things[k].vals.push(v); }
                _ => { self.keep(s, op, How::Effect)?; }
            },
            Op::PutById { obj, val, atom, .. } => match s.val(obj) {
                Val::Made(k) if s.things[k].names.is_some() => { let v = s.val(val); self.set_field(s, k, atom.into(), v, false)?; }
                _ => { self.keep(s, op, How::Effect)?; }
            },
            Op::DefineOwn { obj, key, val, flags: PLAIN } if let (Val::Made(k), Val::Text(sid)) = (s.val(obj), s.val(key)) && s.things[k].names.is_some() => { let v = s.val(val); self.set_field(s, k, sid, v, true)?; }
            Op::PutByVal { obj, key, val } => match (s.val(obj), s.val(key)) {
                (Val::Made(k), Val::Text(sid)) if s.things[k].names.is_some() => { let v = s.val(val); self.set_field(s, k, sid, v, false)?; }
                (Val::Made(k), Val::Int(at)) if s.things[k].names.is_none() && (0..=s.things[k].vals.len().min(WIDTH - 1) as i32).contains(&at) => {
                    let v = s.val(val);
                    if at as usize == s.things[k].vals.len() { s.things[k].vals.push(v); } else { s.things[k].vals[at as usize] = v; }
                }
                _ => { self.keep(s, op, How::Effect)?; }
            },
            Op::GetById { dst, obj, atom, .. } => return self.read(s, op, dst, s.val(obj), atom.into()),
            Op::GetByVal { dst, obj, key } => match (s.val(obj), s.val(key)) {
                (Val::Made(k), Val::Int(at)) if let Some(v) = self.item(s, k, at) => s.set(dst, v),
                (obj @ (Val::Made(_) | Val::Text(_)), Val::Text(sid)) => return self.read(s, op, dst, obj, sid),
                _ => { self.keep(s, op, How::Quiet)?; }
            },
            Op::GetByIdx { dst, obj, idx } => match s.val(obj) {
                Val::Made(k) if let Some(v) = self.item(s, k, idx.into()) => s.set(dst, v),
                _ => { self.keep(s, op, How::Quiet)?; }
            },
            Op::GetLength { dst, obj } => match s.val(obj) {
                Val::Made(k) if s.things[k].names.is_none() => { let n = s.things[k].vals.len(); s.set(dst, Val::Int(n as i32)); }
                Val::Text(t) if let Some(t) = self.text(t) => s.set(dst, Val::Int(t.len() as i32)),
                Val::Undefined | Val::Null => return None,
                _ => { self.keep(s, op, How::Quiet)?; }
            },
            Op::In { dst, key, obj } => match (s.val(obj), s.val(key)) {
                (Val::Made(k), Val::Text(sid)) if let Some(names) = &s.things[k].names => { let has = names.contains(&sid) || INHERITED.iter().any(|n| self.is(sid, n)); if !self.plain(sid) { return None; } s.set(dst, Val::Bool(has)); }
                (Val::Made(k), Val::Int(at)) if s.things[k].names.is_none() => { let has = usize::try_from(at).is_ok_and(|at| s.things[k].vals.get(at).is_some_and(|v| *v != Val::Hole)); s.set(dst, Val::Bool(has)); }
                _ => { self.keep(s, op, How::Quiet)?; }
            },
            Op::RequireObject { src } => match s.val(src) {
                v if s.kind(v) & (UNDEFINED | NULL) == 0 => {}
                Val::Reg(cond) if s.open => {
                    self.put(s, Op::JNullish { cond, target: 0 }, None, Some(To::Call));
                    s.narrow(cond, ANY & !(UNDEFINED | NULL));
                }
                _ => { self.keep(s, op, How::Effect)?; }
            },

            Op::CallBuiltin { dst, bid, base, argc } => match (bid, argc, if argc > 0 { s.val(base) } else { Val::Undefined }) {
                // The object of a loop over names, the names, a key, and an array that a loop can read by index.
                (14, 1, v) if s.kind(v) == OBJECT => s.set(dst, v),
                (568, 1, Val::Made(k)) if let Some(names) = s.things[k].names.clone() => {
                    if !names.iter().all(|&n| self.plain(n)) { return None; }
                    let v = s.make(None, names.into_iter().map(Val::Text).collect());
                    s.set(dst, v);
                }
                (549, 1, v @ (Val::Text(_) | Val::Int(_))) => s.set(dst, v),
                (408, _, Val::Made(k)) => { let list = s.things[k].names.is_none() && !s.things[k].vals.contains(&Val::Hole); s.set(dst, Val::Bool(list)); }
                (14 | 549 | 568, 1, _) | (408 | 402, _, _) => { self.keep(s, op, How::Quiet)?; }
                _ => { self.keep(s, op, How::Effect)?; }
            },
            Op::Ret(_) | Op::RetUndef => {
                let v = if let Op::Ret(r) = op { s.val(r) } else { Val::Undefined };
                if s.frames.len() == 1 { return self.end(s, v); }
                let dst = s.frames.pop()?.dst;
                s.set(dst, v);
            }

            Op::NewClosure { .. } | Op::NewClosure1 { .. } | Op::SetClosureUpval { .. } | Op::NewCell { .. } | Op::LoadCell { .. } | Op::LoadGlobal(_) => { self.keep(s, op, How::Pure)?; }
            Op::InstanceOf { .. } => { self.keep(s, op, How::Quiet)?; }
            Op::Throw(_) | Op::ThrowError { .. } | Op::IterOpen { .. } | Op::IterNext { .. } | Op::IterClose { .. } => return None,
            op if call_parts(op).is_some() => return self.call(s, op),
            op => { self.keep(s, op, How::Effect)?; }
        }
        Some(Go::On)
    }
    fn template(&self, s: &mut State, tid: u16) -> Option<Val> {
        let (names, vals): (Vec<u32>, Vec<Val>) = self.prep.view.obj_template(tid)?.into_iter().map(|(sid, v)| (sid, literal(v))).unzip();
        let single = names.iter().collect::<BTreeSet<_>>().len() == names.len();
        (single && names.len() <= WIDTH && names.iter().all(|&n| self.plain(n))).then(|| s.make(Some(names), vals))
    }
}

fn through(form: Form) -> &'static str { if let Form::Through(_, name) = form { name } else { "" } }

/// Has `f` nothing that only a function of its own can do?
fn passable(f: &FuncAnalysis) -> bool {
    const REFUSED: u16 = ibex_bc::FUNC_FLAG_CLASS_CTOR | ibex_bc::FUNC_FLAG_DERIVED_CTOR | ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR;
    f.handlers.is_empty() && f.meta.flags & REFUSED == 0 && !f.insts.iter().any(|i| matches!(i.op, Op::CallBuiltin { bid: super::SUPER | super::SUPER_SPREAD | super::GENERATOR, .. }))
}

/// The object literals that only one call sees, by that call. A value that does not stay in its register until then
/// gets one after those of the function.
fn literals(prep: &PreparedModule<'_>, body: &mut Body, webs: &Webs) -> BTreeMap<usize, Vec<Given>> {
    let fa = &body.fa;
    let mut uses: Vec<Vec<(usize, u8)>> = vec![Vec::new(); webs.defs.len()];
    let mut jumps = Vec::new();
    for (i, inst) in fa.insts.iter().enumerate() {
        for r in op_use_def(inst.op, fa.meta.num_regs).0.iter() { if let Some(&web) = webs.input[i].get(&r) { uses[web].push((i, r)); } }
        if let Some(target) = inst.op.jump_target() { jumps.push((i, fa.pc_to_idx[&target])); }
    }
    let mut found: BTreeMap<usize, Vec<Given>> = BTreeMap::new();
    for (made, inst) in fa.insts.iter().enumerate() {
        let Op::NewObjectWithBuffer { dst, tid } = inst.op else { continue };
        let web = webs.output[made][&dst];
        let (Some((&(call, reg), stores)), 1) = (uses[web].split_last(), webs.defs[web].len()) else { continue };
        let Some((callee, this, args, _)) = call_parts(fa.insts[call].op) else { continue };
        if callee == Some(reg) || this == Some(reg) || args.iter().filter(|&&a| a == reg).count() != 1 { continue; }
        if !stores.iter().all(|&(i, r)| matches!(fa.insts[i].op, Op::PutOwnBySlot { obj, val, .. } if obj == r && val != r)) { continue; }
        // All of the stores run, and nothing comes in between.
        let crossed = |&(from, to): &(usize, usize)| if (made..call).contains(&from) { to <= from || stores.iter().any(|&(at, _)| from < at && at < to) } else { made < to && to <= call };
        if jumps.iter().any(crossed) { continue; }
        let stores = stores.iter().map(|&(at, _)| {
            let Op::PutOwnBySlot { slot, val, .. } = fa.insts[at].op else { unreachable!() };
            let again = if let &[d] = webs.defs[webs.input[at][&val]].as_slice() { fa.insts.get(d).map(|d| d.op).filter(|&op| constant(prep, op).is_some()) } else { None };
            Stored { at, slot, val, kept: val, again }
        }).collect();
        found.entry(call).or_default().push(Given { made, reg, tid, stores });
    }
    let writes = |i: usize, r: u8| op_use_def(fa.insts[i].op, fa.meta.num_regs).1.contains(r) || matches!(fa.insts[i].op, Op::IterNext { dst, .. } if dst == r);
    let mut moved: Vec<(usize, usize, &mut Stored)> = found.iter_mut().flat_map(|(&call, given)| given.iter_mut().flat_map(move |g| g.stores.iter_mut().map(move |s| (s.at, call, s))))
        .filter(|(at, call, s)| s.again.is_none() && (at + 1..*call).any(|i| writes(i, s.val))).collect();
    moved.sort_by_key(|&(at, ..)| at);
    // Until which call each such register is taken.
    let (first, mut taken) = (usize::from(fa.meta.num_regs), Vec::<usize>::new());
    for (at, call, stored) in moved {
        let k = taken.iter().position(|&until| until < at).unwrap_or_else(|| { taken.push(0); taken.len() - 1 });
        taken[k] = call;
        stored.kept = (first + k).min(255) as u8;
    }
    body.copies[0].regs = first + taken.len();
    found
}

/// The calls of `body` that a way can take the place of.
pub(super) fn ways(prep: &PreparedModule<'_>, targets: &Targets, lean: &BTreeSet<u32>, body: &mut Body, webs: &Webs) -> BTreeMap<usize, Way> {
    let mut given = literals(prep, body, webs);
    let first = body.copies[0].regs;
    let mut found = BTreeMap::new();
    if first > 200 { return found; }
    for i in 0..body.fa.insts.len() {
        if body.cold.contains(&i) || matches!(body.fa.insts[i].op, Op::GetById { .. }) { continue; }
        let Some((f, held, form)) = chosen(prep, targets, body, webs, i) else { continue };
        let (given, called) = (given.remove(&i).unwrap_or_default(), prep.analyses[f as usize].as_ref());
        let Some(called) = called.filter(|g| lean.contains(&f) && f != body.fa.fn_id && passable(g) && (!given.is_empty() || rest(g).is_some())) else { continue };
        if let Some(way) = way(prep, targets, lean, (body, webs), i, (called, held, form), given, first) { found.insert(i, way); }
    }
    found
}

#[allow(clippy::too_many_arguments)]
fn way(prep: &PreparedModule<'_>, targets: &Targets, lean: &BTreeSet<u32>, (body, webs): (&Body, &Webs), i: usize, (f, held, form): (&FuncAnalysis, Held, Form), given: Vec<Given>, first: usize) -> Option<Way> {
    let (callee, this, args, dst) = guarded_parts(body.fa.insts[i].op, form);
    let mut w = Walk { prep, targets, lean, around: vec![body.fa.fn_id], steps: Vec::new(), copies: Vec::new(), literals: Vec::new(), next: first, looked: 0, limit: LONG, dst, saved: usize::MAX };
    let mut s = State { open: true, units: 1, ..State::default() };
    // The value of `r` before instruction `at`, which `kept` holds at the call.
    let passed = |s: &mut State, at: usize, r: u8, kept: u8| {
        let mut web = webs.input[at][&r];
        while let &[d] = webs.defs[web].as_slice() && let Some(inst) = body.fa.insts.get(d) {
            if let Op::Mov { src, .. } = inst.op { web = webs.input[d][&src]; } else if let Some(v) = constant(prep, inst.op) { return v; } else { break; }
        }
        let kind = |d: &usize| body.fa.insts.get(*d).map_or(ANY, |i| match kinds::result(i.op, &|_| ANY, &|_| false) { 0 => ANY, k => k });
        s.kinds.insert(kept, webs.defs[webs.input[at][&r]].iter().map(kind).fold(0, |a, b| a | b));
        s.held.insert(kept, targets.of(prep, body, webs, webs.input[at][&r], 0));
        Val::Reg(kept)
    };
    let mut vals = Vec::new();
    for r in args {
        vals.push(if let Some(g) = given.iter().find(|g| g.reg == r) {
            let Val::Made(k) = w.template(&mut s, g.tid)? else { return None };
            for x in &g.stores {
                let v = if let Some(op) = x.again { constant(prep, op)? } else { passed(&mut s, x.at, x.val, x.kept) };
                *s.things[k].vals.get_mut(usize::from(x.slot))? = v;
            }
            Val::Made(k)
        } else { passed(&mut s, i, r, r) });
    }
    let receiver = this.map_or(Val::Undefined, |r| passed(&mut s, i, r, r));
    let cond = if let Form::Has(..) = form { this } else { callee }?;
    let add = |w: &mut Walk<'_>, op, form, copy, to| w.steps.push(Step { op, form: Some(form), copy, at: 0, to, pure: to.is_none() && !matches!(form, Form::Room(_)), dead: false });
    add(&mut w, Op::JNullish { cond, target: 0 }, form, None, Some(To::Call));
    let closure = if let Some(callee) = callee { callee } else { let r = w.fresh()?; add(&mut w, Op::LoadGlobal(r), Form::Found, Some(0), None); r };
    add(&mut w, Op::JNullish { cond: closure, target: 0 }, Form::Room(0), Some(0), None);
    s.tested.insert((closure, through(form)));
    w.copies.push(Copied { fn_id: f.fn_id, closure: held, up: 0, call: 0, first, regs: 0 });
    s.frames.push(Walk::frame(f, 0, closure, held, receiver, vals, dst));
    w.run(s)?;
    if w.saved == 0 { return None; }
    let regs = w.next - first;
    for (k, copy) in w.copies.iter_mut().enumerate() { (copy.first, copy.regs) = if k == 0 { (first, regs) } else { (first + regs, 0) }; }
    let mut used = BTreeSet::new();
    for step in w.steps.iter_mut().rev() {
        let (u, d) = op_use_def(step.op, 256);
        step.dead = step.pure && !d.iter().any(|r| used.contains(&r));
        if !step.dead { used.extend(u.iter()); }
    }
    Some(Way { steps: w.steps, copies: w.copies, literals: w.literals, given, first })
}

#[test]
fn inherited_names_match_the_vm() {
    let vm = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).unwrap();
    let names = |proto: ibex_value::HeapPtr32| -> BTreeSet<String> {
        let shape = unsafe { vm.heap.ptr_to_raw(proto).add(4).cast::<u32>().read() };
        vm.shapes.own_keys_in_order(shape).into_iter().filter(|&(atom, _)| !vm.roots.atoms.is_hidden_atom(atom)).map(|(atom, _)| vm.roots.atoms.get_str(atom).to_owned()).collect()
    };
    let known = |lists: &[&[&str]]| lists.concat().into_iter().map(str::to_owned).collect::<BTreeSet<_>>();
    assert_eq!(names(vm.roots.intrinsics.object_proto).difference(&known(&[&INHERITED])).next(), None);
    assert_eq!(names(vm.roots.intrinsics.string_proto).difference(&known(&[&INHERITED, &OF_STRINGS])).next(), None);
}
