//! Where objects most likely keep their properties, from how the module makes them.
//!
//! @ref LLP 0024#2414-planned-offsets — what a guess saves, and how a group makes sure of it
use super::calls;
use super::inline::{Body, call_parts};
use super::targets::Targets;
use super::{Webs, across, webs};
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, op_normal_succs, op_use_def};
use std::collections::{BTreeMap, BTreeSet};

/// The names of the properties in the order in which the objects of one place get them.
#[derive(Default)]
pub(super) struct Layouts { all: Vec<Vec<u16>> }

/// The objects that `fa` makes or, as `None`, gets as `this`, and the names that it gives them.
fn made(prep: &PreparedModule<'_>, targets: &Targets, fa: &FuncAnalysis, depth: usize) -> BTreeMap<Option<usize>, Vec<u16>> {
    let (body, w) = (Body::new(fa), webs(fa));
    let mut found: BTreeMap<Option<usize>, Vec<u16>> = BTreeMap::new();
    // What each name of such an object stands for.
    let mut of: BTreeMap<usize, Option<usize>> = BTreeMap::new();
    let add = |found: &mut BTreeMap<Option<usize>, Vec<u16>>, o: Option<usize>, name: u16| { let names = found.entry(o).or_default(); if !names.contains(&name) { names.push(name); } };
    for (i, inst) in fa.insts.iter().enumerate() {
        match inst.op {
            Op::NewObjectWithBuffer { dst, tid } => {
                let web = w.output[i][&dst];
                of.insert(web, Some(web));
                found.insert(Some(web), prep.view.obj_template(tid).unwrap_or_default().into_iter().filter_map(|(sid, _)| u16::try_from(sid).ok()).collect());
            }
            Op::NewObject { dst, .. } => { let web = w.output[i][&dst]; of.insert(web, Some(web)); }
            Op::LoadThis(dst) => { of.insert(w.output[i][&dst], None); }
            Op::Mov { dst, src } if w.defs[w.output[i][&dst]].len() == 1 => if let Some(&o) = of.get(&w.input[i][&src]) { of.insert(w.output[i][&dst], o); },
            Op::PutById { obj, atom, .. } => if let Some(&o) = of.get(&w.input[i][&obj]) { add(&mut found, o, atom); },
            Op::DefineOwn { obj, key, .. } => if let Some(&o) = of.get(&w.input[i][&obj]) && let &[d] = w.defs[w.input[i][&key]].as_slice()
                && let Some(Op::LoadStr { sid, .. }) = fa.insts.get(d).map(|d| d.op) && let Ok(name) = u16::try_from(sid) { add(&mut found, o, name); },
            op => {
                let Some((callee, Some(this), ..)) = call_parts(op).filter(|_| depth < 4) else { continue };
                let Some(&o) = of.get(&w.input[i][&this]) else { continue };
                let f = match op { Op::CallProp0 { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. } => targets.method(prep, atom), Op::GetById { .. } => None, _ => callee.and_then(|r| targets.of(prep, &body, &w, w.input[i][&r], 0).likely()) };
                if let Some(names) = f.filter(|&f| f != fa.fn_id).and_then(|f| prep.analyses[f as usize].as_ref()).and_then(|f| made(prep, targets, f, depth + 1).remove(&None)) { for name in names { add(&mut found, o, name); } }
            }
        }
    }
    found.retain(|_, names| !names.is_empty());
    found
}

impl Layouts {
    pub(super) fn new(prep: &PreparedModule<'_>, targets: &Targets) -> Self {
        let mut l = Self::default();
        for fa in prep.analyses.iter().flatten() {
            for (o, names) in made(prep, targets, fa, 0) {
                if o.is_none() && !targets.is_constructor(fa) { continue; }
                l.all.push(names);
            }
        }
        l
    }
    /// The layouts with most of `names`, with the place of each.
    fn best(&self, names: &[u16]) -> Vec<Vec<Option<usize>>> {
        let mut best: Vec<Vec<Option<usize>>> = Vec::new();
        let mut most = 1;
        for all in &self.all {
            let at: Vec<Option<usize>> = names.iter().map(|n| all.iter().position(|m| m == n)).collect();
            let count = at.iter().flatten().count();
            if count > most { best.clear(); most = count; }
            if count == most { best.push(at); }
        }
        best
    }
    /// The place of each of `names` when all best layouts match every field identically and no other layout conflicts.
    pub(super) fn plan(&self, names: &[u16]) -> Option<Vec<(u16, Option<usize>)>> {
        if names.len() < 3 { return None; }
        let best = self.best(names);
        let first = best.first()?;
        if first.iter().any(Option::is_none) || !best.iter().all(|at| at == first) { return None; }
        let conflict = self.all.iter().any(|all| {
            let (mut hits, mut diff) = (0usize, false);
            for (&n, &want) in names.iter().zip(first) {
                if let Some(pos) = all.iter().position(|&m| m == n) {
                    hits += 1;
                    if Some(pos) != want { diff = true; }
                }
            }
            hits >= 2 && diff
        });
        if conflict { return None; }
        Some(names.iter().copied().zip(first.iter().map(|&at| at.filter(|&at| at < 255))).collect())
    }
}

/// Named fields read or written through one object, and the functions behind its methods and getters that have a copy
/// here. They share one shape check until a call. `at` is where each most likely is in the object, or 0.
pub(super) struct Group { pub web: usize, pub fields: BTreeMap<(u16, Part), usize>, pub at: Vec<usize> }
impl Group {
    /// The names of what is most likely an own property.
    pub(super) fn names(&self) -> Vec<u16> { self.fields.keys().filter(|(_, part)| matches!(part, Part::Read | Part::Store)).map(|&(atom, _)| atom).collect::<BTreeSet<_>>().into_iter().collect() }
    pub(super) fn plan(&mut self, layouts: &Layouts) {
        let names = self.names();
        let places: BTreeMap<u16, usize> = layouts.plan(&names).into_iter().flatten().filter_map(|(name, at)| Some((name, at?))).collect();
        for (&(name, part), &k) in &self.fields { if let (Some(slot), Part::Read | Part::Store) = (places.get(&name), part) { self.at[k] = 16 + 4 * slot; } }
    }
    pub(super) fn is_planned(&self) -> bool { self.at.iter().any(|&at| at != 0) }
    pub(super) fn all_planned(&self) -> bool { self.at.iter().all(|&at| at != 0) }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Part { Read, Store, Method(u32), Getter(u32) }
/// How `ln_learn` reads such a field.
pub(super) fn field((atom, part): (u16, Part)) -> u64 {
    u64::from(atom) | match part { Part::Read => 0, Part::Store => 1 << 31, Part::Method(f) => (u64::from(f) + 1) << 32, Part::Getter(f) => (u64::from(f) + 1) << 32 | 1 << 63 }
}

/// The runtime keeps the length of an array outside its properties.
pub(super) fn is_length(prep: &PreparedModule<'_>, atom: u16) -> bool { calls::named(prep, atom) == Some(b"length") }

/// The group behind each name that holds a grouped object.
pub(super) fn groups(prep: &PreparedModule<'_>, body: &Body, webs: &Webs, runs: &BTreeMap<usize, Run>) -> (Vec<Group>, Vec<Option<usize>>) {
    let fa = &body.fa;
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
    let mut fields: BTreeMap<usize, BTreeMap<(u16, Part), usize>> = BTreeMap::new();
    let in_run: BTreeSet<usize> = runs.values().flat_map(|run| run.puts.iter().copied()).collect();
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, inst) in fa.insts.iter().enumerate().filter(|(i, _)| !in_run.contains(i)) {
        let (obj, key) = match inst.op {
            Op::GetById { obj, atom, .. } if !calls::is_builtin(prep, atom) && !body.cold.contains(&i) => (obj, (atom, Part::Read)),
            Op::PutById { obj, atom, .. } if !is_length(prep, atom) => (obj, (atom, Part::Store)),
            Op::JNullish { cond, .. } if let Some(part) = body.part(i) => (cond, part),
            _ => continue,
        };
        let web = root[webs.input[i][&obj]];
        *uses.entry(web).or_default() += 1;
        let of = fields.entry(web).or_default();
        let next = of.len();
        of.entry(key).or_insert(next);
    }
    let groups: Vec<Group> = fields.into_iter().filter(|(web, of)| uses[web] > 1 || of.keys().any(|(_, part)| !matches!(part, Part::Read | Part::Store))).map(|(web, fields)| Group { web, at: vec![0; fields.len()], fields }).collect();
    let of = root.iter().map(|root| groups.iter().position(|g| g.web == *root)).collect();
    (groups, of)
}

/// Stores that build one object: the instructions from a first `PutById` to the last one, with nothing
/// between them that can leave the generated code.
pub(super) struct Run { pub puts: Vec<usize>, pub web: usize }

pub(super) fn runs(fa: &FuncAnalysis, webs: &Webs) -> BTreeMap<usize, Run> {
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

/// What is known before an instruction of the object of a group: that its view is right for the shape, or only for the
/// planned fields, and that it needs no write barrier. A call can change that. `Seen` stays: the view was right before.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fact { View, Plan, Kept, Seen, May }
pub(super) type Facts = BTreeSet<(usize, Fact)>;

#[allow(clippy::too_many_arguments)]
pub(super) fn facts(leaves: &[bool], body: &Body, webs: &Webs, groups: &[Group], group: &[Option<usize>], in_run: &BTreeSet<usize>, alone: &BTreeSet<usize>, plain: &BTreeSet<usize>) -> (Vec<Facts>, Vec<Facts>, Vec<Vec<usize>>, BTreeSet<usize>) {
    let (fa, n) = (&body.fa, body.fa.insts.len());
    let live: Vec<BTreeSet<usize>> = (0..n).map(|i| across(fa, webs, i).into_iter().filter_map(|w| group[w]).collect()).collect();
    let mut before: Vec<Option<Facts>> = vec![None; n];
    let mut after = vec![Facts::new(); n];
    before[0] = Some(Facts::new());
    for h in &fa.handlers { before[fa.pc_to_idx[&(h.handler_pc as usize)]] = Some(Facts::new()); }
    let mut todo: BTreeSet<usize> = (0..n).filter(|&i| before[i].is_some()).collect();
    while let Some(i) = todo.pop_first() {
        let mut known = before[i].clone().unwrap_or_default();
        let op = fa.insts[i].op;
        let mut found = |obj: u8, key: (u16, Part)| {
            let Some(g) = group[webs.input[i][&obj]] else { return };
            let planned = groups[g].fields.get(&key).is_some_and(|&k| groups[g].at[k] != 0);
            known.insert((g, if planned { Fact::Plan } else { Fact::View }));
            if groups[g].is_planned() { known.extend([(g, Fact::Plan), (g, Fact::Seen)]); }
            if key.1 == Part::Store && !plain.contains(&i) { known.insert((g, Fact::Kept)); }
        };
        match op {
            Op::GetById { obj, atom, .. } if !in_run.contains(&i) && !alone.contains(&i) => found(obj, (atom, Part::Read)),
            Op::JNullish { cond, .. } if let Some(part) = body.part(i) => found(cond, part),
            Op::PutById { obj, atom, .. } if !in_run.contains(&i) => found(obj, (atom, Part::Store)),
            _ if leaves[i] => known.retain(|(_, fact)| *fact == Fact::Seen),
            _ => {}
        }
        known.retain(|(g, _)| live[i].contains(g) && !webs.output[i].values().any(|&w| group[w] == Some(*g)));
        after[i].clone_from(&known);
        for s in op_normal_succs(op, i, n, &fa.pc_to_idx).into_iter().flatten() {
            let new = before[s].as_ref().map_or_else(|| known.clone(), |old| old & &known);
            if before[s].as_ref() != Some(&new) { before[s] = Some(new); todo.insert(s); }
        }
    }
    let mut before: Vec<Facts> = before.into_iter().map(Option::unwrap_or_default).collect();
    let mut reset = vec![Vec::new(); n];
    let mut used = BTreeSet::new();
    if fa.handlers.is_empty() {
        let mut may = vec![BTreeSet::<usize>::new(); n];
        let mut work: BTreeSet<usize> = (0..n).collect();
        while let Some(i) = work.pop_first() {
            let mut s = may[i].clone();
            let op = fa.insts[i].op;
            let acc = match op {
                Op::GetById { obj, .. } if !in_run.contains(&i) && !alone.contains(&i) => group[webs.input[i][&obj]],
                Op::PutById { obj, .. } if !in_run.contains(&i) => group[webs.input[i][&obj]],
                Op::JNullish { cond, .. } if body.part(i).is_some() => group[webs.input[i][&cond]],
                _ => None,
            };
            if let Some(g) = acc.filter(|&g| groups[g].all_planned()) { s.insert(g); }
            let always_leaves = leaves[i] && matches!(op, Op::Call { .. } | Op::Call0 { .. } | Op::Call1 { .. } | Op::Call2 { .. } | Op::Call3 { .. }
                | Op::CallThis0 { .. } | Op::CallThis1 { .. } | Op::CallThis2 { .. } | Op::CallProp0 { .. } | Op::CallProp1 { .. } | Op::CallProp2 { .. }
                | Op::Construct { .. } | Op::IterOpen { .. } | Op::IterClose { .. } | Op::DeleteById { .. } | Op::DeleteByVal { .. }
                | Op::PutGlobalById { .. } | Op::NewObjectWithProto { .. } | Op::ThrowError { .. });
            if always_leaves { s.retain(|&g| after[i].contains(&(g, Fact::Plan))); }
            s.retain(|&g| live[i].contains(&g) && !webs.output[i].values().any(|&w| group[w] == Some(g)));
            for t in op_normal_succs(op, i, n, &fa.pc_to_idx).into_iter().flatten() {
                if !s.is_subset(&may[t]) { may[t].extend(&s); work.insert(t); }
            }
        }
        for i in 0..n {
            for &g in &may[i] {
                if !before[i].contains(&(g, Fact::Plan)) { before[i].insert((g, Fact::May)); used.insert(g); }
            }
        }
        for i in 0..n {
            for &g in &used {
                let redef = webs.output[i].values().any(|&w| group[w] == Some(g));
                if redef { reset[i].push(g); }
                else if leaves[i] && (may[i].contains(&g) || before[i].contains(&(g, Fact::Plan))) && live[i].contains(&g) && !after[i].contains(&(g, Fact::Plan)) {
                    after[i].insert((g, Fact::May));
                }
            }
        }
    }
    (before, after, reset, used)
}

/// Keys arrays from `for (k in o)` (`CallBuiltin(568)`) or `Object.keys(o)` that never escape,
/// those with a single `GetByVal` read (for flat-slot lookup), direct key webs from that read, and all key webs.
pub(super) struct ForInKeys {
    pub arrays: BTreeSet<usize>,
    pub flat: BTreeSet<usize>,
    pub direct: BTreeMap<usize, usize>,
    pub keys: BTreeMap<usize, usize>,
}

pub(super) fn for_in_keys(prep: &PreparedModule<'_>, fa: &FuncAnalysis, webs: &Webs) -> ForInKeys {
    let mut arrays = BTreeSet::new();
    let mut flat = BTreeSet::new();
    for (w, defs) in webs.defs.iter().enumerate() {
        let &[d] = defs.as_slice() else { continue };
        let is_keys = match fa.insts.get(d).map(|i| i.op) {
            Some(Op::CallBuiltin { bid: 568, .. }) => true,
            Some(Op::CallProp1 { atom, .. }) => calls::named(prep, atom) == Some(b"keys"),
            _ => false,
        };
        if !is_keys { continue; }
        let mut reads = 0usize;
        let plain = fa.insts.iter().zip(&webs.input).all(|(inst, inp)| {
            let uses = op_use_def(inst.op, fa.meta.num_regs).0;
            if !uses.iter().any(|r| inp.get(&r) == Some(&w)) { return true; }
            if matches!(inst.op, Op::GetLength { obj, .. } if inp.get(&obj) == Some(&w)) { return true; }
            if matches!(inst.op, Op::GetByVal { obj, key, .. } if inp.get(&obj) == Some(&w) && inp.get(&key) != Some(&w)) { reads += 1; return true; }
            false
        });
        if plain {
            arrays.insert(w);
            if reads == 1 { flat.insert(w); }
        }
    }
    let mut keys = BTreeMap::new();
    if arrays.is_empty() { return ForInKeys { arrays, flat, direct: BTreeMap::new(), keys }; }
    for (w, defs) in webs.defs.iter().enumerate() {
        if defs.is_empty() { continue; }
        let mut src = None;
        let ok = defs.iter().all(|&d| match fa.insts.get(d).map(|i| i.op) {
            Some(Op::GetByVal { obj, .. }) => {
                let a = webs.input[d][&obj];
                arrays.contains(&a) && *src.get_or_insert(a) == a
            }
            _ => false,
        });
        if ok && let Some(a) = src { keys.insert(w, a); }
    }
    let direct: BTreeMap<usize, usize> = keys.iter().filter(|&(_, a)| flat.contains(a)).map(|(&w, &a)| (w, a)).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (w, defs) in webs.defs.iter().enumerate() {
            if keys.contains_key(&w) || defs.is_empty() { continue; }
            let mut src = None;
            let ok = defs.iter().all(|&d| match fa.insts.get(d).map(|i| i.op) {
                Some(Op::Mov { src: r, .. }) => keys.get(&webs.input[d][&r]).is_some_and(|&a| *src.get_or_insert(a) == a),
                _ => false,
            });
            if ok && let Some(a) = src { keys.insert(w, a); changed = true; }
        }
    }
    ForInKeys { arrays, flat, direct, keys }
}
