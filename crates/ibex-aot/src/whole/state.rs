//! What one function knows at one instruction: the type of every register, the objects only it
//! can see, and which comparison each boolean register holds.

use super::heap::{LOCAL, Local, Time, Ty0};
use super::types::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq { strict: bool },
}

/// What a boolean register says about other registers when it is true.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cond {
    Cmp(Cmp, u8, u8),
    /// `typeof` of the register is one of these kinds (an index of `JTypeOf`).
    TypeOf(u8, u8),
    InstanceOf(u8, u8),
    Truthy(u8),
    /// The register holds `typeof` of this one, a string.
    TypeName(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    pub(crate) regs: Vec<Ty>,
    pub(crate) locals: BTreeMap<u32, Local>,
    /// Single objects' properties assigned in a branch, on every path to here -> the earliest
    /// of those assignments.
    pub(crate) must: BTreeMap<(u32, u32), Time>,
    /// Condition and whether it is negated.
    pub(crate) conds: Vec<Option<(Cond, bool)>>,
    /// The register each one was copied from, or itself.
    pub(crate) root: Vec<u8>,
}

fn has_local(t: &Type) -> bool {
    t.objs.last().is_some_and(|o| o & LOCAL != 0)
}

impl State {
    pub(crate) fn new(n: usize, undef: Ty) -> Self {
        Self { regs: vec![undef; n], locals: BTreeMap::new(), must: BTreeMap::new(), conds: vec![None; n], root: (0..n).map(|r| r as u8).collect() }
    }

    pub(crate) fn set(&mut self, r: u8, t: Ty) {
        self.regs[r as usize] = t;
        self.conds[r as usize] = None;
        for c in &mut self.conds {
            if let Some((Cond::Cmp(_, a, b) | Cond::InstanceOf(a, b), _)) = *c
                && (a == r || b == r)
            {
                *c = None;
            }
            if let Some((Cond::TypeOf(a, _) | Cond::Truthy(a) | Cond::TypeName(a), _)) = *c
                && a == r
            {
                *c = None;
            }
        }
        // Another copy takes over as the origin of the copies of `r`.
        let heir = (0..self.root.len() as u8).find(|&x| x != r && self.root[x as usize] == r);
        if let Some(h) = heir {
            self.root.iter_mut().filter(|x| **x == r).for_each(|x| *x = h);
        }
        self.root[r as usize] = r;
    }

    /// Give every register that holds the same value as `r` the narrower type `t`.
    pub(crate) fn refine(&mut self, r: u8, f: &mut dyn FnMut(Ty) -> Ty) -> bool {
        let root = self.root[r as usize];
        let mut live = true;
        for x in 0..self.regs.len() {
            if self.root[x] == root {
                self.regs[x] = f(self.regs[x]);
                live &= self.regs[x] != NEVER;
            }
        }
        live
    }

    /// Replace each object id `o` in the state's types.
    pub(crate) fn rename(&mut self, types: &mut Types, from: u32, to: u32) {
        let mut swap = |t: &mut Ty| *t = rename(types, *t, from, to);
        self.regs.iter_mut().for_each(&mut swap);
        for l in self.locals.values_mut() {
            l.fields.iter_mut().map(|f| &mut f.1).for_each(&mut swap);
            l.tuple.iter_mut().for_each(&mut swap);
            l.upvals.iter_mut().for_each(&mut swap);
            swap(&mut l.elems.0);
            swap(&mut l.any.0);
            swap(&mut l.cell.0);
        }
    }

    /// Local objects the type refers to.
    pub(crate) fn locals_in(types: &Types, t: Ty) -> Vec<u32> {
        let t = types.get(t);
        if has_local(t) { t.objs.iter().filter(|o| *o & LOCAL != 0).map(|o| o & !LOCAL).collect() } else { Vec::new() }
    }

    /// Join `o` in. Both must hold the same local objects. Returns fields that became optional.
    pub(crate) fn join(&mut self, types: &mut Types, o: &State, widen: bool) -> Vec<(u32, u32, Ty)> {
        let mut rest = Vec::new();
        for (a, &b) in self.regs.iter_mut().zip(&o.regs) {
            *a = if widen { types.widen(*a, b) } else { types.join(*a, b) };
        }
        for (id, l) in &mut self.locals {
            let (mut j, r) = l.join(types, &o.locals[id]);
            if widen {
                for (f, old) in j.fields.iter_mut().zip(&l.fields) {
                    f.1 = types.widen(old.1, f.1);
                }
                j.elems = Ty0(types.widen(l.elems.0, j.elems.0));
                j.cell = Ty0(types.widen(l.cell.0, j.cell.0));
            }
            rest.extend(r.into_iter().map(|(n, t)| (*id, n, t)));
            *l = j;
        }
        self.must = std::mem::take(&mut self.must)
            .into_iter()
            .filter_map(|(k, t)| o.must.get(&k).map(|u| (k, if t[..] < u[..] { t } else { u.clone() })))
            .collect();
        for (a, b) in self.conds.iter_mut().zip(&o.conds) {
            if a != b {
                *a = None;
            }
        }
        for r in 0..self.root.len() {
            if self.root[r] != o.root[r] {
                self.root[r] = r as u8;
            }
        }
        // A register copied from one that is no longer an origin stands for itself.
        for r in 0..self.root.len() {
            let x = self.root[r] as usize;
            if self.root[x] != x as u8 {
                self.root[r] = r as u8;
            }
        }
        rest
    }
}

pub(crate) fn rename(types: &mut Types, t: Ty, from: u32, to: u32) -> Ty {
    let x = types.get(t);
    if x.objs.binary_search(&from).is_err() {
        return t;
    }
    let mut n = x.clone();
    n.objs.retain(|&o| o != from);
    n.objs.push(to);
    n.objs.sort_unstable();
    n.objs.dedup();
    types.put(n)
}
