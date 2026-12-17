//! Forward the top of a packed work stack through a nonempty test.
//! @ref LLP 0024#33-static-whole-program-aot — skip only a balanced pair without growth.
use super::emit::{Body, Emit, Form, MAX_BATCH, form};
use super::heap::{Kind, LOCAL};
use super::plan::{Group, Plan, Target};
use super::views::single;
use crate::analyze::DecodedOp::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Forward {
    starts: BTreeMap<(usize, usize), String>,
    ends: BTreeSet<(usize, usize)>,
}

enum Op {
    Push,
    Length,
    Pop,
}

// Summarize transparent accessors by the own field containing the array.
fn field(p: &Plan, known: &[Body], g: usize, op: Op) -> Option<usize> {
    let group = &p.groups[g];
    let f = &p.s.funcs[group.key.fn_id as usize].fa;
    let [this, load, action, ret] = &f.insts[..] else {
        return None;
    };
    let LoadThis(r) = this.op else { return None };
    let GetById { obj, dst, atom, .. } = load.op else {
        return None;
    };
    if obj != r || known[g].bad.is_some() || known[g].batch != Some(0) || !f.handlers.is_empty() {
        return None;
    }
    let name = p.s.sid(atom.into());
    let t = p.s.types.get(*group.facts.before[1].get(r as usize)?);
    let slot = p.slot(*t.objs.first()?, name)?;
    if t.bits != 0
        || t.objs.iter().any(|&o| {
            p.slot(o, name) != Some(slot) || (o & LOCAL != 0 && !group.facts.present.contains(&1))
        })
    {
        return None;
    }
    let a = p.s.types.get(group.facts.def[1]);
    if a.bits != 0
        || a.objs.is_empty()
        || !a
            .objs
            .iter()
            .all(|&o| matches!(p.s.objs[(o & !LOCAL) as usize].kind, Kind::Array))
    {
        return None;
    }
    let targets = &group.facts.targets[2];
    let native = |s: &str| targets.len() == 1 && targets.contains(&Target::Native(s.to_owned()));
    match (op, action.op, ret.op) {
        (Op::Push, CallProp1 { obj, a0: 0, .. }, RetUndef)
            if r != 0
                && dst != 0
                && obj == dst
                && native("Array.prototype.push")
                && group.args.len() == 1
                && form(p.s.types.get(group.args[0])) == Form::Slot =>
        {
        }
        (Op::Length, GetLength { obj, dst: d }, Ret(v))
            if obj == dst
                && d == v
                && group.args.is_empty()
                && form(p.s.types.get(group.ret)) == Form::Int =>
        {
        }
        (Op::Pop, CallProp0 { obj, dst: d, .. }, Ret(v))
            if obj == dst
                && d == v
                && native("Array.prototype.pop")
                && group.args.is_empty()
                && form(p.s.types.get(group.ret)) == Form::Slot =>
        {
        }
        _ => return None,
    }
    Some(slot)
}

// A freshly constructed stack with its own empty packed array has spare
// capacity by construction. The allocation and its failure exit stay in place.
fn fresh(p: &Plan, group: &Group, i: usize, obj: u8, slot: usize) -> Option<()> {
    let f = &p.s.funcs[group.key.fn_id as usize];
    if f.cfg.at.contains_key(&i) {
        return None;
    }
    let prev = i.checked_sub(1)?;
    let Construct { dst, argc: 0, .. } = f.fa.insts[prev].op else {
        return None;
    };
    if dst != obj {
        return None;
    }
    let ctor = &p.groups[single(group, prev)?];
    let [a, b, c, d, e, last] = &p.s.funcs[ctor.key.fn_id as usize].fa.insts[..] else {
        return None;
    };
    let (
        LoadThis(this),
        GetGlobalById { dst: g, .. },
        LoadUndef(u),
        Construct {
            base,
            dst: v,
            argc: 0,
        },
        PutById {
            obj: r, val, atom, ..
        },
        RetUndef,
    ) = (a.op, b.op, c.op, d.op, e.op, last.op)
    else {
        return None;
    };
    let targets = &ctor.facts.targets[3];
    let class = ctor.key.class?;
    if r != this
        || [g, u, v].contains(&this)
        || g != base
        || g == u
        || v != val
        || targets.len() != 1
        || !matches!(targets.first()?,Target::Native(n) if n=="Array" || n=="new Array")
        || p.classes[class].fields.get(slot) != Some(&p.s.sid(atom.into()))
        || !p.packed_objects(p.s.types.get(ctor.facts.def[3]))
    {
        return None;
    }
    Some(())
}

fn path(p: &Plan, known: &[Body], group: &Group, i: usize) -> Option<(usize, String)> {
    let f = &p.s.funcs[group.key.fn_id as usize];
    let code = &f.fa.insts;
    let CallProp1 { obj, a0, dst, .. } = code[i].op else {
        return None;
    };
    let Jmp { target } = code.get(i + 1)?.op else {
        return None;
    };
    let test = *f.fa.pc_to_idx.get(&target)?;
    let (r, n, direct) = match code[test].op {
        CallProp0 { obj, dst, .. } => (obj, dst, false),
        GetLength { obj, dst } => (obj, dst, true),
        _ => return None,
    };
    let LoadZero(z) = code.get(test + 1)?.op else {
        return None;
    };
    let (a, b, target) = match code.get(test + 2)?.op {
        JLess { a, b, target } | JLessN { a, b, target } => (a, b, target),
        _ => return None,
    };
    let pop = *f.fa.pc_to_idx.get(&target)?;
    let CallProp0 {
        obj: s, dst: out, ..
    } = code[pop].op
    else {
        return None;
    };
    if test <= pop
        || pop <= i + 1
        || obj != r
        || obj != s
        || [dst, n, z].contains(&obj)
        || n == z
        || a != z
        || b != n
        || f.cfg.at.contains_key(&(pop + 1))
        || code.get(pop + 1).is_none()
    {
        return None;
    }
    let facts = &group.facts;
    let ty = |i: usize, r: u8| facts.before[i].get(r as usize).map(|&t| p.s.types.get(t));
    if ty(i, obj)?.bits != 0
        || form(ty(i, a0)?) != Form::Slot
        || form(p.s.types.get(facts.def[pop])) != Form::Slot
        || form(p.s.types.get(facts.def[test])) != Form::Int
        || facts.before[pop + 1].is_empty()
    {
        return None;
    }
    let mut convert = String::new();
    for reg in f.fa.live_after[pop].iter() {
        if reg == out {
            continue;
        }
        let (from, to) = (form(ty(i, reg)?), form(ty(pop, reg)?));
        if [dst, n, z].contains(&reg) || form(ty(test, reg)?) != to {
            return None;
        }
        if from != to {
            if (from, to) != (Form::Int, Form::Dbl) {
                return None;
            }
            convert.push_str(&format!("d{reg}=(double)i{reg};"));
        }
    }
    // Native operations spend no JS call fuel. Each transparent accessor
    // spends one unit, and either form takes one backward branch.
    let (cost, storage) = if direct {
        let native = |index: usize, name: &str| {
            let targets = &facts.targets[index];
            targets.len() == 1 && matches!(targets.first(), Some(Target::Native(n)) if n==name)
        };
        let t = ty(i, obj)?;
        if t.objs.is_empty()
            || !t
                .objs
                .iter()
                .all(|&o| matches!(p.s.objs[(o & !LOCAL) as usize].kind, Kind::Array))
            || !native(i, "Array.prototype.push")
            || !native(pop, "Array.prototype.pop")
        {
            return None;
        }
        (1, format!("&&wh_balanced(cage,s{obj})"))
    } else {
        let slot = field(p, known, single(group, i)?, Op::Push)?;
        if field(p, known, single(group, test)?, Op::Length)? != slot
            || field(p, known, single(group, pop)?, Op::Pop)? != slot
        {
            return None;
        }
        let guard = if fresh(p, group, i, obj, slot).is_some() {
            String::new()
        } else {
            format!("&&wh_balanced(cage,WH_GET(s{obj},{slot}u))")
        };
        (4, guard)
    };
    // Retain the full continuation grant and every original exit on failure.
    let reserve = cost + MAX_BATCH;
    Some((
        pop + 1,
        format!(
            "if(WH_LIKELY(fuel>{reserve}u{storage})){{fuel-={cost}u;{convert}s{out}=s{a0};goto forwarded_{pop};}}"
        ),
    ))
}

impl Forward {
    pub(super) fn find(p: &Plan, known: &[Body]) -> Self {
        let mut result = Self::default();
        for (g, group) in p.groups.iter().enumerate() {
            let f = &p.s.funcs[group.key.fn_id as usize].fa;
            if known[g].bad.is_some() || !f.has_loops || !f.handlers.is_empty() {
                continue;
            }
            for i in 0..f.insts.len() {
                if let Some((end, code)) = path(p, known, group, i) {
                    result.starts.insert((g, i), code);
                    result.ends.insert((g, end));
                }
            }
        }
        result
    }
    pub(super) fn any(&self) -> bool {
        !self.starts.is_empty()
    }
}
impl Emit<'_, '_> {
    pub(super) fn forward_label(&mut self) {
        let key = (self.g, self.idx);
        if self.tables.forward.ends.contains(&key) {
            self.line(format!("forwarded_{}:;", self.idx - 1));
        }
    }
    pub(super) fn forward(&mut self) {
        let key = (self.g, self.idx);
        if let Some(code) = self.tables.forward.starts.get(&key)
            && let CallProp1 { obj, a0, .. } = self.p.s.funcs
                [self.p.groups[self.g].key.fn_id as usize]
                .fa
                .insts[self.idx]
                .op
            && self.forms[obj as usize] == Form::Slot
            && self.forms[a0 as usize] == Form::Slot
        {
            self.b.code.push_str(code);
        }
    }
}
