//! Closed-world predictions for method regions: the slot each field name takes in instances of
//! the module's constructors, and the value of top-level integer constants. AOT sees the whole
//! program, so these are known at compile time. They are only predictions: a region validates
//! each one once at entry and takes the ordinary path when the running program disagrees.
//!
//! @ref LLP 0024#11-typed-tier-2026-12-12 — predicted slots and constants, checked at entry

use crate::analyze::{DecodedOp, FuncAnalysis};
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn name<'a>(view: &ModuleView<'a>, sid: u32) -> Option<&'a [u8]> {
    view.string_entry(sid).filter(|se| !se.is_two_byte).map(|se| se.raw)
}

/// The fields a constructor assigns through `this`, in first-assignment order, with the string id
/// of each name.
fn ctor_fields<'a>(view: &ModuleView<'a>, fa: &FuncAnalysis) -> Vec<(&'a [u8], u16)> {
    let mut this = [false; 256];
    let mut order: Vec<(&[u8], u16)> = Vec::new();
    for inst in &fa.insts {
        match inst.op {
            DecodedOp::LoadThis(d) => this[d as usize] = true,
            DecodedOp::Mov { dst, src } => this[dst as usize] = this[src as usize],
            DecodedOp::PutById { obj, atom, .. } if this[obj as usize] => {
                if let Some(n) = name(view, u32::from(atom))
                    && !order.iter().any(|f| f.0 == n)
                {
                    order.push((n, atom));
                }
            }
            op => {
                for r in crate::analyze::op_use_def(op, fa.meta.num_regs).1.iter() {
                    this[r as usize] = false;
                }
            }
        }
    }
    order
}

/// The method a constructor hands all its work to: `this.m.apply(this, arguments)` and nothing else.
pub(crate) fn forwards_to(view: &ModuleView<'_>, fa: &FuncAnalysis) -> Option<u16> {
    use DecodedOp::*;
    let ops: Vec<_> = fa.insts.iter().map(|i| i.op).collect();
    let [NewRestArray { dst: rest, start: 0 }, LoadThis(this), Mov { dst: tmp, src }, CallBuiltin { dst: args, bid: 502, base, argc: 1 }, GetById { dst: m, obj: o, atom, .. }, GetById { dst: apply, obj: f, atom: ap, .. }, CallThis2 { callee, this_r, a0, a1, .. }, RetUndef] = ops[..]
    else {
        return None;
    };
    (src == rest && base == tmp && o == this && f == m && name(view, u32::from(ap)) == Some(b"apply") && (callee, this_r, a0, a1) == (apply, m, this, args) && this != args)
        .then_some(atom)
}

/// A constructor the top-level script gives prototype methods: `C.prototype.m = function ...` or
/// `C.prototype = { m: function ... }`, where `C` is a global or a property path from one.
pub(crate) struct Class<'a> {
    /// String ids of the global that holds the constructor, then of the properties leading to it.
    pub path: Vec<u16>,
    /// String id of `prototype`, as the script spelled it for this class.
    pub proto_sid: u16,
    pub ctor: u32,
    /// The function that fills a new instance: `ctor`, or the method it forwards to.
    pub init: u32,
    /// The class whose instance the prototype was made from.
    pub parent: Option<usize>,
    /// Found through an object literal or a nested path.
    pub literal: bool,
    /// Instance fields: the constructor's in slot order, then the ones added later.
    pub fields: Vec<(&'a [u8], u16)>,
    /// How many of `fields` the constructor assigns.
    pub base: usize,
    /// Fields with a data value on the prototype, as in `C.prototype.f = null`.
    pub defaults: BTreeSet<&'a [u8]>,
    /// Method name -> (string id, function).
    pub methods: BTreeMap<&'a [u8], (u16, u32)>,
}

fn is_const(op: DecodedOp, reg: u8) -> bool {
    matches!(op, DecodedOp::LoadNull(d) | DecodedOp::LoadUndef(d) | DecodedOp::LoadZero(d) | DecodedOp::LoadTrue(d)
        | DecodedOp::LoadFalse(d) | DecodedOp::LoadI8 { dst: d, .. } | DecodedOp::LoadI32 { dst: d, .. } if d == reg)
}

/// What the top-level script holds in a register while it installs classes: a property path
/// from the global object (empty for the global object itself), a string, a fresh closure or a
/// constant.
#[derive(Clone, PartialEq)]
enum Held {
    Path(Vec<u16>),
    Str(u16),
    Fn(u32),
    Const,
    /// Object literal, as an index into the table of their members. A call that gets a literal
    /// counts as returning it, as `extend(new Base(), { ... })` does.
    Lit(usize),
    /// New instance of the constructor at this path.
    Inst(Vec<u16>),
}

/// Keep only the classes not found through a literal or a nested path, with parents renumbered.
pub(crate) fn drop_literal(classes: &mut Vec<Class<'_>>) {
    let parents: Vec<Option<Vec<u16>>> = classes.iter().filter(|c| !c.literal).map(|c| c.parent.map(|p| classes[p].path.clone())).collect();
    classes.retain(|c| !c.literal);
    for (k, p) in parents.into_iter().enumerate() {
        classes[k].parent = p.and_then(|p| classes.iter().position(|c| c.path == p));
    }
}

/// The class that defines method `n` for instances of `c`, on the way up from `c`.
pub(crate) fn defines(classes: &[Class<'_>], c: usize, n: &[u8]) -> Option<usize> {
    let mut at = c;
    for _ in 0..8 {
        if classes[at].methods.contains_key(n) {
            return Some(at);
        }
        at = classes[at].parent?;
    }
    None
}

/// The closure `f` returns when making it is all it does.
fn returned_closure(all: &[Option<FuncAnalysis>], f: u32) -> Option<u32> {
    let fa = all.get(f as usize)?.as_ref()?;
    match (fa.insts.first()?.op, fa.insts.get(1)?.op) {
        (DecodedOp::NewClosure { dst, fn_id, nuv: 0 }, DecodedOp::Ret(r)) if r == dst => Some(u32::from(fn_id)),
        _ => None,
    }
}

pub(crate) fn classes<'a>(view: &ModuleView<'a>, all: &[Option<FuncAnalysis>]) -> Vec<Class<'a>> {
    let mut out: Vec<Class<'a>> = Vec::new();
    let Some(Some(script)) = all.get(view.header.entry_func as usize) else {
        return out;
    };
    // Property path -> function stored there, None when assigned more than once.
    let mut nested: BTreeMap<Vec<u16>, Option<u32>> = BTreeMap::new();
    // Members of the object literals by slot, and the paths that hold one.
    let mut lits: Vec<Vec<(u16, Option<Held>)>> = Vec::new();
    let mut lit_at: BTreeMap<Vec<u16>, usize> = BTreeMap::new();
    // Literal -> constructor of the object a call mixed it into, and class -> its parent's.
    let mut mixed: BTreeMap<usize, Vec<u16>> = BTreeMap::new();
    let mut parents: BTreeMap<Vec<u16>, Vec<u16>> = BTreeMap::new();
    // (class path, member, method or None for a data default), in script order. Large scripts
    // reach globals through `LoadGlobal` and keyed access, so both forms count.
    let mut members: Vec<(Vec<u16>, u16, Option<u32>, bool)> = Vec::new();
    let mut held: Vec<Option<Held>> = vec![None; 256];
    for inst in &script.insts {
        if script.label_pcs.contains(&inst.pc) {
            held.fill(None);
        }
        let h = |r: u8| held[r as usize].clone();
        let path = |r: u8, n: u16| match h(r) {
            Some(Held::Path(mut p)) if p.len() < 6 => {
                p.push(n);
                Some(Held::Path(p))
            }
            _ => None,
        };
        let key = |r: u8| match h(r) {
            Some(Held::Str(s)) => Some(s),
            _ => None,
        };
        let mut store = |obj: u8, n: u16, val: u8| {
            let Some(Held::Path(p)) = h(obj) else { return };
            let v = h(val);
            if p.len() >= 2 && name(view, u32::from(p[p.len() - 1])) == Some(b"prototype") {
                match v {
                    Some(Held::Fn(f)) => members.push((p.clone(), n, Some(f), false)),
                    Some(Held::Const) => members.push((p.clone(), n, None, false)),
                    _ => {}
                }
                return;
            }
            let mut at = p.clone();
            at.push(n);
            match v {
                Some(Held::Fn(f)) => {
                    let e = nested.entry(at).or_insert(Some(f));
                    if *e != Some(f) {
                        *e = None;
                    }
                }
                Some(Held::Lit(l)) if !p.is_empty() && name(view, u32::from(n)) == Some(b"prototype") => {
                    if let Some(base) = mixed.get(&l) {
                        parents.insert(p.clone(), base.clone());
                    }
                    for (sid, m) in &lits[l] {
                        match m {
                            Some(Held::Fn(f)) => members.push((at.clone(), *sid, Some(*f), true)),
                            Some(Held::Const) => members.push((at.clone(), *sid, None, true)),
                            _ => {}
                        }
                    }
                }
                Some(Held::Lit(l)) => drop(lit_at.insert(at, l)),
                Some(Held::Inst(base)) if name(view, u32::from(n)) == Some(b"prototype") => drop(parents.insert(p, base)),
                _ => {}
            }
        };
        // What a call returns: the closure its callee makes, or a literal it was given.
        let called = |nested: &BTreeMap<Vec<u16>, Option<u32>>, lit_at: &BTreeMap<Vec<u16>, usize>, lits: &[Vec<(u16, Option<Held>)>], callee: Option<Held>, args: &[u8]| {
            let f = match callee {
                Some(Held::Fn(f)) => Some(f),
                Some(Held::Path(p)) => nested.get(&p).copied().flatten().or_else(|| {
                    let (&n, at) = p.split_last()?;
                    match lits[*lit_at.get(at)?].iter().find(|m| m.0 == n)?.1 {
                        Some(Held::Fn(f)) => Some(f),
                        _ => None,
                    }
                }),
                _ => None,
            };
            f.and_then(|f| returned_closure(all, f)).map(Held::Fn)
                .or_else(|| args.iter().find_map(|&r| h(r).filter(|v| matches!(v, Held::Lit(_)))))
        };
        let value = match inst.op {
            DecodedOp::LoadGlobal(_) => Some(Held::Path(Vec::new())),
            DecodedOp::GetGlobalById { atom, .. } => Some(Held::Path(vec![atom])),
            DecodedOp::GetById { obj, atom, .. } => path(obj, atom),
            DecodedOp::GetByVal { obj, key: k, .. } => key(k).and_then(|s| path(obj, s)),
            DecodedOp::LoadStr { sid, .. } => u16::try_from(sid).ok().map(Held::Str),
            DecodedOp::NewClosure { fn_id, .. } => Some(Held::Fn(u32::from(fn_id))),
            DecodedOp::Mov { src, .. } => h(src),
            DecodedOp::PutById { obj, val, atom, .. } => {
                store(obj, atom, val);
                None
            }
            DecodedOp::PutGlobalById { val, atom, .. } => {
                match h(val) {
                    Some(Held::Lit(l)) => drop(lit_at.insert(vec![atom], l)),
                    Some(Held::Fn(f)) => drop(nested.entry(vec![atom]).and_modify(|e| *e = e.filter(|x| *x == f)).or_insert(Some(f))),
                    _ => {}
                }
                None
            }
            DecodedOp::NewObjectWithBuffer { tid, .. } => view.obj_template(tid).map(|t| {
                lits.push(t.into_iter().map(|(sid, _)| (u16::try_from(sid).unwrap_or(u16::MAX), Some(Held::Const))).collect());
                Held::Lit(lits.len() - 1)
            }),
            DecodedOp::PutOwnBySlot { obj, slot, val } => {
                let v = h(val);
                if let Some(Held::Lit(l)) = h(obj)
                    && let Some(m) = lits[l].get_mut(usize::from(slot))
                {
                    m.1 = v;
                }
                None
            }
            DecodedOp::Construct { base, .. } => match h(base) {
                Some(Held::Path(p)) => Some(Held::Inst(p)),
                _ => None,
            },
            DecodedOp::CallThis0 { callee, .. } => called(&nested, &lit_at, &lits, h(callee), &[]),
            DecodedOp::Call { base, argc, .. } => called(&nested, &lit_at, &lits, h(base), &(0..argc).map(|k| base + 2 + k).collect::<Vec<_>>()),
            DecodedOp::Call0 { callee, .. } => called(&nested, &lit_at, &lits, h(callee), &[]),
            DecodedOp::Call1 { callee, a0, .. } => called(&nested, &lit_at, &lits, h(callee), &[a0]),
            DecodedOp::Call2 { callee, a0, a1, .. } => called(&nested, &lit_at, &lits, h(callee), &[a0, a1]),
            DecodedOp::Call3 { callee, a0, a1, a2, .. } => called(&nested, &lit_at, &lits, h(callee), &[a0, a1, a2]),
            DecodedOp::CallProp0 { obj, atom, .. } => called(&nested, &lit_at, &lits, path(obj, atom), &[]),
            DecodedOp::CallProp1 { obj, atom, a0, .. } => called(&nested, &lit_at, &lits, path(obj, atom), &[a0]),
            DecodedOp::CallProp2 { obj, atom, a0, a1, .. } => called(&nested, &lit_at, &lits, path(obj, atom), &[a0, a1]),
            DecodedOp::CallThis1 { callee, a0, .. } => called(&nested, &lit_at, &lits, h(callee), &[a0]),
            DecodedOp::CallThis2 { callee, a0, a1, .. } => called(&nested, &lit_at, &lits, h(callee), &[a0, a1]),
            DecodedOp::PutByVal { obj, key: k, val } => {
                if let Some(n) = key(k) {
                    store(obj, n, val);
                }
                None
            }
            op if is_const(op, crate::analyze::op_use_def(op, script.meta.num_regs).1.iter().next().unwrap_or(0)) => Some(Held::Const),
            _ => None,
        };
        let (uses, defs) = crate::analyze::op_use_def(inst.op, script.meta.num_regs);
        if let Some(Held::Lit(l)) = value
            && let Some(base) = uses.iter().find_map(|r| match h(r) {
                Some(Held::Inst(p)) => Some(p),
                _ => None,
            })
        {
            mixed.insert(l, base);
        }
        for r in defs.iter() {
            held[r as usize] = value.clone();
        }
    }
    let mut defaults = Vec::new();
    for (mut path, atom, method, literal) in members {
        let proto_sid = path.pop().unwrap();
        let Some(field) = name(view, u32::from(atom)) else { continue };
        let k = match out.iter().position(|c| c.path == path) {
            Some(k) => k,
            None => {
                let ctor = match path[..] {
                    [g] => {
                        let cn = name(view, u32::from(g));
                        let mut hits = all.iter().flatten().filter(|fa| cn.is_some() && name(view, fa.meta.name_str) == cn);
                        match (hits.next(), hits.next()) {
                            (Some(fa), None) => fa.fn_id,
                            _ => match nested.get(&path) {
                                Some(&Some(f)) => f,
                                _ => continue,
                            },
                        }
                    }
                    _ => match nested.get(&path) {
                        Some(&Some(f)) => f,
                        _ => continue,
                    },
                };
                let literal = literal || path.len() > 2;
                out.push(Class { path, proto_sid, ctor, init: ctor, parent: None, literal, fields: Vec::new(), base: 0, defaults: BTreeSet::new(), methods: BTreeMap::new() });
                out.len() - 1
            }
        };
        match method {
            Some(f) => drop(out[k].methods.insert(field, (atom, f))),
            None => {
                if !defaults.contains(&(k, atom)) {
                    defaults.push((k, atom));
                }
            }
        }
    }
    for k in 0..out.len() {
        out[k].parent = parents.get(&out[k].path).and_then(|p| out.iter().position(|c| c.path == *p)).filter(|&p| p != k);
    }
    for c in &mut out {
        let Some(Some(fa)) = all.get(c.ctor as usize) else { continue };
        if let Some(m) = forwards_to(view, fa).and_then(|m| name(view, u32::from(m))).and_then(|m| c.methods.get(m)) {
            c.init = m.1;
        }
        if let Some(Some(fa)) = all.get(c.init as usize) {
            c.fields = ctor_fields(view, fa);
            c.base = c.fields.len();
        }
    }
    // A default that the constructor always covers is never read.
    for (k, atom) in defaults {
        if let Some(n) = name(view, u32::from(atom))
            && !out[k].fields.iter().any(|f| f.0 == n)
        {
            out[k].defaults.insert(n);
            out[k].fields.push((n, atom));
        }
    }
    // Fields a method adds to its own instance after construction.
    for c in &mut out {
        for &(_, id) in c.methods.values() {
            let Some(Some(fa)) = all.get(id as usize) else { continue };
            for (n, sid) in ctor_fields(view, fa) {
                if !c.fields.iter().any(|f| f.0 == n) {
                    c.fields.push((n, sid));
                }
            }
        }
    }
    out
}

/// The global or property name `reg` was loaded from just before `insts[idx]`.
pub(crate) fn callee_name<'a>(view: &ModuleView<'a>, fa: &FuncAnalysis, idx: usize, mut reg: u8) -> Option<&'a [u8]> {
    for prev in fa.insts[..idx].iter().rev() {
        match prev.op {
            DecodedOp::GetGlobalById { dst, atom, .. } | DecodedOp::GetById { dst, atom, .. } if dst == reg => {
                return name(view, u32::from(atom));
            }
            DecodedOp::Mov { dst, src } if dst == reg => reg = src,
            op if crate::analyze::op_use_def(op, fa.meta.num_regs).1.contains(reg) => return None,
            _ => {}
        }
        if fa.label_pcs.contains(&prev.pc) {
            return None;
        }
    }
    None
}

/// The property path from a global that `reg` was loaded through just before `insts[idx]`.
pub(crate) fn path_at(fa: &FuncAnalysis, idx: usize, reg: u8) -> Option<Vec<u16>> {
    let at = def_before(fa, idx, reg)?;
    match fa.insts[at].op {
        DecodedOp::GetGlobalById { atom, .. } => Some(vec![atom]),
        DecodedOp::GetById { obj, atom, .. } => {
            let mut p = path_at(fa, at, obj)?;
            p.push(atom);
            Some(p)
        }
        DecodedOp::Mov { src, .. } => path_at(fa, at, src),
        _ => None,
    }
}

/// The instruction of the same block that last set `reg` before `insts[idx]`.
pub(crate) fn def_before(fa: &FuncAnalysis, idx: usize, reg: u8) -> Option<usize> {
    for at in (0..idx).rev() {
        if fa.label_pcs.contains(&fa.insts[at + 1].pc) {
            return None;
        }
        if crate::analyze::op_use_def(fa.insts[at].op, fa.meta.num_regs).1.contains(reg) {
            return Some(at);
        }
    }
    None
}

/// The class whose prototype object the property path `path` names.
pub(crate) fn proto_class(view: &ModuleView<'_>, classes: &[Class<'_>], path: &[u16]) -> Option<usize> {
    let (&last, ctor) = path.split_last()?;
    let p = classes.iter().position(|c| c.path == ctor)?;
    (name(view, u32::from(last)) == Some(b"prototype")).then_some(p)
}

/// Marks a value that may be an instance of any class.
pub(crate) const ANY: u32 = 1 << 31;
/// Marks a number that arithmetic may have left without an integer value.
pub(crate) const DBL: u32 = 1 << 30;

/// Which classes reach each field, parameter, return value and global, as a bit per class.
/// Only a prediction: typed code still checks every receiver, so a wrong guess costs a deopt.
#[derive(Default)]
pub(crate) struct Types<'a> {
    fields: BTreeMap<(usize, &'a [u8]), u32>,
    params: BTreeMap<(u32, usize), u32>,
    rets: BTreeMap<u32, u32>,
    globals: BTreeMap<&'a [u8], u32>,
    /// Elements of the array kept in a field.
    elems: BTreeMap<(usize, &'a [u8]), u32>,
    /// The function each name belongs to, `None` when several share it.
    named: BTreeMap<&'a [u8], Option<u32>>,
    /// Predicted calls, caller first.
    pub(crate) calls: BTreeSet<(u32, u32)>,
    /// Functions with arithmetic on a number that may not be an integer.
    pub(crate) doubles: BTreeSet<u32>,
    changed: bool,
}

impl<'a> Types<'a> {
    /// Run `flow` over every function until the tables stop growing.
    pub(crate) fn infer(view: &ModuleView<'a>, all: &[Option<FuncAnalysis>], classes: &[Class<'a>]) -> Self {
        let mut types = Types::default();
        for f in all.iter().flatten() {
            if let Some(n) = name(view, f.meta.name_str) {
                types.named.entry(n).and_modify(|id| *id = None).or_insert(Some(f.fn_id));
            }
        }
        loop {
            types.changed = false;
            for fa in all.iter().flatten() {
                types.flow(view, classes, fa);
            }
            if !types.changed {
                break;
            }
        }
        types
    }

    fn join<K: Ord>(&mut self, table: fn(&mut Self) -> &mut BTreeMap<K, u32>, key: K, ty: u32) {
        let e = table(self).entry(key).or_default();
        let grown = *e | ty;
        let changed = grown != *e;
        *e = grown;
        self.changed |= changed;
    }

    /// Every value seen at parameter `k` of `f`, or returned by it, is a number and some may not be
    /// an integer.
    pub(crate) fn num_param(&self, f: u32, k: usize) -> bool {
        self.params.get(&(f, k)) == Some(&DBL)
    }

    pub(crate) fn num_ret(&self, f: u32) -> bool {
        self.rets.get(&f) == Some(&DBL)
    }

    /// The classes each register may hold before each instruction of `fa`.
    pub(crate) fn flow(
        &mut self,
        view: &ModuleView<'a>,
        classes: &[Class<'a>],
        fa: &FuncAnalysis,
    ) -> Vec<Vec<u32>> {
        let n = fa.meta.num_regs as usize;
        let id = fa.fn_id;
        let owners = (0..classes.len())
            .filter(|&c| {
                let own = classes[c].methods.values().any(|m| m.1 == id);
                classes[c].init == id || own || classes[c].parent.is_some_and(|p| classes[p].methods.iter().any(|(n, m)| m.1 == id && defines(classes, c, n) == Some(p)))
            })
            .fold(0, |m, c| m | 1 << c);
        let this = if owners == 0 { ANY } else { owners };
        let entry: Vec<u32> = (0..n).map(|r| self.params.get(&(id, r)).copied().unwrap_or(0)).collect();
        let among = |ty: u32, has: &dyn Fn(usize) -> bool| -> Vec<usize> {
            (0..classes.len()).filter(|&c| (ty & ANY != 0 || ty >> c & 1 == 1) && has(c)).collect()
        };
        // What the source names by a path from a global: a class prototype, or the `Math` object.
        let named_at: Vec<(Option<usize>, bool)> = fa.insts.iter().enumerate().map(|(idx, i)| {
            let recv = match i.op {
                DecodedOp::GetById { obj, .. } | DecodedOp::CallProp0 { obj, .. } | DecodedOp::CallProp1 { obj, .. } | DecodedOp::CallProp2 { obj, .. } => obj,
                DecodedOp::CallThis1 { this_r, .. } | DecodedOp::CallThis2 { this_r, .. } => this_r,
                DecodedOp::Call { base, .. } => base + 1,
                _ => return (None, false),
            };
            path_at(fa, idx, recv).map_or((None, false), |p| (proto_class(view, classes, &p), p.len() == 1 && name(view, u32::from(p[0])) == Some(b"Math")))
        }).collect();
        let mut at: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut out = vec![vec![ANY; n]; fa.insts.len()];
        loop {
            let before = at.clone();
            // Register types, and for a register just read from a field, that field.
            let mut cur = Some((entry.clone(), vec![None; n]));
            for (idx, inst) in fa.insts.iter().enumerate() {
                if fa.label_pcs.contains(&inst.pc)
                    && let Some(from) = at.get(&inst.pc)
                {
                    let merged = cur.get_or_insert_with(|| (vec![0; n], vec![None; n]));
                    merged.0.iter_mut().zip(from).for_each(|(x, y)| *x |= *y);
                    merged.1.fill(None);
                }
                let Some((mut s, mut from)) = cur.take() else { continue };
                out[idx] = s.clone();
                // Calls: join the argument types into the targets' parameters, return their results.
                let call = |this: &mut Self, unknown: u32, targets: Vec<u32>, args: &[u32]| {
                    if targets.is_empty() {
                        return unknown;
                    }
                    let mut ret = 0;
                    for f in targets {
                        this.changed |= this.calls.insert((id, f));
                        for (k, &ty) in args.iter().enumerate() {
                            this.join(|t| &mut t.params, (f, k), ty);
                        }
                        ret |= this.rets.get(&f).copied().unwrap_or(0);
                    }
                    ret
                };
                let methods = |ty: u32, n: Option<&[u8]>| -> Vec<u32> {
                    let Some(n) = n else { return Vec::new() };
                    let has = among(ty, &|c| ty & ANY == 0 || classes[c].methods.contains_key(n));
                    has.into_iter().filter_map(|c| defines(classes, c, n)).map(|c| classes[c].methods[n].1).collect()
                };
                let named = &self.named;
                let function = |n: Option<&[u8]>| -> Vec<u32> { n.and_then(|n| named.get(n).copied().flatten()).into_iter().collect() };
                let range = |s: &[u32], base: u8, argc: u8| s[base as usize + 2..][..argc as usize].to_vec();
                let mut read = None;
                let (proto, math) = named_at[idx];
                let recv = |s: &[u32], r: u8| proto.map_or(s[r as usize], |c| 1 << c);
                let number = |this: &mut Self, other: u32, args: &[u8]| {
                    if args.iter().fold(other, |m, &r| m | s[r as usize]) & DBL == 0 { return ANY; }
                    this.doubles.insert(id);
                    DBL
                };
                let value = match inst.op {
                    DecodedOp::LoadConstF64 { .. } => DBL,
                    DecodedOp::Div { a, b, .. } | DecodedOp::DivN { a, b, .. } => number(self, DBL, &[a, b]),
                    DecodedOp::Add { a, b, .. } | DecodedOp::AddN { a, b, .. } | DecodedOp::Sub { a, b, .. } | DecodedOp::SubN { a, b, .. }
                    | DecodedOp::Mul { a, b, .. } | DecodedOp::MulN { a, b, .. } | DecodedOp::Mod { a, b, .. } => number(self, 0, &[a, b]),
                    DecodedOp::Neg { src, .. } | DecodedOp::AddI8N { src, .. } => number(self, 0, &[src]),
                    DecodedOp::CallProp1 { .. } | DecodedOp::CallProp2 { .. } | DecodedOp::CallThis1 { .. } | DecodedOp::CallThis2 { .. } if math => DBL,
                    DecodedOp::GetByVal { obj, .. } => from[obj as usize].map_or(ANY, |(cs, f): (u32, &[u8])| {
                        among(cs, &|_| true).iter().fold(0, |m, &c| m | self.elems.get(&(c, f)).copied().unwrap_or(0))
                    }),
                    DecodedOp::PutByVal { obj, val, .. } => {
                        if let Some((cs, f)) = from[obj as usize] {
                            for c in among(cs, &|_| true) {
                                self.join(|t| &mut t.elems, (c, f), s[val as usize]);
                            }
                        }
                        0
                    }
                    DecodedOp::LoadThis(_) => this,
                    DecodedOp::Mov { src, .. } => s[src as usize],
                    DecodedOp::GetById { obj, atom, .. } => name(view, u32::from(atom)).map_or(ANY, |f| {
                        let cs = among(s[obj as usize], &|c| classes[c].fields.iter().any(|x| x.0 == f));
                        read = (!cs.is_empty()).then(|| (cs.iter().fold(0, |m, &c| m | 1 << c), f));
                        // No class yet is not the same as any class: stay empty until one arrives.
                        if cs.is_empty() { s[obj as usize] & ANY } else { cs.iter().fold(0, |m, &c| m | self.fields.get(&(c, f)).copied().unwrap_or(0)) }
                    }),
                    DecodedOp::PutById { obj, val, atom, .. } => {
                        if let Some(f) = name(view, u32::from(atom)) {
                            for c in among(s[obj as usize], &|c| classes[c].fields.iter().any(|x| x.0 == f)) {
                                self.join(|t| &mut t.fields, (c, f), s[val as usize]);
                            }
                        }
                        0
                    }
                    DecodedOp::GetGlobalById { atom, .. } => {
                        name(view, u32::from(atom)).and_then(|g| self.globals.get(g).copied()).unwrap_or(ANY)
                    }
                    DecodedOp::PutGlobalById { val, atom, .. } => {
                        if let Some(g) = name(view, u32::from(atom)) {
                            self.join(|t| &mut t.globals, g, s[val as usize]);
                        }
                        0
                    }
                    DecodedOp::Construct { base, argc, .. } => {
                        let ctor = callee_name(view, fa, idx, base);
                        match classes.iter().position(|c| ctor.is_some() && name(view, u32::from(*c.path.last().unwrap())) == ctor) {
                            Some(c) => {
                                call(self, 0, vec![classes[c].init], &range(&s, base, argc));
                                1 << c
                            }
                            None => 0,
                        }
                    }
                    DecodedOp::CallProp0 { obj, atom, .. } => call(self, s[obj as usize] & ANY, methods(recv(&s, obj), name(view, u32::from(atom))), &[]),
                    DecodedOp::CallProp1 { obj, atom, a0, .. } => {
                        if let Some((cs, f)) = from[obj as usize]
                            && name(view, u32::from(atom)) == Some(b"push")
                        {
                            for c in among(cs, &|_| true) {
                                self.join(|t| &mut t.elems, (c, f), s[a0 as usize]);
                            }
                        }
                        call(self, s[obj as usize] & ANY, methods(recv(&s, obj), name(view, u32::from(atom))), &[s[a0 as usize]])
                    }
                    DecodedOp::CallProp2 { obj, atom, a0, a1, .. } => {
                        call(self, s[obj as usize] & ANY, methods(recv(&s, obj), name(view, u32::from(atom))), &[s[a0 as usize], s[a1 as usize]])
                    }
                    DecodedOp::CallThis1 { callee, this_r, a0, .. } => {
                        call(self, s[this_r as usize] & ANY, methods(recv(&s, this_r), callee_name(view, fa, idx, callee)), &[s[a0 as usize]])
                    }
                    DecodedOp::CallThis2 { callee, this_r, a0, a1, .. } => {
                        call(self, s[this_r as usize] & ANY, methods(recv(&s, this_r), callee_name(view, fa, idx, callee)), &[s[a0 as usize], s[a1 as usize]])
                    }
                    // `base` holds the callee, `base + 1` the receiver. A method wins over a
                    // global function of the same name: both are only guesses.
                    DecodedOp::Call { base, argc, .. } => {
                        let n = callee_name(view, fa, idx, base);
                        let mut targets = methods(recv(&s, base + 1), n);
                        if targets.is_empty() {
                            targets = function(n);
                        }
                        call(self, ANY, targets, &range(&s, base, argc))
                    }
                    DecodedOp::Call0 { callee, .. } => call(self, ANY, function(callee_name(view, fa, idx, callee)), &[]),
                    DecodedOp::Call1 { callee, a0, .. } => call(self, ANY, function(callee_name(view, fa, idx, callee)), &[s[a0 as usize]]),
                    DecodedOp::Call2 { callee, a0, a1, .. } => {
                        call(self, ANY, function(callee_name(view, fa, idx, callee)), &[s[a0 as usize], s[a1 as usize]])
                    }
                    DecodedOp::Ret(r) => {
                        self.join(|t| &mut t.rets, id, s[r as usize]);
                        0
                    }
                    DecodedOp::LoadNull(_)
                    | DecodedOp::LoadUndef(_)
                    | DecodedOp::LoadZero(_)
                    | DecodedOp::LoadI8 { .. }
                    | DecodedOp::LoadI32 { .. }
                    | DecodedOp::LoadTrue(_)
                    | DecodedOp::LoadFalse(_)
                    | DecodedOp::LoadStr { .. }
                    | DecodedOp::NewClosure { .. } => 0,
                    _ => ANY,
                };
                for r in crate::analyze::op_use_def(inst.op, fa.meta.num_regs).1.iter() {
                    s[r as usize] = value;
                    from[r as usize] = read;
                }
                if let DecodedOp::Mov { dst, src } = inst.op {
                    from[dst as usize] = from[src as usize];
                }
                if let Some(target) = inst.op.jump_target() {
                    let e = at.entry(target).or_insert_with(|| vec![0; n]);
                    e.iter_mut().zip(&s).for_each(|(x, y)| *x |= *y);
                }
                let ends = matches!(
                    inst.op,
                    DecodedOp::Jmp { .. } | DecodedOp::Jmp32 { .. } | DecodedOp::Ret(_) | DecodedOp::RetUndef | DecodedOp::Throw(_)
                );
                cur = (!ends).then_some((s, from));
            }
            if at == before { break; }
        }
        out
    }
}

/// Global name -> function for globals the module only ever stores fresh closures into.
pub(crate) fn global_funcs<'a>(view: &ModuleView<'a>, all: &[Option<FuncAnalysis>]) -> BTreeMap<&'a [u8], u32> {
    let mut seen: BTreeMap<&[u8], Option<u32>> = BTreeMap::new();
    for fa in all.iter().flatten() {
        let mut undef = [false; 256];
        // Large scripts store globals as `global[name] = value`.
        let (mut global, mut strs) = ([false; 256], [None; 256]);
        for (i, inst) in fa.insts.iter().enumerate() {
            let stored = match inst.op {
                DecodedOp::PutGlobalById { atom, val, .. } => Some((u32::from(atom), val)),
                DecodedOp::PutByVal { obj, key, val } if global[obj as usize] => strs[key as usize].map(|s| (s, val)),
                _ => None,
            };
            match inst.op {
                DecodedOp::LoadGlobal(d) => global[d as usize] = true,
                DecodedOp::LoadStr { dst, sid } => strs[dst as usize] = Some(sid),
                op => {
                    for r in crate::analyze::op_use_def(op, fa.meta.num_regs).1.iter() {
                        (global[r as usize], strs[r as usize]) = (false, None);
                    }
                }
            }
            if let Some((sid, val)) = stored
                && !undef[val as usize]
                && let Some(n) = name(view, sid)
            {
                // Hoisted declarations reach the store through a few unrelated instructions.
                let f = fa.insts[i.saturating_sub(24)..i].iter().rev().find_map(|p| {
                    let defs = crate::analyze::op_use_def(p.op, fa.meta.num_regs).1;
                    defs.contains(val).then_some(match p.op {
                        DecodedOp::NewClosure { fn_id, .. } => Some(u32::from(fn_id)),
                        _ => None,
                    })
                }).flatten();
                // The last closure stored wins (a script may declare a function twice); a store
                // of anything else makes the name unknown. Typed code checks the live value at
                // entry, so a wrong guess only costs the entry.
                let e = seen.entry(n).or_insert(f);
                *e = e.and(f);
            }
            for r in crate::analyze::op_use_def(inst.op, fa.meta.num_regs).1.iter() {
                undef[r as usize] = matches!(inst.op, DecodedOp::LoadUndef(_));
            }
        }
    }
    seen.into_iter().filter_map(|(n, f)| Some((n, f?))).collect()
}

/// Global name -> small-integer `SmallValue` for globals the module stores exactly once, in its
/// top-level script, from an integer expression over literals and earlier such constants.
pub(crate) fn global_consts<'a>(view: &ModuleView<'a>, all: &[Option<FuncAnalysis>]) -> BTreeMap<&'a [u8], u32> {
    // `var` hoisting stores `undefined` first, so those stores do not count. A wrong guess only
    // costs the region its entry check.
    let mut stores: BTreeMap<&[u8], usize> = BTreeMap::new();
    for fa in all.iter().flatten() {
        let mut undef = [false; 256];
        for inst in &fa.insts {
            if let DecodedOp::PutGlobalById { atom, val, .. } = inst.op
                && !undef[val as usize]
                && let Some(n) = name(view, u32::from(atom))
            {
                *stores.entry(n).or_default() += 1;
            }
            for r in crate::analyze::op_use_def(inst.op, fa.meta.num_regs).1.iter() {
                undef[r as usize] = matches!(inst.op, DecodedOp::LoadUndef(_));
            }
        }
    }
    let mut consts: BTreeMap<&[u8], i32> = BTreeMap::new();
    let Some(Some(script)) = all.get(view.header.entry_func as usize) else {
        return BTreeMap::new();
    };
    let mut regs: [Option<i32>; 256] = [None; 256];
    for inst in &script.insts {
        if script.label_pcs.contains(&inst.pc) {
            regs = [None; 256];
        }
        let v = |r: u8| regs[r as usize];
        let both = |a: u8, b: u8, f: fn(i32, i32) -> i32| Some(f(v(a)?, v(b)?));
        let value = match inst.op {
            DecodedOp::LoadZero(_) => Some(0),
            DecodedOp::LoadI8 { imm, .. } => Some(i32::from(imm)),
            DecodedOp::LoadI32 { imm, .. } => Some(imm),
            DecodedOp::GetGlobalById { atom, .. } => name(view, u32::from(atom)).and_then(|n| consts.get(n).copied()),
            DecodedOp::BitOr { a, b, .. } => both(a, b, |x, y| x | y),
            DecodedOp::BitAnd { a, b, .. } => both(a, b, |x, y| x & y),
            DecodedOp::BitXor { a, b, .. } => both(a, b, |x, y| x ^ y),
            DecodedOp::BitNot { src, .. } => v(src).map(|x| !x),
            DecodedOp::PutGlobalById { val, atom, .. } => {
                if let (Some(c), Some(n)) = (v(val), name(view, u32::from(atom)))
                    && stores.get(n) == Some(&1)
                {
                    consts.insert(n, c);
                }
                None
            }
            _ => None,
        };
        for r in crate::analyze::op_use_def(inst.op, script.meta.num_regs).1.iter() {
            regs[r as usize] = None;
        }
        if let Some(d) = crate::analyze::op_use_def(inst.op, script.meta.num_regs).1.iter().next() {
            regs[d as usize] = value;
        }
    }
    consts
        .into_iter()
        .filter(|&(_, c)| (-268_435_456..=268_435_455).contains(&c))
        .map(|(n, c)| (n, ((c as u32) << 3) | 4))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::analyze_function;
    use ibex_bc::verify_module_header;
    use ibex_compile::{CompileOptions, compile_source};

    #[test]
    fn predicts_integer_constants() {
        let src = "var A = 2, B = 4, C = A | 1, D = ~B, E = 1; E = 3;";
        let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
        let view = verify_module_header(&ibc).expect("verify");
        let all: Vec<_> = (0..view.header.num_functions).map(|id| analyze_function(&view, id).ok()).collect();
        let consts = global_consts(&view, &all);
        let sv = |c: i32| ((c as u32) << 3) | 4;
        assert_eq!(consts.get(&b"C"[..]), Some(&sv(3)));
        assert_eq!(consts.get(&b"D"[..]), Some(&sv(-5)));
        assert!(!consts.contains_key(&b"E"[..]));
    }

    #[test]
    fn finds_classes_with_fields_in_slot_order_and_prototype_methods() {
        let src = "function P(x) { this.link = null; this.id = x; }
            P.prototype.next = function () { return this.link; };
            P.prototype.name = function () { return this.id; };
            function Q() {}
            new P(1);";
        let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
        let view = verify_module_header(&ibc).expect("verify");
        let all: Vec<_> = (0..view.header.num_functions).map(|id| analyze_function(&view, id).ok()).collect();
        let found = classes(&view, &all);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].fields.iter().map(|f| f.0).collect::<Vec<_>>(), [&b"link"[..], &b"id"[..]]);
        assert_eq!(found[0].methods.len(), 2);
        assert_ne!(found[0].methods[&b"next"[..]].1, found[0].ctor);

        let src = "function T() {}
            T.prototype.root = null;
            T.prototype.set = function (n) { this.root = n; this.size = 1; };
            T.Node = function (k) { this.key = k; };
            T.Node.prototype.left = null;
            T.Node.prototype.get = function () { return this.left; };
            new T.Node(1);";
        let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
        let view = verify_module_header(&ibc).expect("verify");
        let all: Vec<_> = (0..view.header.num_functions).map(|id| analyze_function(&view, id).ok()).collect();
        let found = classes(&view, &all);
        fn names<'a>(c: &Class<'a>) -> Vec<&'a [u8]> {
            c.fields.iter().map(|f| f.0).collect()
        }
        assert_eq!(found.len(), 2);
        assert_eq!((names(&found[0]), found[0].base), (vec![&b"root"[..], &b"size"[..]], 0));
        assert_eq!((names(&found[1]), found[1].base, found[1].path.len()), (vec![&b"key"[..], &b"left"[..]], 1, 2));
        assert!(found[1].defaults.contains(&b"left"[..]) && found[1].methods.contains_key(&b"get"[..]));
    }

    #[test]
    fn infers_the_classes_that_reach_a_field_through_constructor_arguments() {
        let src = "function A() { this.x = 1; }
            A.prototype.get = function () { return this.x; };
            function B(a) { this.a = a; this.n = null; }
            B.prototype.read = function () { return this.a.get(); };
            function make() { return new B(new A()); }
            make().read();";
        let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
        let view = verify_module_header(&ibc).expect("verify");
        let all: Vec<_> = (0..view.header.num_functions).map(|id| analyze_function(&view, id).ok()).collect();
        let found = classes(&view, &all);
        let a = found.iter().position(|c| c.fields[0].0 == b"x").expect("class A");
        let types = Types::infer(&view, &all, &found);
        assert_eq!(types.fields[&(1 - a, &b"a"[..])], 1 << a);
        assert_eq!(types.fields[&(1 - a, &b"n"[..])], 0);
    }
}
