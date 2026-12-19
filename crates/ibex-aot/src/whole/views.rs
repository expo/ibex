//! Loop-invariant array metadata behind transparent method calls.
//! @ref LLP 0024#33-static-whole-program-aot — prove stability across the entire call graph.
use super::emit::{Body, Form, form};
use super::heap::{Kind, LOCAL};
use super::plan::{Group, Missing, Plan, Target};
use crate::analyze::{DecodedOp::*, op_use_def};
use std::collections::{BTreeMap, BTreeSet};

type Path = Vec<(u32, usize)>;

pub(super) struct View {
    path: Path,
    sites: BTreeMap<usize, Option<u8>>,
}

pub(super) fn single(group: &Group, i: usize) -> Option<usize> {
    let targets = &group.facts.targets[i];
    match targets.first()? {
        Target::Group(g) if targets.len() == 1 && group.facts.throws[i] != Missing::Class => Some(*g),
        _ => None,
    }
}

// A chain of fixed instance fields, possibly continued by another method.
// Every instruction must execute once. This also makes the fuel cost exact.
fn getter(p: &Plan, known: &[Body], g: usize, indexed: bool, path: &mut Path) -> Option<()> {
    let group = &p.groups[g];
    let body = &known[g];
    body.batch?;
    if body.fails
        || body.bad.is_some()
        || group.key.fresh
        || group.args.len() != usize::from(indexed)
    {
        return None;
    }
    if indexed && form(p.s.types.get(group.args[0])) != Form::Int {
        return None;
    }
    let want = if indexed { Form::Slot } else { Form::Int };
    if form(p.s.types.get(group.ret)) != want {
        return None;
    }
    let insts = &p.s.funcs[group.key.fn_id as usize].fa.insts;
    let [first, fields @ .., read, last] = insts.as_slice() else {
        return None;
    };
    let LoadThis(mut r) = first.op else {
        return None;
    };
    let Ret(out) = last.op else { return None };
    for (i, inst) in fields.iter().enumerate() {
        let GetById { dst, obj, atom, .. } = inst.op else {
            return None;
        };
        if obj != r || indexed && r == 0 {
            return None;
        }
        let name = p.s.sid(atom.into());
        let t = p.s.types.get(*group.facts.before[i + 1].get(r as usize)?);
        let slot = p.slot(*t.objs.first()?, name)?;
        if t.bits != 0
            || !t
                .objs
                .iter()
                .all(|&o| o & LOCAL == 0 && p.slot(o, name) == Some(slot))
        {
            return None;
        }
        path.push((name, slot));
        r = dst;
    }
    if indexed && r == 0 {
        return None;
    }
    let i = insts.len() - 2;
    let t = p.s.types.get(*group.facts.before[i].get(r as usize)?);
    if t.bits != 0 || t.objs.is_empty() {
        return None;
    }
    match read.op {
        GetLength { dst, obj } if !indexed && dst == out && obj == r => (),
        GetByVal { dst, obj, key: 0 } if indexed && dst == out && obj == r => (),
        CallProp0 { dst, obj, .. } if !indexed && dst == out && obj == r => {
            return getter(p, known, single(group, i)?, indexed, path);
        }
        CallProp1 {
            dst, obj, a0: 0, ..
        } if indexed && dst == out && obj == r => {
            return getter(p, known, single(group, i)?, indexed, path);
        }
        _ => return None,
    }
    t.objs
        .iter()
        .all(|&o| o & LOCAL == 0 && matches!(p.s.objs[o as usize].kind, Kind::Array))
        .then_some(())
}

// Even a write through an alias counts. Only ordinary named writes to
// unrelated instance fields are allowed. A side exit discards the view.
fn stable(p: &Plan, g: usize, path: &Path) -> bool {
    let mut todo = vec![g];
    let mut seen = BTreeSet::new();
    while let Some(g) = todo.pop() {
        if !seen.insert(g) {
            continue;
        }
        let group = &p.groups[g];
        for t in group.facts.targets.iter().flatten() {
            let Target::Group(callee) = t else {
                return false;
            };
            todo.push(*callee);
        }
        for (i, inst) in p.s.funcs[group.key.fn_id as usize]
            .fa
            .insts
            .iter()
            .enumerate()
        {
            match inst.op {
                PutById { obj, atom, .. } => {
                    let name = p.s.sid(atom.into());
                    let Some(&ty) = group.facts.before[i].get(obj as usize) else {
                        return false;
                    };
                    let t = p.s.types.get(ty);
                    if path.iter().any(|&(n, _)| n == name)
                        || t.bits != 0
                        || t.objs.is_empty()
                        || !t.objs.iter().all(|&o| p.slot(o, name).is_some())
                    {
                        return false;
                    }
                }
                PutByVal { .. }
                | PutByIdx { .. }
                | Construct { .. }
                | StoreCell { .. }
                | PutGlobalById { .. } => return false,
                _ => (),
            }
        }
    }
    true
}

impl View {
    pub(super) fn has(&self, i: usize) -> bool {
        self.sites.contains_key(&i)
    }

    pub(super) fn find(p: &Plan, known: &[Body], g: usize) -> Option<Self> {
        let group = &p.groups[g];
        let f = &p.s.funcs[group.key.fn_id as usize].fa;
        if !f.has_loops
            || group.key.fresh
            || group.key.class.is_none()
            || p.s.types.get(group.this).bits != 0
        {
            return None;
        }
        let LoadThis(r) = f.insts.first()?.op else {
            return None;
        };
        // Hoist only from the unconditional prefix. Even when a later
        // access has a precise type, an earlier branch may skip it.
        let first = f
            .insts
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, inst)| {
                !matches!(
                    inst.op,
                    LoadZero(_) | LoadUndef(_) | LoadNull(_) | LoadTrue(_) | LoadFalse(_)
                )
            })?
            .0;
        let mut paths: BTreeMap<Path, BTreeMap<usize, Option<u8>>> = BTreeMap::new();
        for (i, inst) in f.insts.iter().enumerate().skip(1) {
            if op_use_def(inst.op, f.meta.num_regs).1.contains(r) {
                return None;
            }
            let index = match inst.op {
                CallProp0 { obj, .. } if obj == r => None,
                CallProp1 { obj, a0, .. } if obj == r => Some(a0),
                _ => continue,
            };
            let Some(child) = single(group, i) else {
                continue;
            };
            let mut path = vec![];
            if getter(p, known, child, index.is_some(), &mut path).is_some() && !path.is_empty() {
                paths.entry(path).or_default().insert(i, index);
            }
        }
        let (path, sites) = paths.into_iter().find(|(path, sites)| {
            sites.get(&first) == Some(&None)
                && sites.values().any(Option::is_some)
                && stable(p, g, path)
        })?;
        Some(Self { path, sites })
    }

    pub(super) fn head(&self) -> String {
        let array = self
            .path
            .iter()
            .fold("self".to_string(), |s, (_, k)| format!("WH_GET({s},{k}u)"));
        format!("const WhView view=wh_view(cage,{array});")
    }

    pub(super) fn read(&self, i: usize, forms: &[Form]) -> Option<String> {
        match *self.sites.get(&i)? {
            None => Some("view.len".into()),
            Some(k) if forms[k as usize] == Form::Int => {
                Some(format!("wh_view_at(cage,view,i{k})"))
            }
            _ => None,
        }
    }
}
