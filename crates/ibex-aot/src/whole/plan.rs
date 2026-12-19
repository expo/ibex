//! What to compile and what each instruction of it works on: contexts of a function that share
//! the receiver's class become one C function, whose types are the join of theirs.

use super::heap::{Kind, LOCAL, Time};
use super::solve::{At, Solver};
use super::types::*;
use std::collections::{BTreeMap, BTreeSet};

/// Objects made by one constructor: what their fields are and where.
#[derive(Debug)]
pub(crate) struct Class {
    /// The prototype object, which also identifies the class at run time.
    pub(crate) proto: u32,
    /// Fields every instance has from the moment it is visible, by slot.
    pub(crate) fields: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Key {
    pub(crate) fn_id: u32,
    /// Class of the receiver, when there is one.
    pub(crate) class: Option<usize>,
    /// The receiver is still under construction.
    pub(crate) fresh: bool,
}

/// Target of a call instruction.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Group(usize),
    Native(String),
    /// Something the analysis does not know.
    Unknown,
}

/// Whether a call can meet a callee that is not a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Missing {
    Never,
    /// Its type says so. The analysis does not know when a program fills in its prototypes, so
    /// for a method this is no news: entry checks that they hold the module's functions.
    Type,
    /// A receiver's class has no such method at any time.
    Class,
}

#[derive(Default)]
pub(crate) struct Facts {
    /// Register types before each instruction; empty where it never runs.
    pub(crate) before: Vec<Vec<Ty>>,
    /// Type each instruction gives its destination.
    pub(crate) def: Vec<Ty>,
    /// Register types at the entry of each block.
    pub(crate) entry: Vec<Vec<Ty>>,
    pub(crate) targets: Vec<BTreeSet<Target>>,
    pub(crate) throws: Vec<Missing>,
    /// Index a store gives a new field of an object under construction.
    pub(crate) adds: BTreeMap<usize, Option<usize>>,
    /// Reads that find their field in an object under construction.
    pub(crate) present: BTreeSet<usize>,
    /// Classes `new` makes at each instruction.
    pub(crate) makes: Vec<BTreeSet<Option<usize>>>,
}

pub(crate) struct Group {
    pub(crate) key: Key,
    pub(crate) ctxs: Vec<u32>,
    pub(crate) this: Ty,
    pub(crate) args: Vec<Ty>,
    pub(crate) ret: Ty,
    /// Closure objects that run this code.
    pub(crate) clos: BTreeSet<u32>,
    pub(crate) facts: Facts,
}

pub(crate) struct Plan<'a> {
    pub(crate) s: Solver<'a>,
    pub(crate) classes: Vec<Class>,
    class_of: BTreeMap<u32, usize>,
    pub(crate) groups: Vec<Group>,
    /// Functions with a context that is in no group.
    pub(crate) stray: BTreeSet<u32>,
    /// Single objects whose place never changes once set -> how to reach them from the global
    /// object: the holder and what to read from it.
    pub(crate) paths: BTreeMap<u32, (u32, Step)>,
    /// From when on each of those can be reached.
    pub(crate) ready: BTreeMap<u32, Time>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Prop(u32),
    /// Captured value of a closure, through its cell if it is one.
    Upval(usize),
}

impl<'a> Plan<'a> {
    pub(crate) fn new(s: Solver<'a>) -> Self {
        let mut p = Self { s, classes: Vec::new(), class_of: BTreeMap::new(), groups: Vec::new(), stray: BTreeSet::new(), paths: BTreeMap::new(), ready: BTreeMap::from([(0, Time::from([]))]) };
        p.find_paths();
        p.find_classes();
        p.find_groups();
        p.record();
        p
    }

    fn find_paths(&mut self) {
        let mut todo = vec![0u32];
        while let Some(o) = todo.pop() {
            let mut next: Vec<(u32, Step, Time)> = Vec::new();
            let props: Vec<(u32, (Ty, Time))> = self.s.objs[o as usize].props.iter().filter_map(|(n, p)| p.settled().map(|t| (*n, t))).collect();
            for (n, (t, at)) in props {
                let t = self.s.types.get(t);
                if let ([x], 0) = (&t.objs[..], t.bits) {
                    next.push((*x, Step::Prop(n), at));
                }
            }
            for (i, &u) in self.s.objs[o as usize].upvals.iter().enumerate() {
                let t = self.s.types.get(u);
                let ([x], 0) = (&t.objs[..], t.bits) else { continue };
                let held = match self.s.objs[*x as usize].kind {
                    Kind::Cell if self.s.objs[*x as usize].single => self.s.objs[*x as usize].cell.settled(),
                    _ => None,
                };
                if let Some((t, at)) = held.map(|h| (self.s.types.get(h.0), h.1))
                    && let ([x], 0) = (&t.objs[..], t.bits)
                {
                    next.push((*x, Step::Upval(i), at));
                }
            }
            for (x, step, at) in next {
                if x != 0 && x & LOCAL == 0 && self.s.objs[x as usize].single && !matches!(self.s.objs[x as usize].kind, Kind::Native(_)) && !self.paths.contains_key(&x) {
                    let at = at.max(self.ready[&o].clone());
                    self.ready.insert(x, at);
                    self.paths.insert(x, (o, step));
                    todo.push(x);
                }
            }
        }
    }

    fn find_classes(&mut self) {
        let mut by_proto: BTreeMap<u32, usize> = BTreeMap::new();
        let mut made: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for c in &self.s.ctxs {
            if let (Some(o), Some(f)) = (self.s.types.get(c.this).objs.first(), c.left()) {
                let e = made.entry(o & !LOCAL).or_insert_with(|| f.clone());
                let n = e.iter().zip(&f).take_while(|(a, b)| a == b).count();
                e.truncate(n);
            }
        }
        for (id, o) in self.s.objs.iter().enumerate() {
            let (Kind::Inst(_), false) = (&o.kind, o.escaped) else { continue };
            // An object that stays in the function that made it has what its constructor left.
            let Some(init) = o.init.as_ref().or(made.get(&(id as u32))) else { continue };
            let t = self.s.types.get(o.proto);
            let ([proto], 0) = (&t.objs[..], t.bits) else { continue };
            if !self.paths.contains_key(proto) || o.single {
                continue;
            }
            let c = *by_proto.entry(*proto).or_insert_with(|| {
                self.classes.push(Class { proto: *proto, fields: init.clone() });
                self.classes.len() - 1
            });
            let fields = &mut self.classes[c].fields;
            let n = fields.iter().zip(init).take_while(|(a, b)| a == b).count();
            fields.truncate(n.min(32));
            self.class_of.insert(id as u32, c);
        }
    }

    pub(crate) fn class(&self, o: u32) -> Option<usize> {
        self.class_of.get(&(o & !LOCAL)).copied()
    }

    /// Initial storage for a zero-argument Array constructed at these sites.
    pub(super) fn packed_objects(&self, t: &Type) -> bool {
        !t.objs.is_empty() && t.objs.iter().all(|&o| {
            let elem = self.s.objs[(o & !LOCAL) as usize].elems;
            let t = self.s.types.get(elem);
            !t.objs.is_empty() && t.bits & (NUM | UNK) == 0
        })
    }

    /// Slot of field `n` in object `o`, when every such object has it there.
    pub(crate) fn slot(&self, o: u32, n: u32) -> Option<usize> {
        if self.s.deleted.contains(&n) {
            return None;
        }
        self.classes[self.class(o)?].fields.iter().position(|&f| f == n)
    }

    /// The object property `n` of `o` always is, found on a prototype.
    pub(crate) fn inherited(&self, o: u32, n: u32) -> Option<u32> {
        let mut at = o & !LOCAL;
        for hop in 0..16 {
            let x = &self.s.objs[at as usize];
            if self.s.types.get(x.any).bits != 0 || !self.s.types.get(x.any).objs.is_empty() {
                return None;
            }
            match x.props.get(&n).filter(|p| p.assigned()) {
                Some(_) if hop == 0 => return None,
                Some(p) => {
                    let t = self.s.types.get(p.settled()?.0);
                    return if let ([x], 0) = (&t.objs[..], t.bits) { Some(*x) } else { None };
                }
                None => {}
            }
            let p = self.s.types.get(x.proto);
            let ([up], 0) = (&p.objs[..], p.bits) else { return None };
            at = *up;
        }
        None
    }

    fn key_of(&self, cx: u32) -> Option<Key> {
        let c = &self.s.ctxs[cx as usize];
        let t = self.s.types.get(c.this);
        let fresh = t.objs.iter().any(|o| o & LOCAL != 0);
        let class = match &t.objs[..] {
            [] => None,
            objs => {
                let c = self.class(objs[0]);
                if objs.iter().all(|&o| self.class(o) == c) && t.bits & !NULLISH == 0 { c } else { None }
            }
        };
        if fresh && class.is_none() {
            return None;
        }
        Some(Key { fn_id: c.fn_id, class, fresh })
    }

    fn find_groups(&mut self) {
        let mut keys: BTreeMap<Key, usize> = BTreeMap::new();
        for cx in 0..self.s.ctxs.len() as u32 {
            let c = &self.s.ctxs[cx as usize];
            // Code that runs once counts too: whatever calls a function may enter it here.
            if c.fn_id == self.s.view.header.entry_func || !self.s.funcs[c.fn_id as usize].fa.handlers.is_empty() {
                continue;
            }
            let Some(key) = self.key_of(cx) else {
                self.stray.insert(c.fn_id);
                continue;
            };
            let g = *keys.entry(key).or_insert_with(|| {
                self.groups.push(Group { key, ctxs: Vec::new(), this: NEVER, args: Vec::new(), ret: NEVER, clos: BTreeSet::new(), facts: Facts::default() });
                self.groups.len() - 1
            });
            let g = &mut self.groups[g];
            g.ctxs.push(cx);
            g.this = self.s.types.join(g.this, c.this);
            g.ret = self.s.types.join(g.ret, c.ret);
            g.clos.insert(c.clos);
            if g.args.len() < c.args.len() {
                g.args.resize(c.args.len(), NEVER);
            }
            for (a, &b) in g.args.iter_mut().zip(&c.args) {
                *a = self.s.types.join(*a, b);
            }
        }
    }

    /// Interpret every compiled context once more and note the types at each instruction.
    fn record(&mut self) {
        let funcs = self.s.funcs.clone();
        let of: BTreeMap<u32, usize> = self.groups.iter().enumerate().flat_map(|(g, x)| x.ctxs.iter().map(move |&c| (c, g))).collect();
        for g in 0..self.groups.len() {
            let f = &funcs[self.groups[g].key.fn_id as usize];
            let n = f.fa.insts.len();
            let mut facts = Facts {
                before: vec![Vec::new(); n],
                def: vec![NEVER; n],
                entry: vec![Vec::new(); f.cfg.blocks.len()],
                targets: vec![BTreeSet::new(); n],
                throws: vec![Missing::Never; n],
                adds: BTreeMap::new(),
                present: BTreeSet::new(),
                makes: vec![BTreeSet::new(); n],
            };
            let mut absent = BTreeSet::new();
            for cx in self.groups[g].ctxs.clone() {
                let first = self.s.ctxs[cx as usize].first.clone();
                let mut at = At { cx, f: self.groups[g].key.fn_id, pc: 0, time: first, exact: false, certain: false, owner: u32::MAX };
                let this = self.s.types.get(self.s.ctxs[cx as usize].this).objs.first().copied().unwrap_or(0);
                if this & LOCAL != 0 {
                    at.owner = this & !LOCAL;
                }
                for (b, block) in f.cfg.blocks.iter().enumerate() {
                    let Some(mut st) = self.s.ctxs[cx as usize].blocks[b].clone() else { continue };
                    self.merge(&mut facts.entry[b], &st.regs);
                    for i in block.start..block.end {
                        self.merge(&mut facts.before[i], &st.regs);
                        let op = f.fa.insts[i].op;
                        if let crate::analyze::DecodedOp::GetById { obj, atom, .. } = op {
                            let n = self.s.sid(atom.into());
                            let missing = self.s.types.get(st.regs[obj as usize]).objs.iter().any(|o| o & LOCAL != 0 && !st.locals[&(o & !LOCAL)].fields.iter().any(|f| f.0 == n));
                            if missing {
                                absent.insert(i);
                            }
                        }
                        let adding = match op {
                            crate::analyze::DecodedOp::PutById { obj, atom, .. } => {
                                let n = self.s.sid(atom.into());
                                match self.s.types.get(st.regs[obj as usize]).objs[..] {
                                    [o] if o & LOCAL != 0 => {
                                        let l = &st.locals[&(o & !LOCAL)];
                                        match l.fields.iter().any(|f| f.0 == n) {
                                            true => Some(None),
                                            false => Some(Some(if l.partial { usize::MAX } else { l.fields.len() })),
                                        }
                                    }
                                    _ => Some(None),
                                }
                            }
                            _ => None,
                        };
                        if let Some(a) = adding {
                            let e = facts.adds.entry(i).or_insert(a);
                            if *e != a {
                                *e = Some(usize::MAX);
                            }
                        }
                        self.s.place(&mut at, f, b, i);
                        self.s.trace = Some(Vec::new());
                        let on = self.s.exec(&at, &mut st, f, op);
                        for t in self.s.trace.take().unwrap_or_default() {
                            match t {
                                Event::Call(c) => {
                                    facts.targets[i].insert(of.get(&c).map_or(Target::Unknown, |&g| Target::Group(g)));
                                }
                                Event::Native(n) => {
                                    facts.targets[i].insert(Target::Native(n));
                                }
                                Event::Unknown => {
                                    facts.targets[i].insert(Target::Unknown);
                                }
                                Event::Throws(m) => {
                                    let site = match op {
                                        crate::analyze::DecodedOp::GetById { dst, obj, .. } => crate::typed_emit::callee_site(&f.fa, i, dst, obj),
                                        _ => Some(i),
                                    };
                                    if let Some(i) = site {
                                        facts.throws[i] = facts.throws[i].max(m);
                                    }
                                }
                                Event::Make(o) => {
                                    facts.makes[i].insert(self.class(o));
                                }
                            }
                        }
                        if !on {
                            break;
                        }
                        for r in crate::analyze::op_use_def(op, f.fa.meta.num_regs).1.iter() {
                            facts.def[i] = self.s.types.join(facts.def[i], st.regs[r as usize]);
                        }
                    }
                }
            }
            facts.present = (0..n).filter(|i| !absent.contains(i)).collect();
            self.groups[g].facts = facts;
        }
    }

    fn merge(&mut self, into: &mut Vec<Ty>, regs: &[Ty]) {
        if into.is_empty() {
            into.resize(regs.len(), NEVER);
        }
        for (a, &b) in into.iter_mut().zip(regs) {
            *a = self.s.types.join(*a, b);
        }
    }
}

/// What the interpretation met, for [`Plan::record`].
pub(crate) enum Event {
    Call(u32),
    Native(String),
    Unknown,
    Throws(Missing),
    Make(u32),
}
