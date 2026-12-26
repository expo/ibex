//! The function behind each callee of the compact convention, from how closures, variables and properties are made.
//!
//! @ref LLP 0024#248-known-kinds — what a sure target saves
use super::inline::{Body, Form, call_parts};
use super::{EVAL, Webs, calls, find, rest, webs};
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis, op_use_def};
use std::collections::{BTreeMap, BTreeSet};

/// What a register, an upvalue or a box holds besides `undefined`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Held {
    #[default]
    Nothing,
    Closure(u32),
    /// A closure of this function, which the function at the call with this number has made and returned.
    Made(u32, usize),
    /// Most likely this closure, but it came from a property.
    Likely(u32),
    /// What the property with this name held.
    Read(u16),
    /// A typed array of this kind.
    View(u8),
    /// A cell, or an array that only holds variables, made at one place. Boxes that meet are one.
    Boxed(usize),
    Anything,
}

impl Held {
    /// The function of a closure that nothing else can take the place of.
    pub(super) fn closure(self) -> Option<u32> { if let Held::Closure(f) | Held::Made(f, _) = self { Some(f) } else { None } }
    pub(super) fn likely(self) -> Option<u32> { if let Held::Likely(f) = self { Some(f) } else { self.closure() } }
}

/// The kind of the typed arrays that the constructor with this name makes.
fn view_kind(prep: &PreparedModule<'_>, atom: u16) -> Option<u8> {
    let kinds: [&[u8]; 9] = [b"Uint8Array", b"Int8Array", b"Uint8ClampedArray", b"Int16Array", b"Uint16Array", b"Int32Array", b"Uint32Array", b"Float32Array", b"Float64Array"];
    calls::named(prep, atom).and_then(|name| kinds.iter().position(|&k| k == name)).map(|k| k as u8)
}

/// Straight-line pushes after each `NewArray`: how often each runs and its first index. Short loops
/// fill a range of variables with `undefined` or with new boxes. Also how many come before any other
/// use of the array, so that nothing can find a hole there, once one of them is no number: such an array holds
/// any value.
fn pushes(fa: &FuncAnalysis) -> (BTreeMap<usize, usize>, BTreeMap<usize, u16>, BTreeMap<usize, u16>) {
    let (mut runs, mut index, mut full) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    for (at, made) in fa.insts.iter().enumerate() {
        let Op::NewArray { dst: array, .. } = made.op else { continue };
        let (mut constant, mut others, mut any) = (BTreeMap::new(), BTreeSet::new(), false);
        // A handler can see an array that is not complete.
        let mut used = fa.handlers.iter().any(|h| (h.try_start..h.try_end).contains(&(made.pc as u32)));
        let (mut next, mut times, mut end) = (0usize, 1, 0);
        for (i, inst) in fa.insts.iter().enumerate().skip(at + 1) {
            if fa.cfg_label_pcs.contains(&inst.pc) {
                let back = fa.insts[i..].iter().take(3).position(|p| matches!(p.op, Op::IncAndJLessN { target, .. } if target == inst.pc));
                let Some(back) = back else { break };
                let Op::IncAndJLessN { ra, rb, .. } = fa.insts[i + back].op else { break };
                let (Some(&a), Some(&b)) = (constant.get(&ra), constant.get(&rb)) else { break };
                let body = &fa.insts[i..i + back];
                if b <= a || i64::from(b) - i64::from(a) > 4096 || !body.iter().all(|p| matches!(p.op, Op::NewArrayWithBuffer { .. } | Op::ArrayPush { .. })) { break; }
                (times, end) = ((b - a) as usize, i + back);
            }
            match inst.op {
                Op::ArrayPush { arr, val } if arr == array => {
                    let (Ok(k), Ok(_)) = (u16::try_from(next), u16::try_from(next + times)) else { break };
                    index.insert(i, k);
                    runs.insert(i, times);
                    next += times;
                    any |= others.contains(&val);
                    if !used && any { full.insert(at, next as u16); }
                }
                Op::NewArrayWithBuffer { .. } => { runs.entry(i).or_insert(times); }
                Op::IncAndJLessN { .. } if i == end => times = 1,
                op if op.jump_target().is_some() => break,
                _ => {}
            }
            let (uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
            if defs.contains(array) { break; }
            used |= uses.contains(array) && !matches!(inst.op, Op::ArrayPush { arr, .. } if arr == array);
            for d in defs.iter() { constant.remove(&d); others.remove(&d); }
            match inst.op {
                Op::LoadUndef(dst) | Op::NewCell { dst, .. } | Op::NewArray { dst, .. } | Op::NewArrayWithBuffer { dst, .. } | Op::NewClosure { dst, .. } | Op::NewClosure1 { dst, .. } => { others.insert(dst); }
                Op::LoadZero(dst) => { constant.insert(dst, 0i32); }
                Op::LoadI8 { dst, imm } => { constant.insert(dst, i32::from(imm)); }
                Op::LoadI32 { dst, imm } => { constant.insert(dst, imm); }
                _ => {}
            }
        }
    }
    (runs, index, full)
}

/// Can a call name `f` itself?
pub(super) fn is_direct(f: &FuncAnalysis) -> bool { rest(f).is_none() && f.meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR == 0 }

/// A value that a function has from the start: `this`, an argument, what it has captured, or a variable in a cell or an
/// array that it has captured.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source { This, Argument(u8), Captured(u8), Variable(u8, u16) }
/// What `f` returns when that is all it does: such a value, or its property with the second one as the key.
fn passed_on(f: &FuncAnalysis) -> Option<(Source, Option<Source>)> {
    let mut regs: BTreeMap<u8, (Source, Option<Source>)> = (0..f.meta.num_params as u8).map(|r| (r, (Source::Argument(r), None))).collect();
    let variable = |regs: &BTreeMap<u8, (Source, Option<Source>)>, r: u8, at: u16| if let (Source::Captured(k), None) = *regs.get(&r)? { Some((Source::Variable(k, at), None)) } else { None };
    for inst in &f.insts {
        let (dst, v) = match inst.op {
            Op::LoadThis(dst) => (dst, (Source::This, None)),
            Op::GetUpval { dst, idx } => (dst, (Source::Captured(idx), None)),
            Op::LoadCell { dst, cell } => (dst, variable(&regs, cell, 0)?),
            Op::GetByIdx { dst, obj, idx } => (dst, variable(&regs, obj, idx)?),
            Op::GetByVal { dst, obj, key } => if let ((of, None), (key, None)) = (*regs.get(&obj)?, *regs.get(&key)?) { (dst, (of, Some(key))) } else { return None },
            Op::Ret(r) => return regs.get(&r).copied(),
            _ => return None,
        };
        regs.insert(dst, v);
    }
    None
}
/// The object literals that hold nothing but functions which pass on a variable, by the stores that fill them.
fn tables(prep: &PreparedModule<'_>, fa: &FuncAnalysis, w: &Webs) -> Vec<usize> {
    let mut stores: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let passes = |web: usize| if let &[d] = w.defs[web].as_slice() && let Some(Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. }) = fa.insts.get(d).map(|d| d.op) {
        prep.analyses[usize::from(fn_id)].as_ref().and_then(passed_on).is_some_and(|(of, key)| matches!(of, Source::Captured(_) | Source::Variable(..)) && key.is_none())
    } else { false };
    for (i, inst) in fa.insts.iter().enumerate() {
        if let Op::PutOwnBySlot { obj, val, .. } = inst.op && let &[d] = w.defs[w.input[i][&obj]].as_slice() && passes(w.input[i][&val]) { stores.entry(d).or_default().push(i); }
    }
    let whole = |&(&d, stores): &(&usize, &Vec<usize>)| if let Some(Op::NewObjectWithBuffer { tid, .. }) = fa.insts.get(d).map(|d| d.op) { prep.view.obj_template(tid).is_some_and(|t| t.len() == stores.len()) } else { false };
    stores.iter().filter(whole).flat_map(|(_, stores)| stores).copied().collect()
}

/// The typed array that instruction `i` makes, of a constructor or of another one.
fn view_of(prep: &PreparedModule<'_>, fa: &FuncAnalysis, w: &Webs, i: usize, get: impl Fn(u8) -> Held) -> Option<Held> {
    let made = |v: Held| if let Held::Read(atom) = v { view_kind(prep, atom).map(Held::View) } else { None };
    let (of, name) = match fa.insts[i].op {
        Op::Construct { base, .. } => return made(get(base)),
        Op::CallProp0 { obj, atom, .. } | Op::CallProp1 { obj, atom, .. } | Op::CallProp2 { obj, atom, .. } => (obj, atom),
        Op::CallThis0 { callee, this_r, .. } | Op::CallThis1 { callee, this_r, .. } | Op::CallThis2 { callee, this_r, .. } => (this_r, calls::read_by(fa, w, w.input[i][&callee])?),
        Op::Call { base, .. } => (base + 1, calls::read_by(fa, w, *w.input[i].get(&base)?)?),
        _ => return None,
    };
    match calls::named(prep, name)? {
        b"from" | b"of" => made(get(of)),
        b"subarray" | b"slice" | b"fill" | b"sort" | b"map" | b"filter" => Some(get(of)).filter(|v| matches!(v, Held::View(_))),
        _ => None,
    }
}

/// The function behind each callee that is known from how closures and boxes are made.
#[derive(Default)]
pub(super) struct Targets {
    upvals: BTreeMap<(u32, u8), Held>,
    boxes: BTreeMap<(usize, u16), Held>,
    /// Boxes with a use that is not followed. They can hold anything.
    loose: Vec<bool>,
    /// How many elements each box has from the start.
    full: Vec<u16>,
    same: Vec<usize>,
    made: BTreeMap<(u32, usize), usize>,
    pushed: BTreeMap<(u32, usize), (u16, usize)>,
    changed: bool,
    /// Functions read from an element, where a hole gives what a prototype has instead.
    listed: BTreeSet<u32>,
    /// The function stored under each name, and the getters with it.
    named: BTreeMap<u16, Held>,
    getters: BTreeMap<u16, BTreeSet<u32>>,
    settled: bool,
    /// What each function returns, and the only function with a place that makes this closure.
    returned: BTreeMap<u32, Held>,
    maker: BTreeMap<u32, Option<u32>>,
    /// The parameter of that maker which each captured variable is.
    given: BTreeMap<(u32, u8), Option<u8>>,
    /// The calls of makers by position, and what each passes.
    sites: BTreeMap<(u32, usize), usize>,
    passed: Vec<Vec<Held>>,
    /// The function that each direct call reaches, by the position of the call, and those that anything else can reach.
    calls: BTreeMap<(u32, usize), u32>,
    shared: BTreeSet<u32>,
    /// The same without what is not known, so that all of it is a guess: which typed arrays are where.
    guess: Option<Box<Targets>>,
    hopeful: bool,
    /// What the calls that are known pass as each parameter.
    params: BTreeMap<(u32, u8), Held>,
    /// The exports of modules: the stores of their getters, and their names.
    exports: BTreeSet<(u32, usize)>,
    exported: BTreeSet<u16>,
    /// The names with a quick form among those that are read.
    builtins: BTreeSet<u16>,
    /// The functions that `new` most likely calls.
    constructed: BTreeSet<u32>,
}

impl Targets {
    pub(super) fn infer(prep: &PreparedModule<'_>, lean: &BTreeSet<u32>) -> Self {
        let mut skipped: Vec<FuncAnalysis> = Vec::new();
        for id in (0..prep.nf).filter(|&id| prep.analyses[id as usize].is_none()) {
            let Ok(fa) = crate::analyze::analyze_function(&prep.view, id) else { return Self::default() };
            skipped.push(fa);
        }
        let fns: Vec<(&FuncAnalysis, Webs)> = prep.analyses.iter().flatten().chain(&skipped).map(|fa| (fa, webs(fa))).collect();
        // Evaluated code reaches the variables of its caller.
        if fns.iter().any(|(fa, _)| fa.insts.iter().any(|i| matches!(i.op, Op::CallBuiltin { bid: EVAL, .. }))) { return Self::default(); }
        let mut t = Self::follow(prep, lean, &fns, false);
        if fns.iter().any(|(fa, _)| fa.insts.iter().any(|i| matches!(i.op, Op::GetGlobalById { atom, .. } if view_kind(prep, atom).is_some()))) { t.guess = Some(Box::new(Self::follow(prep, lean, &fns, true))); }
        t
    }
    fn follow(prep: &PreparedModule<'_>, lean: &BTreeSet<u32>, fns: &[(&FuncAnalysis, Webs)], hopeful: bool) -> Self {
        let mut t = Self { changed: true, shared: (0..prep.nf).collect(), hopeful, ..Self::default() };
        for (fa, w) in fns {
            for inst in &fa.insts {
                if let Op::GetById { atom, .. } = inst.op && calls::is_builtin(prep, atom) { t.builtins.insert(atom); }
                let (Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. }) = inst.op else { continue };
                t.shared.remove(&u32::from(fn_id));
                t.maker.entry(u32::from(fn_id)).and_modify(|m| *m = None).or_insert(Some(fa.fn_id));
            }
            if fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0 { t.returned.insert(fa.fn_id, Held::Anything); }
            t.exports.extend(tables(prep, fa, w).into_iter().map(|i| (fa.fn_id, i)));
            let (runs, index, full) = pushes(fa);
            for (i, &k) in &index { t.pushed.insert((fa.fn_id, *i), (k, runs[i])); }
            for (i, inst) in fa.insts.iter().enumerate() {
                let undefined = |tid| prep.view.arr_template_bounded(tid, 1).filter(|t| t.iter().all(|v| matches!(v, ibex_bc::LiteralConst::Undefined)));
                let full = match inst.op {
                    Op::NewCell { .. } => 1,
                    Op::NewArray { .. } => full.get(&i).copied().unwrap_or(0),
                    Op::NewArrayWithBuffer { tid, .. } if let Some(t) = undefined(tid) => t.len() as u16,
                    _ => continue,
                };
                t.made.insert((fa.fn_id, inst.pc), t.same.len());
                for _ in 0..runs.get(&i).copied().unwrap_or(1) {
                    t.same.push(t.same.len());
                    t.loose.push(false);
                    t.full.push(full);
                }
            }
        }
        let mut values: Vec<Vec<Held>> = fns.iter().map(|(_, w)| {
            (0..w.regs.len()).map(|web| if w.defs[web].contains(&usize::MAX) { t.unknown() } else { Held::Nothing }).collect()
        }).collect();
        for settled in [false, true] {
            (t.settled, t.changed) = (settled, true);
            while std::mem::take(&mut t.changed) {
                for ((fa, w), values) in fns.iter().zip(&mut values) {
                    let given: Vec<(u8, Held)> = t.params.range((fa.fn_id, 0)..=(fa.fn_id, u8::MAX)).map(|(&(_, r), &v)| (r, v)).collect();
                    for (r, v) in given { if let Some(&web) = w.input[0].get(&r) { values[web] = t.meet(values[web], v); } }
                    for i in 0..fa.insts.len() {
                        if !t.step(prep, lean, fa, i, w, values) { return Self::default(); }
                    }
                }
            }
        }
        t
    }
    pub(super) fn is_constructor(&self, f: &FuncAnalysis) -> bool { f.meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR != 0 || self.constructed.contains(&f.fn_id) }
    /// The method that a call by this name most likely reaches, and the getter behind a property.
    pub(super) fn method(&self, prep: &PreparedModule<'_>, atom: u16) -> Option<u32> { if let Held::Likely(f) = self.by_name(prep, atom) { Some(f) } else { None } }
    pub(super) fn getter(&self, atom: u16) -> Option<u32> { self.getters.get(&atom).filter(|all| all.len() == 1).and_then(|all| all.first().copied()) }
    pub(super) fn is_exported(&self, atom: u16) -> bool { self.exported.contains(&atom) }
    /// The same as `passed_on` when the place of such a variable is fixed.
    pub(super) fn passed_on(&self, f: &FuncAnalysis) -> Option<(Source, Option<Source>)> {
        let fixed = |s: Source| match s {
            Source::Variable(k, at) => if let Held::Boxed(b) = self.captured(Held::Closure(f.fn_id), k) { self.has(b, at) } else { false },
            _ => true,
        };
        passed_on(f).filter(|&(of, key)| fixed(of) && key.is_none_or(fixed))
    }
    fn has(&self, mut b: usize, at: u16) -> bool {
        while self.same[b] != b { b = self.same[b]; }
        !self.loose[b] && at < self.full[b]
    }
    /// The kind of the typed arrays that `web` of `body` most likely holds.
    pub(super) fn view(&self, prep: &PreparedModule<'_>, body: &Body, webs: &Webs, web: usize) -> Option<u8> { if let Held::View(k) = self.guess.as_ref()?.of(prep, body, webs, web, 0) { Some(k) } else { None } }
    fn unknown(&self) -> Held { if self.hopeful { Held::Nothing } else { Held::Anything } }
    /// What a property with this name most likely holds.
    pub(super) fn by_name(&self, prep: &PreparedModule<'_>, atom: u16) -> Held {
        match self.named.get(&atom) {
            Some(&v) if self.hopeful => v,
            Some(v) => v.likely().map_or(Held::Anything, Held::Likely),
            None if !self.settled => Held::Nothing,
            None => calls::named(prep, atom).filter(|_| !calls::is_builtin(prep, atom)).and_then(|name| prep.unique_fn_by_name.get(name)).map_or(if self.hopeful && view_kind(prep, atom).is_none() { Held::Nothing } else { Held::Read(atom) }, |&f| Held::Likely(f)),
        }
    }
    fn name(&mut self, atom: u16, v: Held) {
        let v = if self.hopeful && matches!(v, Held::Boxed(_)) { Held::Anything } else { v };
        if (self.hopeful && v == Held::Anything) || v.likely().is_some() || matches!(v, Held::View(_)) {
            let old = self.named.get(&atom).copied().unwrap_or_default();
            let new = self.meet(old, v);
            self.changed |= self.named.insert(atom, new) != Some(new);
        }
    }
    fn meet(&mut self, a: Held, b: Held) -> Held {
        match (a, b) {
            (Held::Nothing, x) | (x, Held::Nothing) => x,
            (Held::Boxed(x), Held::Boxed(y)) => {
                let (x, y) = (find(&mut self.same, x), find(&mut self.same, y));
                if x != y {
                    self.same[y] = x;
                    self.full[x] = self.full[x].min(self.full[y]);
                    self.changed = true;
                    if self.loose[x] || self.loose[y] { self.lose(Held::Boxed(x)); }
                    for ((_, k), v) in self.boxes.clone().range((y, 0)..=(y, u16::MAX)) { self.fill(x, *k, *v); }
                }
                Held::Boxed(x)
            }
            (x, y) if x == y => x,
            // One of them is as good a guess.
            (Held::View(_), Held::View(_)) => a,
            // `Object.is ? Object.is : is`
            (Held::Read(atom), x) | (x, Held::Read(atom)) if self.builtins.contains(&atom) && x.closure().is_some() => { self.lose(x); Held::Read(atom) }
            (x, y) if x.likely().is_some() && x.likely() == y.likely() => x.closure().and(y.closure()).map_or(Held::Likely(x.likely().unwrap()), Held::Closure),
            _ => { self.lose(a); self.lose(b); Held::Anything }
        }
    }
    fn lose(&mut self, v: Held) {
        if self.hopeful { return; }
        if let Some(f) = v.likely() { self.shared.insert(f); }
        let Held::Boxed(b) = v else { return };
        let b = find(&mut self.same, b);
        if std::mem::replace(&mut self.loose[b], true) { return; }
        self.changed = true;
        for v in self.boxes.clone().range((b, 0)..=(b, u16::MAX)).map(|(_, v)| *v) { self.lose(v); }
    }
    fn step(&mut self, prep: &PreparedModule<'_>, lean: &BTreeSet<u32>, fa: &FuncAnalysis, i: usize, w: &Webs, values: &mut [Held]) -> bool {
        let id = fa.fn_id;
        let op = fa.insts[i].op;
        let get = |r: u8, values: &[Held]| w.input[i].get(&r).map_or(Held::Nothing, |&web| values[web]);
        let param = |r: u8| w.input[i].get(&r).filter(|&&web| u16::from(r) < fa.meta.num_params && w.input[0].get(&r) == Some(&web) && w.defs[web] == [usize::MAX]).map(|_| r);
        let put = |t: &mut Self, r: u8, v: Held, values: &mut [Held]| {
            let web = w.output[i][&r];
            let new = t.meet(values[web], v);
            t.changed |= new != values[web];
            values[web] = new;
        };
        match op {
            Op::LoadUndef(_) => {}
            Op::Mov { dst, src } => { let v = get(src, values); put(self, dst, v, values); }
            Op::NewClosure { dst, fn_id, .. } => put(self, dst, Held::Closure(u32::from(fn_id)), values),
            Op::NewClosure1 { dst, fn_id, uv } => {
                self.given(u32::from(fn_id), 0, param(uv));
                self.capture(u32::from(fn_id), 0, get(uv, values));
                put(self, dst, Held::Closure(u32::from(fn_id)), values);
            }
            Op::SetClosureUpval { cl, idx, val } => {
                let made = fa.insts[..i].iter().rev().take_while(|p| !fa.cfg_label_pcs.contains(&(p.pc + p.len)))
                    .find(|p| op_use_def(p.op, fa.meta.num_regs).1.contains(cl)).map(|p| p.op);
                let f = match (made, get(cl, values)) {
                    (Some(Op::NewClosure { fn_id, .. }), _) => u32::from(fn_id),
                    (_, Held::Nothing) => return true,
                    (_, held) => { let Some(f) = held.closure() else { return false }; f }
                };
                self.given(f, idx, param(val));
                self.capture(f, idx, get(val, values));
            }
            Op::Ret(r) => {
                let v = get(r, values);
                self.lose(v);
                let old = self.returned.get(&id).copied().unwrap_or_default();
                let new = self.meet(old, v);
                self.changed |= self.returned.insert(id, new).unwrap_or_default() != new;
            }
            Op::GetUpval { dst, idx } => { let v = self.upvals.get(&(id, idx)).copied().unwrap_or_default(); put(self, dst, v, values); }
            Op::GetUpvals { dst, start, count } => for k in 0..count {
                let v = self.upvals.get(&(id, start + k)).copied().unwrap_or_default();
                put(self, dst + k, v, values);
            },
            Op::NewCell { dst, src } => {
                let c = self.made[&(id, fa.insts[i].pc)];
                self.fill(c, 0, get(src, values));
                put(self, dst, Held::Boxed(c), values);
            }
            Op::NewArray { dst, .. } | Op::NewArrayWithBuffer { dst, .. } => {
                let v = self.made.get(&(id, fa.insts[i].pc)).map_or(Held::Anything, |&c| Held::Boxed(c));
                put(self, dst, v, values);
            }
            Op::PutById { obj, val, atom, .. } => {
                let v = get(val, values);
                self.lose(get(obj, values));
                self.lose(v);
                self.name(atom, v);
            }
            Op::PutOwnBySlot { obj, slot, val } => {
                let v = get(val, values);
                self.lose(get(obj, values));
                self.lose(v);
                if let &[d] = w.defs[w.input[i][&obj]].as_slice() && let Some(Op::NewObjectWithBuffer { tid, .. }) = fa.insts.get(d).map(|d| d.op)
                    && let Some(&(sid, _)) = prep.view.obj_template(tid).as_ref().and_then(|t| t.get(usize::from(slot))) && let Ok(atom) = u16::try_from(sid) {
                    // An export is what its getter gives.
                    let export = if self.exports.contains(&(id, i)) { v.closure() } else { None };
                    if export.is_some() { self.exported.insert(atom); }
                    self.name(atom, export.map_or(v, |f| self.returned.get(&f).copied().unwrap_or_default()));
                }
            }
            Op::DefineOwn { obj, key, val, flags } => {
                let v = get(val, values);
                for r in [obj, key, val] { self.lose(get(r, values)); }
                if let &[d] = w.defs[w.input[i][&key]].as_slice() && let Some(Op::LoadStr { sid, .. }) = fa.insts.get(d).map(|d| d.op) && let Ok(atom) = u16::try_from(sid) {
                    match (flags & 3, v) {
                        (0, _) => self.name(atom, v),
                        (1, _) if let Some(f) = v.closure() => self.changed |= self.getters.entry(atom).or_default().insert(f),
                        _ => {}
                    }
                }
            }
            Op::GetById { dst, obj, atom, .. } => {
                self.lose(get(obj, values));
                let v = self.by_name(prep, atom);
                put(self, dst, v, values);
            }
            Op::GetGlobalById { dst, atom, .. } if self.hopeful => { let v = self.by_name(prep, atom); put(self, dst, v, values); }
            Op::StoreCell { cell, val } => self.store(get(cell, values), 0, get(val, values)),
            Op::PutByIdx { obj, val, idx } => self.store(get(obj, values), idx, get(val, values)),
            Op::ArrayPush { arr, val } => {
                let v = get(val, values);
                let Some(&(k, times)) = self.pushed.get(&(id, i)) else { self.lose(get(arr, values)); self.lose(v); return true };
                for n in 0..times {
                    // Each round of a loop makes its own box.
                    let v = match w.defs[w.input[i][&val]].as_slice() {
                        &[at] if times > 1 && at + 1 == i => self.made.get(&(id, fa.insts[at].pc)).map_or(v, |b| Held::Boxed(b + n)),
                        _ => v,
                    };
                    self.store(get(arr, values), k + n as u16, v);
                }
            }
            Op::LoadCell { dst, cell } => { let v = self.load(get(cell, values), 0); put(self, dst, v, values); }
            Op::GetByIdx { dst, obj, idx } => {
                let from = get(obj, values);
                let v = self.load(from, idx);
                if let (Some(f), Held::Boxed(b)) = (v.closure(), from) && idx >= self.full[find(&mut self.same, b)] {
                    self.changed |= self.listed.insert(f);
                }
                put(self, dst, v, values);
            }
            _ => {
                if self.hopeful { self.pass(prep, op, |r| get(r, values)); }
                if let Op::Construct { base, .. } = op && let Some(f) = get(base, values).likely() { self.constructed.insert(f); }
                let parts = call_parts(op);
                let callee = parts.as_ref().and_then(|(callee, this, args, _)| callee.filter(|c| *this != Some(*c) && !args.contains(c)));
                let known = callee.and_then(|r| get(r, values).closure());
                let direct = known.filter(|f| lean.contains(&id) && lean.contains(f) && prep.analyses[*f as usize].as_ref().is_some_and(is_direct));
                match direct { Some(f) => self.calls.insert((id, fa.insts[i].pc), f), None => self.calls.remove(&(id, fa.insts[i].pc)) };
                for r in op_use_def(op, fa.meta.num_regs).0.iter().filter(|&r| direct.is_none() || callee != Some(r)) { self.lose(get(r, values)); }
                let result = match (known, parts) {
                    (Some(f), Some((_, _, args, _))) => { let args = args.iter().map(|&r| get(r, values)).collect(); self.call((id, fa.insts[i].pc), f, args) }
                    _ => self.unknown(),
                };
                let result = view_of(prep, fa, w, i, |r| get(r, values)).filter(|_| self.hopeful).unwrap_or(result);
                let defs: Vec<u8> = w.output[i].keys().copied().collect();
                for r in defs { put(self, r, result, values); }
                if let Op::IterNext { dst, .. } = op && !self.hopeful {
                    let web = w.input[i][&dst];
                    self.changed |= values[web] != Held::Anything;
                    values[web] = Held::Anything;
                }
            }
        }
        true
    }
    /// The function that `op` most likely calls gets its arguments.
    fn pass(&mut self, prep: &PreparedModule<'_>, op: Op, get: impl Fn(u8) -> Held) {
        let (callee, args) = match (op, call_parts(op)) {
            (Op::Construct { base, argc, .. }, _) => (get(base), (0..argc).map(|k| base + 2 + k).collect()),
            (Op::CallProp0 { atom, .. } | Op::CallProp1 { atom, .. } | Op::CallProp2 { atom, .. }, Some((_, _, args, _))) => (self.by_name(prep, atom), args),
            (_, Some((Some(callee), _, args, _))) => (get(callee), args),
            _ => return,
        };
        let Some(f) = callee.likely() else { return };
        for (n, r) in args.into_iter().enumerate() {
            let old = self.params.get(&(f, n as u8)).copied().unwrap_or_default();
            let new = self.meet(old, get(r));
            self.changed |= new != old;
            self.params.insert((f, n as u8), new);
        }
    }
    fn given(&mut self, f: u32, idx: u8, param: Option<u8>) { self.given.entry((f, idx)).and_modify(|p| if *p != param { *p = None }).or_insert(param); }
    /// The call at `at` passes `args` to `f`.
    fn call(&mut self, at: (u32, usize), f: u32, args: Vec<Held>) -> Held {
        if let Some(&Held::Closure(g)) = self.returned.get(&f) && self.maker.get(&g) == Some(&Some(f)) {
            let k = *self.sites.entry(at).or_insert(self.passed.len());
            if k == self.passed.len() { self.passed.push(vec![Held::Nothing; args.len()]); }
            for (n, v) in args.into_iter().enumerate() {
                let new = self.meet(self.passed[k][n], v);
                self.changed |= std::mem::replace(&mut self.passed[k][n], new) != new;
            }
        }
        self.result(at, Held::Closure(f))
    }
    /// What the call of `callee` at `at` gives.
    fn result(&self, at: (u32, usize), callee: Held) -> Held {
        let Some(f) = callee.closure().filter(|&f| self.is_sure(f)) else { return self.unknown() };
        match (self.returned.get(&f).copied().unwrap_or_default(), self.sites.get(&at)) {
            (Held::Closure(g), Some(&k)) if self.maker.get(&g) == Some(&Some(f)) => Held::Made(g, k),
            (v, _) if v == Held::Nothing || v.closure().is_some() || self.hopeful => v,
            _ => Held::Anything,
        }
    }
    /// The variable `idx` that `closure` has captured.
    pub(super) fn captured(&self, closure: Held, idx: u8) -> Held {
        let Some(f) = closure.closure() else { return self.unknown() };
        if let (Held::Made(_, k), Some(&Some(param))) = (closure, self.given.get(&(f, idx))) { return self.passed[k].get(usize::from(param)).copied().unwrap_or_default(); }
        self.upvals.get(&(f, idx)).copied().unwrap_or(self.unknown())
    }
    /// The only function that `web` of `body` can hold.
    pub(super) fn of(&self, prep: &PreparedModule<'_>, body: &Body, webs: &Webs, web: usize, depth: usize) -> Held {
        if depth > 8 { return Held::Anything; }
        let mut held = Held::Nothing;
        for &i in &webs.defs[web] {
            if i == usize::MAX && !self.hopeful { return Held::Anything; }
            let upval = |idx: u8| self.captured(body.copies[body.of[i]].closure, idx);
            let v = if i == usize::MAX { self.params.get(&(body.fa.fn_id, webs.regs[web])).copied().unwrap_or_default() } else if self.hopeful && let Some(v) = view_of(prep, &body.fa, webs, i, |r| self.of(prep, body, webs, webs.input[i][&r], depth + 1)) { v } else { match body.fa.insts[i].op {
                Op::NewClosure { fn_id, .. } | Op::NewClosure1 { fn_id, .. } => Held::Closure(u32::from(fn_id)),
                Op::Mov { src, .. } => if webs.input[i][&src] == web { Held::Nothing } else { self.of(prep, body, webs, webs.input[i][&src], depth + 1) },
                Op::GetUpval { idx, .. } => upval(idx),
                Op::GetByIdx { idx, .. } if body.forms.get(&i) == Some(&Form::Captured) => upval(idx as u8),
                Op::GetUpvals { dst, start, .. } => upval(start + webs.regs[web] - dst),
                Op::LoadCell { cell, .. } => self.load(self.of(prep, body, webs, webs.input[i][&cell], depth + 1), 0),
                Op::GetByIdx { obj, idx, .. } => self.load(self.of(prep, body, webs, webs.input[i][&obj], depth + 1), idx),
                Op::GetById { atom, .. } | Op::GetGlobalById { atom, .. } => self.by_name(prep, atom),
                Op::LoadUndef(_) => Held::Nothing,
                Op::NewCell { .. } | Op::NewArray { .. } | Op::NewArrayWithBuffer { .. } => self.made.get(&(body.origin(i), body.at[i])).map_or(Held::Anything, |&c| Held::Boxed(c)),
                op if let Some((callee, _, _, _)) = call_parts(op) => {
                    let through = match op { Op::CallProp0 { obj, atom, .. } | Op::CallProp1 { obj, atom, .. } | Op::CallProp2 { obj, atom, .. } => (calls::named(prep, atom) == Some(b"call")).then_some(obj), _ => None };
                    let v = callee.or(through).map_or(Held::Anything, |r| self.result((body.origin(i), body.at[i]), self.of(prep, body, webs, webs.input[i][&r], depth + 1)));
                    // The function can have a `call` of its own.
                    if through.is_some() { v.likely().map_or(Held::Anything, Held::Likely) } else { v }
                }
                _ => self.unknown(),
            } };
            held = match (held, v) {
                (Held::Nothing, v) | (v, Held::Nothing) => v,
                (a, b) if a == b => a,
                (a @ Held::View(_), Held::View(_)) => a,
                (Held::Read(atom), x) | (x, Held::Read(atom)) if self.builtins.contains(&atom) && x.closure().is_some() => Held::Read(atom),
                // One function and something else: the function is the better guess.
                (a, b) => match (a.likely(), b.likely()) {
                    (Some(f), Some(g)) if f == g => if a.closure().and(b.closure()).is_some() { Held::Closure(f) } else { Held::Likely(f) },
                    (Some(f), None) | (None, Some(f)) if [a, b].iter().any(|v| matches!(v, Held::Anything | Held::Read(_))) => Held::Likely(f),
                    _ => return Held::Anything,
                },
            };
        }
        held
    }
    /// Does `web` hold an array of variables with an element `idx`, once it is made?
    pub(super) fn variable(&self, prep: &PreparedModule<'_>, body: &Body, webs: &Webs, web: usize, idx: u16) -> bool {
        if let Held::Boxed(b) = self.of(prep, body, webs, web, 0) { self.has(b, idx) } else { false }
    }
    pub(super) fn is_sure(&self, f: u32) -> bool { !self.listed.contains(&f) }
    /// The function that the call at `at` can only reach.
    pub(super) fn called(&self, at: (u32, usize)) -> Option<u32> { self.calls.get(&at).copied().filter(|&f| self.is_sure(f)) }
    /// Does nothing but such calls reach `f`?
    pub(super) fn is_private(&self, f: u32) -> bool { self.settled && self.is_sure(f) && !self.shared.contains(&f) }
    /// Number of direct call sites for a private function, or `usize::MAX` if anything else can reach it.
    pub(super) fn call_sites(&self, f: u32) -> usize { if self.is_private(f) { self.calls.values().filter(|&&t| t == f).count() } else { usize::MAX } }
    /// Does `f` have only one direct call site in the whole module, and nothing else can reach it?
    pub(super) fn is_only_once(&self, f: u32) -> bool { self.call_sites(f) == 1 }
    pub(super) fn sure(&self, prep: &PreparedModule<'_>, body: &Body, webs: &Webs, web: usize) -> Option<u32> { self.of(prep, body, webs, web, 0).closure().filter(|&id| self.is_sure(id)) }
    fn capture(&mut self, f: u32, idx: u8, v: Held) {
        let old = self.upvals.get(&(f, idx)).copied().unwrap_or_default();
        let new = self.meet(old, v);
        self.changed |= new != old;
        self.upvals.insert((f, idx), new);
    }
    fn store(&mut self, to: Held, k: u16, v: Held) {
        match to {
            Held::Boxed(b) => self.fill(b, k, v),
            Held::Nothing => {}
            _ => self.lose(v),
        }
    }
    pub(super) fn load(&self, from: Held, k: u16) -> Held {
        let Held::Boxed(mut b) = from else { return if from == Held::Nothing { from } else { self.unknown() } };
        while self.same[b] != b { b = self.same[b]; }
        if self.loose[b] { Held::Anything } else { self.boxes.get(&(b, k)).copied().unwrap_or_default() }
    }
    fn fill(&mut self, b: usize, k: u16, v: Held) {
        let b = find(&mut self.same, b);
        if self.loose[b] { return self.lose(v); }
        let old = self.boxes.get(&(b, k)).copied().unwrap_or_default();
        let new = self.meet(old, v);
        self.changed |= new != old;
        self.boxes.insert((find(&mut self.same, b), k), new);
    }
}
