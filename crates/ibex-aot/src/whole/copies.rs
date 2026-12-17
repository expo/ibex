//! Repeated traversals that copy small integers or leave all fields unchanged.
//! @ref LLP 0024#33-static-whole-program-aot — cache locations, never their contents.
use super::emit::{Body, Emit};
use super::heap::LOCAL;
use super::plan::{Plan, Target};
use super::types::{INT, SMI_HI, SMI_LO};
use super::views::{View, single};
use crate::analyze::DecodedOp::{self, *};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Copies {
    // At most one local buffer per activation, owned by a single loop call.
    owners: BTreeMap<usize, (usize, u32)>,
    walks: BTreeMap<usize, BTreeSet<usize>>,
    stores: BTreeMap<usize, Store>,
    tracked: BTreeSet<usize>,
}

#[derive(Clone, Copy)]
struct Store {
    index: usize,
    name: u32,
    src: (u8, usize),
    dst: (u8, usize),
}

fn slot(p: &Plan, g: usize, i: usize, r: u8, name: u32) -> Option<usize> {
    let t = p.s.types.get(*p.groups[g].facts.before[i].get(r as usize)?);
    let slot = p.slot(*t.objs.first()?, name)?;
    (t.bits == 0
        && t.objs
            .iter()
            .all(|&o| o & LOCAL == 0 && p.slot(o, name) == Some(slot)))
    .then_some(slot)
}

// A projection may choose between references, but the moved field must
// influence neither that choice nor the addresses it returns.
fn projection(p: &Plan, g: usize, payload: u32) -> bool {
    let group = &p.groups[g];
    let fa = &p.s.funcs[group.key.fn_id as usize].fa;
    !fa.has_loops
        && fa.insts.iter().all(|inst| match inst.op {
            GetById { atom, .. } | GetGlobalById { atom, .. } => p.s.sid(atom.into()) != payload,
            LoadThis(_)
            | Ret(_)
            | Mov { .. }
            | LoadZero(_)
            | LoadI8 { .. }
            | Eq { .. }
            | StrictEq { .. }
            | JFalse { .. }
            | JTrue { .. }
            | Jmp { .. } => true,
            _ => false,
        })
}

fn store(p: &Plan, known: &[Body], g: usize) -> Option<Store> {
    let group = &p.groups[g];
    if known[g].fails || known[g].bad.is_some() || !group.args.is_empty() || group.key.fresh {
        return None;
    }
    let code = &p.s.funcs[group.key.fn_id as usize].fa.insts;
    let [prefix @ .., read, write, end] = code.as_slice() else {
        return None;
    };
    let GetById {
        dst: value,
        obj: src,
        atom,
        ..
    } = read.op
    else {
        return None;
    };
    let PutById {
        obj: dst,
        val,
        atom: field,
        ..
    } = write.op
    else {
        return None;
    };
    let index = prefix.len();
    let name = p.s.sid(atom.into());
    let t = p.s.types.get(group.facts.def[index]);
    if !matches!(end.op, RetUndef)
        || name != p.s.sid(field.into())
        || value != val
        || value == dst
        || t.bits != INT
        || !t.objs.is_empty()
        || t.lo < SMI_LO
        || t.hi > SMI_HI
        || group.facts.adds.get(&(index + 1)) != Some(&None)
    {
        return None;
    }
    for (i, inst) in prefix.iter().enumerate() {
        match inst.op {
            LoadThis(_) | Mov { .. } => (),
            GetById { atom, .. } if p.s.sid(atom.into()) != name => (),
            CallProp0 { atom, .. }
                if p.s.sid(atom.into()) != name && projection(p, single(group, i)?, name) =>
            {
            }
            _ => return None,
        }
    }
    Some(Store {
        index,
        name,
        src: (src, slot(p, g, index, src, name)?),
        dst: (dst, slot(p, g, index, dst, name)?),
    })
}

// A deterministic leaf may compute new values. Record a fixed
// point only when every store preserves the slot bit for bit. No JS calls,
// element writes, getters with effects, allocation of objects or upvalues.
fn tracked_field(p: &Plan, g: usize) -> Option<u32> {
    let group = &p.groups[g];
    let fa = &p.s.funcs[group.key.fn_id as usize].fa;
    if group.key.fresh || !group.args.is_empty() || fa.has_loops {
        return None;
    }
    let mut field = None;
    for (i, inst) in fa.insts.iter().enumerate() {
        match inst.op {
            PutById { obj, atom, .. } => {
                let name = p.s.sid(atom.into());
                slot(p, g, i, obj, name)?;
                if group.facts.adds.get(&i) != Some(&None) || field.is_some_and(|n| n != name) {
                    return None;
                }
                field = Some(name);
            }
            LoadThis(_)
            | LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | Mov { .. }
            | GetById { .. }
            | GetGlobalById { .. }
            | RetUndef
            | Eq { .. }
            | StrictEq { .. }
            | JTrue { .. }
            | JFalse { .. }
            | Jmp { .. }
            | Add { .. }
            | AddN { .. }
            | Sub { .. }
            | SubN { .. }
            | Mul { .. }
            | MulN { .. }
            | Div { .. }
            | DivN { .. }
            | AddI8N { .. }
            | IncDec { .. } => (),
            _ => return None,
        }
    }
    field
}

impl Copies {
    pub(super) fn find(p: &Plan, known: &[Body], recursive: &BTreeSet<usize>, memoize: bool) -> Self {
        let mut out = Self::default();
        for (g, group) in p.groups.iter().enumerate() {
            if recursive.contains(&g)
                || known[g].bad.is_some()
                || out.owners.contains_key(&g)
                || !group.args.is_empty()
                || known[g].batch.is_none()
            {
                continue;
            }
            let Some(view) = View::find(p, known, g) else {
                continue;
            };
            let fa = &p.s.funcs[group.key.fn_id as usize].fa;
            // Each visit depends only on the receiver, loop counters and
            // the stable collection. Unrecognized dispatch arms cancel recording.
            let mut arms = BTreeSet::new();
            if !fa.insts.iter().enumerate().all(|(i, inst)| match inst.op {
                LoadThis(_)
                | LoadZero(_)
                | AddI8N { .. }
                | IncDec { .. }
                | JLess { .. }
                | JLessN { .. }
                | IncAndJLessN { .. }
                | Jmp { .. }
                | RetUndef => true,
                CallProp0 { .. } | CallProp1 { .. } if view.has(i) => true,
                CallProp0 { dst, .. }
                    if !fa.live_after[i].contains(dst) && !group.facts.targets[i].is_empty() =>
                {
                    group.facts.targets[i].iter().all(|t| match t {
                        Target::Group(child) => {
                            arms.insert(*child);
                            true
                        }
                        _ => false,
                    })
                }
                _ => false,
            }) {
                continue;
            }
            let stores: Vec<_> = arms
                .iter()
                .filter_map(|&c| store(p, known, c).map(|s| (c, s)))
                .collect();
            // The copy list re-reads live values. Skipping a fixed-point
            // traversal instead relies on the result of a previous call.
            let tracked: Vec<_> = arms
                .iter()
                .filter(|&&c| memoize && !stores.iter().any(|(s, _)| *s == c))
                .filter_map(|&c| tracked_field(p, c).map(|name| (c, name)))
                .collect();
            let Some(name) = stores
                .first()
                .map(|(_, s)| s.name)
                .or_else(|| tracked.first().map(|&(_, n)| n))
            else {
                continue;
            };
            if stores.iter().any(|(_, s)| s.name != name) {
                continue;
            }
            let mut used = false;
            for (caller, outer) in p.groups.iter().enumerate() {
                if recursive.contains(&caller)
                    || known[caller].bad.is_some()
                    || out.owners.contains_key(&caller)
                    || out.walks.contains_key(&caller)
                {
                    continue;
                }
                let f = &p.s.funcs[outer.key.fn_id as usize];
                let site = f
                    .cfg
                    .blocks
                    .iter()
                    .filter(|b| b.in_loop)
                    .flat_map(|b| b.start..b.end)
                    .find(|&i| {
                        matches!(f.fa.insts[i].op, CallProp0 { .. }) && single(outer, i) == Some(g)
                    });
                if let Some(i) = site {
                    out.owners.insert(caller, (i, name));
                    used = true;
                }
            }
            if used {
                arms.retain(|&c| matches!(p.s.funcs[p.groups[c].key.fn_id as usize].fa.insts.as_slice(), [one] if matches!(one.op, RetUndef)));
                arms.extend(stores.iter().map(|(c, _)| *c));
                for (c, n) in tracked {
                    if n == name {
                        arms.insert(c);
                        out.tracked.insert(c);
                    }
                }
                out.stores.extend(stores);
                out.walks.insert(g, arms);
            }
        }
        out
    }

    pub(super) fn takes(&self, g: usize) -> bool {
        self.walks.contains_key(&g) || self.stores.contains_key(&g) || self.tracked.contains(&g)
    }

    pub(super) fn head(&self, g: usize) -> &'static str {
        if self.owners.contains_key(&g) {
            "WhCopies local_;local_.cost=0;"
        } else if self.walks.contains_key(&g) {
            "if(copies_&&wh_replay(cage,copies_,self,&fuel))return (WhS){SV_UNDEFINED,0u,fuel};"
        } else {
            ""
        }
    }
}

impl Emit<'_, '_> {
    pub(super) fn observe_store(&mut self, obj: u8, k: &str, name: u32) {
        let c = &self.tables.copies;
        if c.tracked.contains(&self.g) {
            self.line(format!(
                "if(copies_)copies_->changed|=WH_GET(s{obj},{k})^v_;"
            ));
        } else if c.owners.get(&self.g).is_some_and(|&(_, n)| n == name) {
            self.line(format!(
                "if(local_.cost&&!local_.n&&WH_GET(s{obj},{k})!=v_)local_.cost=0;"
            ));
        }
    }

    pub(super) fn copy_step(&mut self, op: DecodedOp) {
        let copies = &self.tables.copies;
        if let Some(&(site, name)) = copies.owners.get(&self.g) {
            // Invalidate before any operation that could change the graph.
            let safe = match op {
                LoadZero(_)
                | LoadI8 { .. }
                | LoadI32 { .. }
                | Mov { .. }
                | GetById { .. }
                | AddI8N { .. }
                | IncDec { .. }
                | Eq { .. }
                | Add { .. }
                | AddN { .. }
                | Neq { .. }
                | StrictEq { .. }
                | StrictNeq { .. }
                | JTrue { .. }
                | JFalse { .. }
                | Jmp { .. }
                | JLess { .. }
                | JLessN { .. }
                | IncAndJLessN { .. } => true,
                PutById { obj, atom, .. } => {
                    // Normal emission checks nullable receivers before the
                    // write. A failed check exits, dropping the local log.
                    let facts = &self.p.groups[self.g].facts;
                    let t = self.p.s.types.get(facts.before[self.idx][obj as usize]);
                    self.p.s.sid(atom.into()) == name
                        && facts.adds.get(&self.idx) == Some(&None)
                        && !t.objs.is_empty()
                        && t.objs.iter().all(|&o| self.p.slot(o, name).is_some())
                }
                _ => self.idx == site,
            };
            if !safe {
                self.line("local_.cost=0;");
            }
        } else if let Some(s) = copies.stores.get(&self.g)
            && self.idx == s.index
        {
            let ((a, x), (b, y)) = (s.src, s.dst);
            self.line(format!("if(copies_)wh_record(copies_,s{a}+OFF_OBJ_SLOTS+4u*{x}u,s{b}+OFF_OBJ_SLOTS+4u*{y}u);"));
        } else if copies.walks.contains_key(&self.g) && matches!(op, RetUndef) {
            self.line("if(copies_)wh_finish(copies_,fuel);");
        }
    }

    pub(super) fn copy_arg(&mut self, g: usize) -> &'static str {
        let copies = &self.tables.copies;
        if let Some(arms) = copies.walks.get(&self.g) {
            if arms.contains(&g) {
                if copies.tracked.contains(&g) {
                    self.line("if(copies_)copies_->tracked=1;");
                    return ",copies_";
                }
                return if copies.stores.contains_key(&g) {
                    ",copies_"
                } else {
                    ""
                };
            }
            if !self.view.as_ref().is_some_and(|v| v.has(self.idx)) {
                self.line("copies_=NULL;");
            }
        }
        if !self.tables.copies.takes(g) {
            return "";
        }
        if self
            .tables
            .copies
            .owners
            .get(&self.g)
            .is_some_and(|&(i, _)| i == self.idx)
        {
            ",&local_"
        } else {
            ",NULL"
        }
    }
}
