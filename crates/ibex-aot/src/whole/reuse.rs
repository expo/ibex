//! Reuse a repeated zero-argument method result along a single-entry path.
//! @ref LLP 0024#33-static-whole-program-aot — keep the charge at the repeated call.
use super::emit::{Body, Emit, Form, form};
use super::plan::{Missing, Plan, Target};
use super::solve::Func;
use crate::analyze::{DecodedOp::*, op_use_def};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Reuse {
    sources: BTreeSet<(usize, usize)>,
    reads: BTreeMap<(usize, usize), usize>,
}

fn dependencies(p: &Plan, known: &[Body], g: usize, i: usize) -> Option<BTreeSet<u32>> {
    let group = &p.groups[g];
    let calls = &group.facts.targets[i];
    if calls.is_empty() || group.facts.throws[i] == Missing::Class || form(p.s.types.get(group.facts.def[i])) != Form::Slot {
        return None;
    }
    let mut names = BTreeSet::new();
    for target in calls {
        let &Target::Group(c) = target else {
            return None;
        };
        let callee = &p.groups[c];
        let f = &p.s.funcs[callee.key.fn_id as usize].fa;
        if known[c].fails
            || known[c].bad.is_some()
            || known[c].batch != Some(0)
            || !callee.args.is_empty()
            || f.has_loops
            || form(p.s.types.get(callee.ret)) != Form::Slot
        {
            return None;
        }
        for inst in &f.insts {
            match inst.op {
                GetById { atom, .. } | GetGlobalById { atom, .. } => {
                    let n = p.s.sid(atom.into());
                    if p.s.name(n) == "length" || p.s.name(n).parse::<u32>().is_ok() {
                        return None;
                    }
                    names.insert(n);
                }
                LoadThis(_)
                | Ret(_)
                | Mov { .. }
                | LoadZero(_)
                | LoadI8 { .. }
                | Eq { .. }
                | StrictEq { .. }
                | JFalse { .. }
                | JTrue { .. }
                | Jmp { .. } => (),
                _ => return None,
            }
        }
    }
    Some(names)
}

// Include writes through aliases and every possible dispatch arm. Only
// non-indexed properties were read, so array element operations are safe.
fn preserves(
    p: &Plan,
    g: usize,
    i: usize,
    names: &BTreeSet<u32>,
    seen: &mut BTreeSet<usize>,
) -> bool {
    // Stop conservatively on large call graphs, including long chains.
    if seen.len() > 128 {
        return false;
    }
    let group = &p.groups[g];
    match p.s.funcs[group.key.fn_id as usize].fa.insts[i].op {
        PutById { atom, .. } | PutGlobalById { atom, .. }
            if names.contains(&p.s.sid(atom.into())) =>
        {
            return false;
        }
        PutByVal { .. } | PutByIdx { .. } | Construct { .. } | StoreCell { .. } => return false,
        _ => (),
    }
    group.facts.targets[i].iter().all(|t| match t {
        Target::Group(child) if seen.insert(*child) => {
            let code = &p.s.funcs[p.groups[*child].key.fn_id as usize].fa.insts;
            (0..code.len()).all(|j| preserves(p, *child, j, names, seen))
        }
        Target::Group(_) => true,
        Target::Native(n) => matches!(n.as_str(), "Array.prototype.push" | "Array.prototype.pop"),
        Target::Unknown => false,
    })
}

impl Reuse {
    pub(super) fn find(p: &Plan, known: &[Body]) -> Self {
        let mut out = Self::default();
        for (g, group) in p.groups.iter().enumerate() {
            if known[g].bad.is_some() {
                continue;
            }
            let f = &p.s.funcs[group.key.fn_id as usize];
            if !f.fa.handlers.is_empty() {
                continue;
            }
            let blocks = &f.cfg.blocks;
            let mut preds = vec![vec![]; blocks.len()];
            for (b, block) in blocks.iter().enumerate() {
                for &next in &block.succs {
                    preds[next].push(b);
                }
            }
            for (b, block) in blocks.iter().enumerate() {
                for i in block.start..block.end {
                    let CallProp0 { obj, atom, .. } = f.fa.insts[i].op else {
                        continue;
                    };
                    if group.facts.before[i].is_empty() {
                        continue;
                    }
                    let (mut current, mut j) = (b, i);
                    let mut path = vec![];
                    // Search only a short straight line, never across a join or backedge.
                    while path.len() < 32 {
                        if j == blocks[current].start {
                            let [prev] = preds[current][..] else { break };
                            if prev >= current {
                                break;
                            }
                            current = prev;
                            j = blocks[current].end;
                        }
                        j -= 1;
                        let op = f.fa.insts[j].op;
                        if op_use_def(op, f.fa.meta.num_regs).1.contains(obj) {
                            break;
                        }
                        if let CallProp0 {
                            obj: r, atom: a, ..
                        } = op
                            && r == obj
                            && a == atom
                        {
                            if group.facts.targets[i] != group.facts.targets[j]
                                || group.facts.before[j].is_empty()
                                || form(p.s.types.get(group.facts.def[j])) != Form::Slot
                            {
                                break;
                            }
                            let Some(mut names) = dependencies(p, known, g, i) else {
                                break;
                            };
                            names.insert(p.s.sid(atom.into()));
                            let mut seen = BTreeSet::new();
                            if path.iter().all(|&k| preserves(p, g, k, &names, &mut seen)) {
                                out.sources.insert((g, j));
                                out.reads.insert((g, i), j);
                            }
                            break;
                        }
                        path.push(j);
                    }
                }
            }
        }
        out
    }

    pub(super) fn any(&self) -> bool {
        !self.reads.is_empty()
    }
    pub(super) fn head(&self, g: usize) -> String {
        self.sources
            .range((g, 0)..=(g, usize::MAX))
            .map(|(_, i)| format!("uint32_t saved_{i};"))
            .collect()
    }
}

impl Emit<'_, '_> {
    pub(super) fn call_zero(&mut self, f: &Func, obj: u8, dst: u8) -> Result<(), String> {
        let key = (self.g, self.idx);
        if let Some(&j) = self.tables.reuse.reads.get(&key) {
            if self.b.batch.is_none() {
                self.check("fuel<=1u&&!wh_refuel(&fuel,1u)");
            }
            self.line("fuel--;");
            self.set(dst, Form::Slot, &format!("saved_{j}"));
        } else {
            self.receiver(obj)?;
            self.call(f, Some(obj), None, &[], dst)?;
        }
        if self.tables.reuse.sources.contains(&key) {
            self.line(format!("saved_{}=s{dst};", self.idx));
        }
        Ok(())
    }
}
