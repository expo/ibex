//! @ref LLP 0037.000#116 — verify no-effect returns through recursive callbacks.
//! Prove an entire side-effect-free descent. Each traversal, adapter,
//! table lookup, stack operation and terminal call supplies a separate
//! postcondition to the verifier. No profile is a substitute for a guard.
use super::*;

use Event::*;
use ValueRef::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueRef {
    Unknown,
    Param(u8),
    Up(u8),
    FirstOf(u8),
    Load(u8),
    This,
    Undef,
    Int(i8),
    Boolean(bool),
    Null,
    Str(u32),
    Current,
    Skip,
    Keys,
    Iterating,
    PlusOne,
    Name,
    Owner,
    Method,
    Component,
    Test,
    Handler,
    Result,
    Rest,
    Stack,
    Base,
    Push,
    Active,
    StackHeight,
    RestLength,
    RestIndex,
    LessTwo,
    Iter,
    Child,
    NextIndex,
    List,
    Tag,
}
#[derive(Debug, Copy, Clone)]
enum Event {
    Require(ValueRef),
    Get(ValueRef, Site),
    Lookup(ValueRef, ValueRef),
    GlobalAt(Site),
    Length(ValueRef),
    Set(ValueRef, u16, ValueRef),
    CallAt(ValueRef, ValueRef, [ValueRef; 3], u8),
    Send(ValueRef, Site, [ValueRef; 2], u8),
    FastArray(ValueRef),
    NewRest,
    Truth(ValueRef, bool, usize),
    Nil(ValueRef),
    Eq(ValueRef, ValueRef, bool, usize),
    TypeObject(ValueRef, usize),
    Le(ValueRef, ValueRef, usize),
    Less(ValueRef, ValueRef, usize),
    Back(usize),
    Plus(ValueRef, i8),
    Return(ValueRef),
}
#[derive(Clone)]
struct Flow<'f> {
    f: &'f FuncAnalysis,
    at: usize,
    last: usize,
    dst: Option<u8>,
    indirect: Vec<ValueRef>,
    regs: [ValueRef; 256],
}
macro_rules! see {
    ($pat:pat, $e:expr) => {
        let $pat = $e else { return None };
    };
}
impl<'f> Flow<'f> {
    fn entry(f: &'f FuncAnalysis) -> Option<Self> {
        if f.start != Start::Entry
            || f.insts.len() > 192
            || f.meta.num_regs > 64
            || f.meta.flags
                & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR
                    | ibex_bc::FUNC_FLAG_NO_PROTOTYPE
                    | ibex_bc::FUNC_FLAG_HAS_SPEC_LENGTH
                    | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
                != 0
            || !crate::emit::loop_fast::distinct_sites(f)
        {
            return None;
        }
        let mut regs = [Unknown; 256];
        for (i, r) in regs.iter_mut().enumerate().take(f.meta.num_params as usize) {
            *r = Param(i as u8)
        }
        Some(Self {
            f,
            at: 0,
            last: 0,
            regs,
            dst: None,
            indirect: Vec::new(),
        })
    }
    fn bind(&mut self, v: ValueRef) -> Option<()> {
        self.regs[self.dst? as usize] = v;
        Some(())
    }
    fn pick(&mut self, to: usize) -> Option<()> {
        if to <= self.last {
            return None;
        }
        self.at = *self.f.pc_to_idx.get(&to)?;
        Some(())
    }
    fn edge(&self, predictions: Predictions<'_>) -> Option<u32> {
        let i = self.f.insts.get(self.at.checked_sub(1)?)?;
        predictions.single(self.f, i)
    }
    fn step(&mut self) -> Option<Event> {
        loop {
            let i = self.f.insts.get(self.at)?;
            self.last = i.pc;
            self.at += 1;
            let owner = self.f.fn_id;
            let site = |atom, ic| Site { owner, atom, ic };
            let r = &self.regs;
            let v = |j: u8| r[j as usize];
            let none = Unknown;
            let (d, e) = match i.op {
                LoadNull(d) => {
                    self.regs[d as usize] = Null;
                    continue;
                }
                LoadUndef(d) => {
                    self.regs[d as usize] = Undef;
                    continue;
                }
                LoadTrue(d) => {
                    self.regs[d as usize] = Boolean(true);
                    continue;
                }
                LoadI8 { dst, imm } => {
                    self.regs[dst as usize] = Int(imm);
                    continue;
                }
                LoadStr { dst, sid } => {
                    self.regs[dst as usize] = Str(sid);
                    continue;
                }
                LoadZero(d) => {
                    self.regs[d as usize] = Int(0);
                    continue;
                }
                LoadThis(d) => {
                    self.regs[d as usize] = This;
                    continue;
                }
                GetUpval { dst, idx } => {
                    self.regs[dst as usize] = Up(idx);
                    continue;
                }
                GetUpvals { dst, start, count } => {
                    for j in 0..count {
                        self.regs[dst.checked_add(j)? as usize] = Up(start.checked_add(j)?);
                    }
                    continue;
                }
                Mov { dst, src } => {
                    self.regs[dst as usize] = v(src);
                    continue;
                }
                GetByIdx { dst, obj, idx: 0 } => {
                    see!(Up(n), v(obj));
                    self.regs[dst as usize] = FirstOf(n);
                    self.indirect.push(FirstOf(n));
                    continue;
                }
                LoadCell { dst, cell } => {
                    see!(Up(n), v(cell));
                    self.regs[dst as usize] = Load(n);
                    self.indirect.push(Load(n));
                    continue;
                }
                Jmp { target } if target > i.pc => {
                    self.pick(target)?;
                    continue;
                }
                Jmp { target } => (None, Back(target)),
                NewRestArray { dst, start: 1 } => (Some(dst), NewRest),
                RequireObject { src } => (None, Require(v(src))),
                GetById { dst, obj, atom, ic } => (Some(dst), Get(v(obj), site(atom, ic))),
                GetByVal { dst, obj, key } => (Some(dst), Lookup(v(obj), v(key))),
                GetGlobalById { dst, atom, ic } => (Some(dst), GlobalAt(site(atom, ic))),
                GetLength { dst, obj } => (Some(dst), Length(v(obj))),
                PutById { obj, atom, val, .. } => (None, Set(v(obj), atom, v(val))),
                AddI8N { dst, src, imm } => (Some(dst), Plus(v(src), imm)),
                CallBuiltin {
                    dst,
                    bid: 408,
                    base,
                    argc: 1,
                } => (Some(dst), FastArray(v(base))),
                Call1 { dst, callee, a0 } => {
                    (Some(dst), CallAt(v(callee), Undef, [v(a0), none, none], 1))
                }
                Call2 {
                    dst,
                    callee,
                    a0,
                    a1,
                } => (Some(dst), CallAt(v(callee), Undef, [v(a0), v(a1), none], 2)),
                Call3 {
                    dst,
                    callee,
                    a0,
                    a1,
                    a2,
                } => (
                    Some(dst),
                    CallAt(v(callee), Undef, [v(a0), v(a1), v(a2)], 3),
                ),
                Call { dst, base, argc: 3 } => (
                    Some(dst),
                    CallAt(
                        v(base),
                        v(base.checked_add(1)?),
                        [
                            v(base.checked_add(2)?),
                            v(base.checked_add(3)?),
                            v(base.checked_add(4)?),
                        ],
                        3,
                    ),
                ),
                CallThis1 {
                    dst,
                    callee,
                    this_r,
                    a0,
                } => (
                    Some(dst),
                    CallAt(v(callee), v(this_r), [v(a0), none, none], 1),
                ),
                CallThis2 {
                    dst,
                    callee,
                    this_r,
                    a0,
                    a1,
                } => (
                    Some(dst),
                    CallAt(v(callee), v(this_r), [v(a0), v(a1), none], 2),
                ),
                CallProp1 {
                    dst,
                    obj,
                    atom,
                    ic,
                    a0,
                } => (Some(dst), Send(v(obj), site(atom, ic), [v(a0), none], 1)),
                CallProp2 {
                    dst,
                    obj,
                    atom,
                    ic,
                    a0,
                    a1,
                } => (Some(dst), Send(v(obj), site(atom, ic), [v(a0), v(a1)], 2)),
                JTrue { cond, target } => (None, Truth(v(cond), true, target)),
                JFalse { cond, target } => (None, Truth(v(cond), false, target)),
                JNullish { cond, .. } => (None, Nil(v(cond))),
                JStrictEq { a, b, target } => (None, Eq(v(a), v(b), true, target)),
                JStrictNeq { a, b, target } => (None, Eq(v(a), v(b), false, target)),
                JTypeOf {
                    src,
                    tag: 129,
                    target,
                } => (None, TypeObject(v(src), target)),
                JLeN { a, b, target } => (None, Le(v(a), v(b), target)),
                JLess { a, b, target } => (None, Less(v(a), v(b), target)),
                RetUndef => (None, Return(Undef)),
                Ret(n) => (None, Return(v(n))),
                _ => return None,
            };
            self.dst = d;
            if let Some(j) = d {
                self.regs[j as usize] = Unknown;
            }
            return Some(e);
        }
    }
}

impl Flow<'_> {
    fn jump(&mut self, target: usize) -> Option<()> {
        self.pick(target)
    }
    fn loop_matches(&self, before: &Self, from: ValueRef, to: ValueRef) -> bool {
        let mut changed = false;
        for r in before.f.live_in[before.at].iter() {
            let a = before.regs[r as usize];
            let b = self.regs[r as usize];
            if a == from && b == to {
                changed = true;
            } else if a != b {
                return false;
            }
        }
        changed
    }
    // Turn only the actual counter register into a symbolic induction
    // variable. An unrelated zero in the same function stays zero.
    fn induction(&mut self, symbol: ValueRef) -> Option<Self> {
        let pc = self.at.checked_sub(1)?;
        see!(GetLength { dst, obj }, self.f.insts[pc].op);
        if dst == obj {
            return None;
        }
        let index = match self.f.insts.get(self.at)?.op {
            JLeN { b, .. } => b,
            JLess { a, .. } => a,
            _ => return None,
        };
        if self.regs[index as usize] != Int(0) {
            return None;
        }
        self.regs[index as usize] = symbol;
        let mut head = self.clone();
        head.at = pc;
        Some(head)
    }
    fn read_loop(&mut self, arr: ValueRef) -> Option<(Self, usize)> {
        see!(FastArray(a), self.step()?);
        if a != arr {
            return None;
        }
        self.bind(Iterating)?;
        see!(Truth(Iterating, false, _), self.step()?);
        see!(Length(a), self.step()?);
        if a != arr {
            return None;
        }
        // The length read must not clobber any loop-carried value.
        // A register holding the rest loop's index or length can remain live
        // through the following component loop. Never equate those counters.
        let (counter, size) = if arr == Rest {
            (RestIndex, RestLength)
        } else {
            (Iter, Active)
        };
        let head = self.induction(counter)?;
        self.bind(size)?;
        see!(Le(n, j, exit), self.step()?);
        see!(Lookup(a, i), self.step()?);
        if a != arr || size != n || j != counter || i != counter {
            return None;
        }
        self.bind(Name)?;
        see!(Plus(idx, 1), self.step()?);
        if idx != counter {
            return None;
        }
        self.bind(if arr == Rest { PlusOne } else { NextIndex })?;
        Some((head, exit))
    }
    fn together(&self, head: &Self, to: usize) -> bool {
        to == head.last && self.loop_matches(head, Iter, NextIndex)
    }
    fn next_vis(
        &mut self,
        path: u8,
        predictions: Predictions<'_>,
        head: &Self,
    ) -> Option<(Site, u8, u32)> {
        see!(Get(Up(z), site), self.step()?);
        self.bind(Handler)?;
        see!(
            CallAt(Handler, Up(x), [FirstOf(y), Name, _], 2),
            self.step()?
        );
        let callee = self.edge(predictions)?;
        see!(Truth(Iterating, true, to), self.step()?);
        if z != path || x != path || !self.together(head, to) {
            return None;
        }
        Some((site, y, callee))
    }
}
struct Visit {
    path: u8,
    node: Site,
    skip: u8,
    check: Option<u32>,
    keys: u8,
    labels: Option<u32>,
    array: Site,
    predicate: Site,
    multi: Site,
    each: u32,
    single: Site,
    call: u32,
    again: u8,
    after: u8,
}
fn visit(f: &FuncAnalysis, predictions: Predictions<'_>) -> Option<Visit> {
    if f.meta.num_params != 0
        || !f.has_loops
        || !f.needs_budget
        || f.meta.flags & ibex_bc::FUNC_FLAG_NEEDS_ARGC != 0
    {
        return None;
    }
    let mut s = Flow::entry(f)?;
    see!(Require(Up(path)), s.step()?);
    see!(Get(Up(p), node), s.step()?);
    s.bind(Current)?;
    see!(Eq(Current, Null, true, d), s.step()?);
    see!(TypeObject(Current, e), s.step()?);
    see!(Nil(FirstOf(skip)), s.step()?);
    see!(CallAt(FirstOf(sk), Undef, [Up(q), _, _], 1), s.step()?);
    let check = s.edge(predictions);
    s.bind(Skip)?;
    see!(Truth(Skip, false, go), s.step()?);
    let mut leaf = s.clone();
    see!(Return(Undef), leaf.step()?);
    if p != path
        || q != path
        || sk != skip
        || e != d
        || d != leaf.last
        || f.insts.get(leaf.at.checked_sub(1)?)?.op != RetUndef
        || leaf.indirect != [FirstOf(skip)]
    {
        return None;
    }
    s.jump(go)?;
    see!(CallAt(FirstOf(keys), Undef, [Current, _, _], 1), s.step()?);
    let labels = s.edge(predictions);
    s.bind(Keys)?;
    let (head, exit) = s.read_loop(Keys)?;
    see!(GlobalAt(array), s.step()?);
    s.bind(Owner)?;
    see!(Get(Owner, predicate), s.step()?);
    s.bind(Method)?;
    see!(Lookup(Current, Name), s.step()?);
    s.bind(Component)?;
    see!(CallAt(Method, Owner, [Component, _, _], 1), s.step()?);
    s.bind(Test)?;
    see!(Truth(Test, false, single_pc), s.step()?);
    let mut b = s.clone();
    let (multi, again, each) = b.next_vis(path, predictions, &head)?;
    s.jump(single_pc)?;
    let (single, x, call) = s.next_vis(path, predictions, &head)?;
    if x != again
        || b.indirect != [FirstOf(skip), FirstOf(keys), FirstOf(again)]
        || s.indirect != b.indirect
    {
        return None;
    }
    let mut tail = head;
    tail.jump(exit)?;
    see!(
        CallAt(FirstOf(after), Undef, [Up(w), Up(_), _], 2),
        tail.step()?
    );
    tail.bind(Result)?;
    see!(Truth(Result, false, t), tail.step()?);
    tail.jump(t)?;
    see!(Return(Undef), tail.step()?);
    if w != path || tail.indirect != [FirstOf(skip), FirstOf(keys), FirstOf(after)] {
        return None;
    }
    Some(Visit {
        path,
        node,
        skip,
        check,
        keys,
        labels,
        array,
        predicate,
        multi,
        each,
        single,
        call,
        again,
        after,
    })
}

struct Adapter {
    stack: Site,
    wrapper: u8,
    push: Site,
}
fn adapter(f: &FuncAnalysis, m: &PreparedModule<'_>, each: bool) -> Option<Adapter> {
    if f.meta.num_params != 1 {
        return None;
    }
    let mut s = Flow::entry(f)?;
    see!(NewRest, s.step()?);
    s.bind(Rest)?;
    see!(Require(This), s.step()?);
    see!(Get(This, stack), s.step()?);
    s.bind(Stack)?;
    see!(Require(Stack), s.step()?);
    see!(Length(Stack), s.step()?);
    s.bind(Base)?;
    see!(
        CallAt(Load(wrapper), Undef, [Int(0), Stack, Int(-1)], 3),
        s.step()?
    );
    s.bind(Current)?;
    let (head, exit) = s.read_loop(Rest)?;
    if !each {
        see!(Nil(Current), s.step()?);
    }
    see!(Lookup(Current, Name), s.step()?);
    s.bind(Component)?;
    see!(Send(Stack, push, [Name, Component], 2), s.step()?);
    see!(Truth(Iterating, true, to), s.step()?);
    // Rest holds exactly one field. Compare after the single backedge
    // with index 1. The current node is now the projected component.
    if to != head.last || head.indirect != [Load(wrapper)] || s.indirect != head.indirect {
        return None;
    }
    s.at = head.at;
    see!(Length(Rest), s.step()?);
    s.bind(RestLength)?;
    see!(Le(RestLength, PlusOne, end), s.step()?);
    if end != exit {
        return None;
    }
    s.jump(exit)?;
    if each {
        see!(Length(Component), s.step()?);
        let start = s.induction(Iter)?;
        s.bind(Active)?;
        see!(Less(Iter, Active, ok), s.step()?);
        let mut body = s.clone();
        body.jump(ok)?;
        see!(Get(Stack, p), body.step()?);
        if p.atom != push.atom {
            return None;
        }
        body.bind(Push)?;
        see!(Lookup(Component, Iter), body.step()?);
        body.bind(Child)?;
        see!(CallAt(Push, Stack, [Iter, Child, _], 2), body.step()?);
        see!(
            CallAt(Param(0), Undef, [This, Iter, Component], 3),
            body.step()?
        );
        see!(Length(Stack), body.step()?);
        body.bind(StackHeight)?;
        see!(Plus(StackHeight, -2), body.step()?);
        body.bind(LessTwo)?;
        see!(Set(Stack, k, LessTwo), body.step()?);
        see!(Plus(Iter, 1), body.step()?);
        body.bind(NextIndex)?;
        see!(Back(to), body.step()?);
        if !body.together(&start, to)
            || m.view.string_to_rust(k.into()).as_deref() != Some("length")
            || body.indirect != [Load(wrapper)]
        {
            return None;
        }
    } else {
        see!(CallAt(Param(0), Undef, [This, _, _], 1), s.step()?);
        s.bind(Undef)?;
    }
    see!(Set(Stack, k, Base), s.step()?);
    if m.view.string_to_rust(k.into()).as_deref() != Some("length") {
        return None;
    }
    if each {
        see!(Eq(Int(0), Int(-1), true, _), s.step()?);
    } else {
        see!(Eq(Int(1), Int(-1), true, _), s.step()?);
        see!(Eq(Int(1), Int(1), true, k), s.step()?);
        s.jump(k)?;
    }
    see!(Return(Undef), s.step()?);
    if s.indirect != [Load(wrapper)] {
        return None;
    }
    Some(Adapter {
        stack,
        push,
        wrapper,
    })
}

// @ref LLP 0037.000#116 — all three indirect targets are rechecked
// by identity at entry. When a captured callback has no predicted
// origin, consider only fully checked bodies. Two table readers may
// share one lowering if they use the same capture layout.
fn candidates<T>(
    m: &PreparedModule<'_>,
    predictions: Predictions<'_>,
    known: Option<u32>,
    probe: impl Fn(&FuncAnalysis) -> Option<T>,
) -> Option<impl Iterator<Item = (u32, T)>> {
    let bodies = match known {
        Some(id) => m.analyses.get(id as usize..=id as usize)?,
        None if matches!(predictions, Predictions::Static(_)) && m.analyses.len() <= 4096 => {
            &m.analyses[..]
        }
        None => return None,
    };
    Some(
        bodies
            .iter()
            .flatten()
            .filter(|f| m.compiled_fns.contains(&f.fn_id))
            .filter_map(move |f| Some((f.fn_id, probe(f)?))),
    )
}

fn unique<T>(mut it: impl Iterator<Item = T>) -> Option<T> {
    let item = it.next()?;
    it.next().is_none().then_some(item)
}

struct Table {
    labels: u32,
    id: u32,
    other: Option<u32>,
    keys: u8,
    source: u8,
    dict: u8,
    label: u8,
}
fn classify(m: &PreparedModule<'_>, v: &Visit, predictions: Predictions<'_>) -> Option<Table> {
    let (labels, (keys, source, target)) = unique(candidates(m, predictions, v.labels, |f| {
        let mut a = Flow::entry(f)?;
        see!(
            CallAt(Up(source), Undef, [Param(0), FirstOf(keys), _], 2),
            a.step()?
        );
        let target = a.edge(predictions);
        a.bind(Result)?;
        see!(Return(Result), a.step()?);
        if a.indirect != [FirstOf(keys)] {
            return None;
        }
        Some((keys, source, target))
    })?)?;
    let mut readers = candidates(m, predictions, target, |f| {
        let mut b = Flow::entry(f)?;
        see!(Lookup(Param(0), Load(label)), b.step()?);
        b.bind(Tag)?;
        see!(Lookup(Load(dict), Tag), b.step()?);
        b.bind(List)?;
        see!(GlobalAt(global), b.step()?);
        b.bind(Owner)?;
        see!(Send(Owner, site, [List, _], 1), b.step()?);
        b.bind(Test)?;
        see!(Truth(Test, true, to), b.step()?);
        b.jump(to)?;
        see!(Return(List), b.step()?);
        if global.atom != v.array.atom
            || site.atom != v.predicate.atom
            || b.indirect != [Load(label), Load(dict)]
        {
            return None;
        }
        Some((dict, label))
    })?;
    let (id, (dict, label)) = readers.next()?;
    let other = match readers.next() {
        Some((id, layout)) if layout == (dict, label) && readers.next().is_none() => Some(id),
        Some(_) => return None,
        None => None,
    };
    Some(Table {
        other,
        labels,
        id,
        keys,
        source,
        dict,
        label,
    })
}

struct Forward {
    feature: u8,
    test: Site,
    global: Site,
    apply: Site,
}
fn forward(f: &FuncAnalysis) -> Option<Forward> {
    if f.meta.num_params != 3 {
        return None;
    }
    let mut s = Flow::entry(f)?;
    see!(Get(Up(feature), test), s.step()?);
    s.bind(Test)?;
    see!(Truth(Test, false, to), s.step()?);
    s.jump(to)?;
    see!(GlobalAt(global), s.step()?);
    s.bind(Owner)?;
    see!(Get(Owner, apply), s.step()?);
    s.bind(Method)?;
    see!(
        CallAt(Method, Owner, [Param(0), Param(1), Param(2)], 3),
        s.step()?
    );
    s.bind(Result)?;
    see!(Return(Result), s.step()?);
    if !s.indirect.is_empty() {
        return None;
    }
    Some(Forward {
        feature,
        test,
        global,
        apply,
    })
}
fn terminal(f: &FuncAnalysis, v: &Visit) -> Option<(Site, u32)> {
    if f.meta.num_params == 0 {
        return None;
    }
    let mut s = Flow::entry(f)?;
    see!(Require(Param(0)), s.step()?);
    see!(Get(Param(0), node), s.step()?);
    s.bind(Current)?;
    see!(Get(Current, kind), s.step()?);
    s.bind(Tag)?;
    see!(Eq(Tag, Str(id), false, to), s.step()?);
    s.jump(to)?;
    see!(Return(Undef), s.step()?);
    if node.atom != v.node.atom || !s.indirect.is_empty() {
        return None;
    }
    Some((kind, id))
}
fn read_top(f: &FuncAnalysis, field: u16) -> Option<(Site, u8)> {
    if f.meta.num_params != 0 {
        return None;
    }
    let mut s = Flow::entry(f)?;
    see!(Get(This, stack), s.step()?);
    s.bind(Stack)?;
    see!(
        CallAt(Load(index), Undef, [Int(0), Stack, Int(-1)], 3),
        s.step()?
    );
    s.bind(Result)?;
    see!(Return(Result), s.step()?);
    if stack.atom != field || s.indirect != [Load(index)] {
        return None;
    }
    Some((stack, index))
}

// A virtual push can change only length and indexed properties.
// The path stack could itself be an ancestor of a different receiver.
fn unaffected_by_push(m: &PreparedModule<'_>, s: Site) -> Option<bool> {
    let key = m.view.string_to_rust(s.atom.into())?;
    Some(key != "length" && key.parse::<u32>().is_err())
}
struct Invariants {
    setup: String,
    per: String,
    cost: usize,
}
fn split(
    m: &PreparedModule<'_>,
    predictions: Predictions<'_>,
    v: &Visit,
    f: &FuncAnalysis,
    prefix: &str,
    rank: &rank::Rank,
) -> Option<Invariants> {
    let mut t = Trace {
        ops: vec![Op::Input; 5],
        fields: BTreeMap::new(),
        reused: 0,
        calls: 0,
        depth: 0,
    };
    if t.call(m, predictions, f, 0, CLOSURE, &[ARG])? != FALSE || t.calls < 2 {
        return None;
    }
    let mut setup = String::new();
    let mut per = String::new();
    let mut varies = vec![false; t.ops.len()];
    let mut cost = t.calls;
    let mut ranked = None;
    let mut current = None;
    for (i, &op) in t.ops.iter().enumerate() {
        if let Op::Read(_, s) | Op::Method(_, s) = op
            && !unaffected_by_push(m, s)?
        {
            return None;
        }
        let deps = match op {
            Op::Input | Op::Global(_) => vec![],
            Op::Read(ARG, s) if s.atom == v.node.atom => {
                cost += 4;
                current = Some(i);
                varies[i] = true;
                writeln!(per, "uint64_t v{i}=node;").ok()?;
                continue;
            }
            Op::Read(ARG, s) => {
                if ranked.is_some() {
                    return None;
                }
                ranked = Some(i);
                let name = format!("rank_{}", v.node.owner);
                let ic = s.ic();
                let atom = s.atom;
                writeln!(setup,"uint64_t v{i};uint32_t left=fuel;TR(ibex_aot_compact_get_by_id(vm,cage,path,{atom},{ic},&v{i})==2);TR({name}(vm,fp,path,&left,&v{i}));").ok()?;
                continue;
            }
            Op::Replay(n) => {
                if Some(n) != current {
                    return None;
                }
                cost += 4;
                continue;
            }
            Op::Capture(x, _)
            | Op::Cell(x)
            | Op::First(x)
            | Op::Read(x, _)
            | Op::RequireObject(x)
            | Op::NotNullish(x)
            | Op::Falsy(x)
            | Op::Guard(x, _)
            | Op::Method(x, _) => vec![x],
            Op::DifferentObject(a, b) => vec![a, b],
            Op::Builtin(c, r, x) => vec![c, r, x],
        };
        if deps.iter().any(|&j| Some(j) == ranked) {
            return None;
        }
        varies[i] = deps.iter().any(|&j| varies[j]);
        let s = if varies[i] { &mut per } else { &mut setup };
        if let Op::Read(x, _) | Op::Method(x, _) = op {
            writeln!(s, "TR(v{x}!=stack);").ok()?;
        }
        s.push_str(&t.one(prefix, None, i, op));
    }
    if ranked.is_none() || current.is_none() || rank.n != 1 || rank.search.stride != 2 {
        return None;
    }
    Some(Invariants { setup, per, cost })
}
pub(super) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    m: Option<&PreparedModule<'_>>,
) -> Option<()> {
    let m = m?;
    let predictions = targets(ctx, m)?;
    if !ctx.fa.has_loops
        || !m.compiled_fns.contains(&ctx.fa.fn_id)
        || ctx.frame_backed
        || std::env::var("IBEX_AOT_DESCENT").as_deref() != Ok("1")
    {
        return None;
    }
    let v = visit(ctx.fa, predictions)?;
    let a = adapter(m.analyses.get(v.call as usize)?.as_ref()?, m, false)?;
    let b = adapter(m.analyses.get(v.each as usize)?.as_ref()?, m, true)?;
    if a.stack.atom != b.stack.atom || a.push.atom != b.push.atom {
        return None;
    }
    let src = m
        .analyses
        .iter()
        .flatten()
        .filter(|f| m.compiled_fns.contains(&f.fn_id));
    let t = classify(m, &v, predictions)?;
    if ![v.call, v.each]
        .into_iter()
        .all(|id| m.compiled_fns.contains(&id))
    {
        return None;
    }
    let fw = src.clone().find_map(forward)?;
    let (end, neq) = src.clone().find_map(|f| terminal(f, &v))?;
    let (top, index) = src.clone().find_map(|f| read_top(f, a.stack.atom))?;
    let rank = rank::choose(m, predictions)?;
    if rank.search.field != a.stack.atom {
        return None;
    }
    for site in [
        v.node,
        v.array,
        v.predicate,
        v.multi,
        v.single,
        fw.test,
        fw.apply,
        end,
        top,
        a.push,
    ] {
        if !unaffected_by_push(m, site)? {
            return None;
        }
    }
    let (check, parts) = unique(candidates(m, predictions, v.check, |f| {
        split(m, predictions, &v, f, ctx.prefix, &rank)
    })?)?;
    emit_visitor(
        out, helpers, ctx, &v, &t, &fw, &a, &b, top, index, end, neq, &rank, check, parts,
    )
}
#[allow(clippy::too_many_arguments)]
fn emit_visitor(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    v: &Visit,
    t: &Table,
    fw: &Forward,
    a: &Adapter,
    b: &Adapter,
    top: Site,
    index: u8,
    end: Site,
    neq: u32,
    rank: &rank::Rank,
    check: u32,
    parts: Invariants,
) -> Option<()> {
    let id = v.node.owner;
    let prefix = ctx.prefix;
    if !helpers.contains("#define IBEX_SEARCH") {
        helpers.push_str(include_str!("../literal/search.c"));
    }
    if !helpers.contains("#define IBEX_READONLY_TRACE") {
        helpers.push_str(include_str!("guards.c"));
    }
    helpers.push_str(&rank.emit(prefix, id));
    let mut s = include_str!("recursive/walk.c").to_owned();
    let guard = |n| format!("tr_walk_cl(vm,read,{n},{prefix}_fn_{n})");
    let mut table = guard(t.id);
    if let Some(n) = t.other {
        write!(table, "||{}", guard(n)).ok()?;
        table = format!("({table})");
    }
    s = s.replace("$table_guard", &table);
    for (k, n) in [
        ("ROOT", id),
        ("CURRENT", top.owner),
        ("CHECK", check),
        ("KEYS", t.labels),
        ("MANY", v.each),
        ("ONE", v.call),
        ("TAIL", end.owner),
        ("TRAP", fw.test.owner),
    ] {
        s = s.replace(&format!("$fn{k}"), &format!("{n},{prefix}_fn_{n}"));
    }
    for (k, n) in [
        ("PATH", v.path),
        ("NOW", index),
        ("EACH", b.wrapper),
        ("CALL", a.wrapper),
        ("SELF", v.again),
        ("PRED", v.skip),
        ("ACCESS", v.keys),
        ("ARG", t.keys),
        ("SOURCE", t.source),
        ("DICT", t.dict),
        ("LABEL", t.label),
        ("FINAL", v.after),
        ("FEATURE", fw.feature),
    ] {
        s = s.replace(&format!("$up{k}"), &n.to_string());
    }
    for (k, site) in [
        ("ROOT", v.node),
        ("STACK", top),
        ("GROUP", v.multi),
        ("SINGLE", v.single),
        ("PUSH", a.push),
        ("CONFIG", fw.test),
        ("APPLY", fw.apply),
        ("KIND", end),
        ("PRED", v.predicate),
    ] {
        s = s.replace(&format!("$get{k}"), &format!("{},{}", site.atom, site.ic()));
    }
    s = s
        .replace("$id", &id.to_string())
        .replace("$global", &fw.global.ic())
        .replace("$array", &v.array.ic())
        .replace("$key", &end.atom.to_string())
        .replace("$exclude", &neq.to_string())
        .replace("$stable", &parts.setup)
        .replace("$dynamic", &parts.per)
        .replace("$check_cost", &parts.cost.to_string());
    helpers.push_str(&s);
    writeln!(
        out,
        "    if(no_effect_{id}(vm,fp)){{*out_ret=ETAG_UNDEFINED;return DISPATCH_OK;}}"
    )
    .ok()?;
    Some(())
}
