//! What each bytecode instruction does to types.

use super::heap::*;
use super::plan::{Event, Missing};
use super::solve::{Args, At, Func, Solver};
use super::state::{Cmp, Cond, State};
use super::types::*;
use crate::analyze::DecodedOp::{self, *};
use ibex_bc::LiteralConst;
use std::collections::BTreeSet;
use std::rc::Rc;

const I32: (i64, i64) = (i32::MIN as i64, i32::MAX as i64);

impl Solver<'_> {
    /// Interpret context `id` from its entry to a fixpoint over its blocks.
    pub(super) fn interpret(&mut self, id: u32) {
        let funcs = self.funcs.clone();
        let c = &self.ctxs[id as usize];
        let f = &funcs[c.fn_id as usize];
        let n = usize::from(f.fa.meta.num_regs);
        let mut st = State::new(n, self.undef);
        for (r, &a) in c.args.iter().enumerate().take(usize::from(f.fa.meta.num_params).min(n)) {
            st.regs[r] = a;
        }
        let this = self.types.get(c.this).objs.first().copied().unwrap_or(u32::MAX);
        if let Some(l) = &c.entry {
            st.locals.insert(this & !LOCAL, l.clone());
        }
        let mut at = At { cx: id, f: c.fn_id, pc: 0, time: c.first.clone(), exact: false, certain: false, owner: u32::MAX };
        if c.entry.is_some() {
            at.owner = this & !LOCAL;
        }
        self.ctxs[id as usize].blocks = vec![None; f.cfg.blocks.len()];
        self.ctxs[id as usize].blocks[0] = Some(st);
        let mut visits = vec![0u32; f.cfg.blocks.len()];
        let mut todo = BTreeSet::from([(f.cfg.rank[0], 0)]);
        while let Some((_, b)) = todo.pop_first() {
            if self.failed() {
                return;
            }
            visits[b] += 1;
            for (s, st) in self.block(&mut at, f, b) {
                if self.flow(&mut at, f, s, st, visits[s] > 2) {
                    todo.insert((f.cfg.rank[s], s));
                }
            }
        }
    }

    /// Join `st` into the entry of block `b`; whether that changed it.
    fn flow(&mut self, at: &mut At, f: &Func, b: usize, mut st: State, widen: bool) -> bool {
        self.place(at, f, b, f.cfg.blocks[b].start);
        let Some(mut old) = self.ctxs[at.cx as usize].blocks[b].take() else {
            self.ctxs[at.cx as usize].blocks[b] = Some(st);
            return true;
        };
        let before = old.clone();
        for o in old.locals.keys().copied().collect::<Vec<_>>() {
            if !st.locals.contains_key(&o) {
                self.publish_obj(at, &mut old, o);
            }
        }
        for o in st.locals.keys().copied().collect::<Vec<_>>() {
            if !old.locals.contains_key(&o) {
                self.publish_obj(at, &mut st, o);
            }
        }
        // Publishing one object can publish others.
        while old.locals.len() != st.locals.len() || old.locals.keys().ne(st.locals.keys()) {
            let gone: Vec<u32> = old.locals.keys().chain(st.locals.keys()).copied().filter(|o| !(old.locals.contains_key(o) && st.locals.contains_key(o))).collect();
            for o in gone {
                self.publish_obj(at, &mut old, o);
                self.publish_obj(at, &mut st, o);
            }
        }
        let rest = old.join(&mut self.types, &st, widen && f.cfg.blocks[b].header);
        for (o, n, t) in rest {
            let t = self.publish(at, &mut old, t);
            self.store(at, &mut old, o, n, t, false);
        }
        let changed = old != before;
        self.ctxs[at.cx as usize].blocks[b] = Some(old);
        changed
    }

    /// Point `at` at instruction `i` of block `b`.
    pub(crate) fn place(&self, at: &mut At, f: &Func, b: usize, i: usize) {
        let (c, block) = (&self.ctxs[at.cx as usize], &f.cfg.blocks[b]);
        at.pc = f.fa.insts[i].pc;
        at.certain = block.certain;
        at.exact = c.once.is_some() && !block.in_loop && f.fa.handlers.is_empty();
        at.time = match &c.once {
            Some(t) => Some(t.iter().copied().chain([f.cfg.order[b] + (i - block.start) as u32]).collect::<Rc<[u32]>>()),
            None => c.first.clone(),
        };
    }

    /// Interpret block `b` from its entry state; the states its successors start from.
    fn block(&mut self, at: &mut At, f: &Func, b: usize) -> Vec<(usize, State)> {
        let Some(mut st) = self.ctxs[at.cx as usize].blocks[b].clone() else { return Vec::new() };
        let block = &f.cfg.blocks[b];
        let mut out = Vec::new();
        self.place(at, f, b, block.start);
        if at.exact && at.certain {
            for ((o, n), cut) in std::mem::take(&mut st.must) {
                self.kill(o, n, at.time.clone().unwrap(), cut);
            }
        }
        let handler = f.fa.handlers.iter().find(|h| (h.try_start as usize..h.try_end as usize).contains(&at.pc)).map(|h| (f.cfg.at[&f.fa.pc_to_idx[&(h.handler_pc as usize)]], h.exc_reg));
        for i in block.start..block.end {
            self.place(at, f, b, i);
            if let Some((h, r)) = handler {
                for o in st.locals.keys().copied().collect::<Vec<_>>() {
                    self.publish_obj(at, &mut st, o);
                }
                let mut s = st.clone();
                let t = self.caught(at);
                s.set(r as u8, t);
                out.push((h, s));
            }
            let op = f.fa.insts[i].op;
            if !self.exec(at, &mut st, f, op) || self.failed() {
                return out;
            }
            if let Some(target) = op.jump_target() {
                let (t, e) = (f.cfg.at[&f.fa.pc_to_idx[&target]], block.end);
                let mut taken = st.clone();
                if self.branch(&mut taken, op, true) {
                    out.push((t, taken));
                }
                if !super::cfg::ends_flow(op) && e < f.fa.insts.len() && self.branch(&mut st, op, false) {
                    out.push((b + 1, st));
                }
                return out;
            }
        }
        if b + 1 < f.cfg.blocks.len() {
            if let Some((h, r)) = handler {
                let mut s = st.clone();
                let t = self.caught(at);
                s.set(r as u8, t);
                out.push((h, s));
            }
            out.push((b + 1, st));
        }
        out
    }

    // ---- numbers -------------------------------------------------------------------------

    /// `v` converted to a primitive: an object's own conversion functions run.
    pub(crate) fn coerce_primitive(&mut self, at: &At, st: &mut State, v: Ty) -> Ty {
        let t = self.types.get(v).clone();
        if !t.is_obj() {
            return v;
        }
        let v = self.publish(at, st, v);
        for n in [&b"valueOf"[..], b"toString"] {
            let n = self.intern(n);
            let f = self.get_of(at, st, v, n);
            for o in self.types.get(f).objs.clone() {
                if matches!(self.objs[o as usize].kind, Kind::Closure(_)) {
                    // Coercion can call a hook repeatedly, even in a straight-line expression.
                    // A second call must observe the first call’s captured stores.
                    let shared = At { exact: false, certain: false, ..at.clone() };
                    self.call_closure(&shared, st, o, v, &Args::default(), false);
                }
            }
        }
        self.types.bits(PRIM)
    }

    /// `v` converted to a number.
    pub(crate) fn coerce_number(&mut self, at: &At, st: &mut State, v: Ty) -> Ty {
        let v = self.coerce_primitive(at, st, v);
        let t = self.types.get(v).clone();
        let mut r = self.types.keep(v, NUM | BIG, false);
        let mut add = |s: &mut Self, x: Ty| r = s.types.join(r, x);
        if t.bits & BOOL != 0 {
            let x = self.types.int(i64::from(t.bits & FALSE == 0), i64::from(t.bits & TRUE != 0));
            add(self, x);
        }
        if t.bits & NULL != 0 {
            let x = self.types.int(0, 0);
            add(self, x);
        }
        if t.bits & UNDEF != 0 {
            let x = self.types.bits(ODD);
            let x = if t.rare & UNDEF != 0 { self.types.mark_rare(x, ODD) } else { x };
            add(self, x);
        }
        if t.bits & STR != 0 {
            let x = self.types.bits(NUM);
            add(self, x);
        }
        r
    }

    /// Range of `v` converted to a 32-bit integer.
    fn int32(&mut self, at: &At, st: &mut State, v: Ty) -> (i64, i64, bool) {
        let v = self.coerce_number(at, st, v);
        let t = self.types.get(v);
        let big = t.bits & BIG != 0;
        let t = zeroed(t);
        if t.bits & DBL == 0 && t.lo >= I32.0 && t.hi <= I32.1 { (t.lo, t.hi, big) } else { (I32.0, I32.1, big) }
    }

    fn arith(&mut self, at: &At, st: &mut State, op: DecodedOp, a: Ty, b: Ty) -> Ty {
        let (pa, pb) = (self.coerce_primitive(at, st, a), self.coerce_primitive(at, st, b));
        let mut strings = NEVER;
        if matches!(op, Add { .. } | AddN { .. }) {
            let (x, y) = (self.types.get(pa).bits, self.types.get(pb).bits);
            if (x | y) & STR != 0 {
                strings = self.types.bits(STR);
                if x & !STR == 0 || y & !STR == 0 {
                    return strings;
                }
            }
        }
        let (na, nb) = (self.coerce_number(at, st, pa), self.coerce_number(at, st, pb));
        let (x, y) = (self.types.get(na).clone(), self.types.get(nb).clone());
        if x.bits == 0 || y.bits == 0 {
            return strings;
        }
        let dbl = (x.bits | y.bits) & (DBL | ODD);
        let usual = (x.bits & !x.rare | y.bits & !y.rare) & (DBL | ODD);
        let t = self.types.bits(dbl);
        let mut t = self.types.mark_rare(t, dbl & !usual);
        let (x, y) = (zeroed(&x), zeroed(&y));
        let zero = |t: &Type| t.lo <= 0 && t.hi >= 0;
        if x.bits & y.bits & INT != 0 {
            let r = match op {
                Add { .. } | AddN { .. } => self.sum(x.lo, x.hi, y.lo, y.hi),
                Sub { .. } | SubN { .. } => self.sum(x.lo, x.hi, -y.hi, -y.lo),
                Mul { .. } | MulN { .. } => {
                    let p: Vec<i128> = [x.lo, x.hi].iter().flat_map(|&p| [y.lo, y.hi].map(|q| i128::from(p) * i128::from(q))).collect();
                    let (lo, hi) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
                    let clip = |v: i128| v.clamp(-i128::from(SAFE) - 1, i128::from(SAFE) + 1) as i64;
                    let r = self.types.ints(clip(lo), clip(hi), false);
                    if (zero(&x) && y.lo < 0) || (zero(&y) && x.lo < 0) { self.maybe(r, ODD, true) } else { r }
                }
                Div { .. } | DivN { .. } => {
                    let m = x.hi.max(-x.lo);
                    let r = self.types.int(if x.lo >= 0 && y.lo >= 0 { 0 } else { -m }, m);
                    self.maybe(r, DBL | ODD, false)
                }
                _ => {
                    let m = (y.hi.max(-y.lo) - 1).max(0);
                    let r = self.types.int(if x.lo >= 0 { 0 } else { (-m).max(x.lo) }, if x.hi <= 0 { 0 } else { m.min(x.hi) });
                    if zero(&y) || x.lo < 0 { self.maybe(r, ODD, true) } else { r }
                }
            };
            t = self.types.join(t, r);
        }
        if dbl & DBL != 0 {
            // Other numbers can give an integer anywhere, and NaN.
            let r = self.types.bits(NUM);
            let r = self.types.mark_rare(r, if usual & DBL == 0 { DBL | ODD } else { 0 });
            t = self.types.join(t, r);
        }
        if (x.bits & y.bits) & BIG != 0 {
            let r = self.types.bits(BIG);
            t = self.types.join(t, r);
        }
        self.types.join(t, strings)
    }

    fn maybe(&mut self, t: Ty, bits: u16, rare: bool) -> Ty {
        let d = self.types.bits(bits);
        let d = if rare { self.types.mark_rare(d, bits) } else { d };
        self.types.join(t, d)
    }

    fn sum(&mut self, alo: i64, ahi: i64, blo: i64, bhi: i64) -> Ty {
        // Past the safe integers a step of one rounds back to the bound.
        let one = (-1..=1).contains(&blo) && (-1..=1).contains(&bhi) || (-1..=1).contains(&alo) && (-1..=1).contains(&ahi);
        let (lo, hi) = (alo + blo, ahi + bhi);
        if one { self.types.int(lo.max(-SAFE), hi.min(SAFE)) } else { self.types.ints(lo, hi, true) }
    }

    fn bitop(&mut self, at: &At, st: &mut State, op: DecodedOp, a: Ty, b: Ty) -> Ty {
        let ((alo, ahi, ba), (blo, bhi, bb)) = (self.int32(at, st, a), self.int32(at, st, b));
        let full = |v: i64| if v == 0 { 0 } else { (1i64 << (64 - v.leading_zeros())) - 1 };
        let (lo, hi) = match op {
            BitAnd { .. } if alo >= 0 && blo >= 0 => (0, ahi.min(bhi)),
            BitAnd { .. } if alo >= 0 => (0, ahi),
            BitAnd { .. } if blo >= 0 => (0, bhi),
            BitOr { .. } | BitXor { .. } if alo >= 0 && blo >= 0 => (0, full(ahi.max(bhi))),
            Shl { .. } if blo == bhi && (0..32).contains(&blo) && (alo << blo) >= I32.0 && (ahi << blo) <= I32.1 => (alo << blo, ahi << blo),
            Shr { .. } if blo == bhi && (0..32).contains(&blo) => (alo >> blo, ahi >> blo),
            Shr { .. } => (alo.min(0), ahi.max(0)),
            UShr { .. } if alo >= 0 && blo == bhi && (0..32).contains(&blo) => (0, ahi >> blo),
            UShr { .. } if blo == bhi && (0..32).contains(&blo) => (0, i64::from(u32::MAX) >> blo),
            UShr { .. } => (0, i64::from(u32::MAX)),
            _ => I32,
        };
        let t = self.types.int(lo, hi);
        if ba && bb { let b = self.types.bits(BIG); self.types.join(t, b) } else { t }
    }

    // ---- instructions --------------------------------------------------------------------

    /// Call whatever `f` can be. `None` when no call can return.
    pub(crate) fn call(&mut self, at: &At, st: &mut State, f: Ty, this: Ty, args: &Args, new: bool) -> Option<Ty> {
        let f = self.publish(at, st, f);
        let t = self.types.get(f).clone();
        let sole = t.objs.len() == 1 && t.bits & !NULLISH == 0;
        let mut r = None;
        let mut add = |s: &mut Self, x: Option<Ty>| {
            if let Some(x) = x {
                r = Some(r.map_or(x, |r| s.types.join(r, x)));
            }
        };
        let (mut this, mut args) = (this, args.clone());
        if !sole {
            this = self.publish(at, st, this);
            for a in args.list.iter_mut().chain(&mut args.rest) {
                *a = self.publish(at, st, *a);
            }
        }
        if !self.callable(f) {
            self.note(Event::Throws(Missing::Class));
        } else if t.bits & !UNK != 0 || t.objs.iter().any(|&o| !matches!(self.objs[o as usize].kind, Kind::Closure(_) | Kind::Native(_))) {
            self.note(Event::Throws(Missing::Type));
        }
        for &o in &t.objs {
            let kind = self.objs[o as usize].kind.clone();
            let x = match kind {
                Kind::Closure(fn_id) if new => self.construct(at, st, o, fn_id, &args, sole),
                Kind::Closure(_) => self.call_closure(at, st, o, this, &args, sole),
                Kind::Native(path) => {
                    self.note(Event::Native(path.clone()));
                    self.call_native(at, st, &path, this, &args, new)
                }
                _ => None,
            };
            add(self, x);
        }
        if t.bits & UNK != 0 {
            self.note(Event::Unknown);
            for a in args.list.iter().copied().chain(args.rest).chain([this]) {
                self.escape(at, st, a);
            }
            add(self, Some(self.any));
        }
        r
    }

    fn construct(&mut self, at: &At, st: &mut State, clos: u32, fn_id: u32, args: &Args, sole: bool) -> Option<Ty> {
        if self.funcs[fn_id as usize].fa.meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR != 0 {
            self.give_up("class constructor");
            return None;
        }
        let n = self.intern(b"prototype");
        let proto = self.get(at, st, clos, n, 0);
        let o = self.site(Kind::Inst(clos), at.f, at.pc, at.owner, at.time.clone().filter(|_| at.exact), "");
        let mut p = self.types.keep(proto, UNK, true);
        if self.types.get(proto).bits & PRIM != 0 {
            let op = self.native("Object.prototype");
            let op = self.types.obj(op);
            p = self.types.join(p, op);
        }
        let j = self.types.join(self.objs[o as usize].proto, p);
        if std::mem::replace(&mut self.objs[o as usize].proto, j) != j {
            self.wake_obj(o);
        }
        self.renew(at, st, o);
        self.note(Event::Make(o));
        let this = self.types.obj(o | LOCAL);
        let r = self.call_closure(at, st, clos, this, args, sole)?;
        let made = if st.locals.contains_key(&o) { this } else { self.types.obj(o) };
        let r = self.types.keep(r, UNK, true);
        Some(self.types.join(r, made))
    }

    fn literal(&mut self, c: LiteralConst) -> Ty {
        match c {
            LiteralConst::Undefined => self.undef,
            LiteralConst::Null => self.types.bits(NULL),
            LiteralConst::Bool(b) => self.types.bits(if b { TRUE } else { FALSE }),
            LiteralConst::F64(d) => self.types.number(d),
            LiteralConst::Str(s) => {
                let n = self.sid(s);
                self.types.name(n)
            }
        }
    }

    /// Run one instruction. `false` when control does not go on.
    pub(crate) fn exec(&mut self, at: &At, st: &mut State, f: &Func, op: DecodedOp) -> bool {
        let reg = |st: &State, r: u8| st.regs[r as usize];
        let list = |st: &State, base: u8, argc: u8| Args { list: (0..argc).map(|k| st.regs[usize::from(base + k)]).collect(), rest: None };
        let args = |st: &State, r: &[u8]| Args { list: r.iter().map(|&r| st.regs[r as usize]).collect(), rest: None };
        macro_rules! ret {
            ($dst:expr, $e:expr) => {{
                match $e {
                    Some(t) if t != NEVER => st.set($dst, t),
                    _ => return false,
                }
            }};
        }
        match op {
            Ret(r) => {
                let v = reg(st, r);
                self.leave(at, st, v);
                return false;
            }
            RetUndef => {
                let v = self.undef;
                self.leave(at, st, v);
                return false;
            }
            Throw(r) => {
                let v = reg(st, r);
                self.throw(at, st, v);
                return false;
            }
            ThrowError { .. } => return false,
            Mov { dst, src } => {
                if dst != src {
                    let (t, root, cond) = (reg(st, src), st.root[src as usize], st.conds[src as usize]);
                    st.set(dst, t);
                    st.root[dst as usize] = if root == dst { src } else { root };
                    st.conds[dst as usize] = cond.filter(|c| !mentions(c.0, dst));
                }
            }
            LoadUndef(d) => st.set(d, self.undef),
            LoadNull(d) => { let t = self.types.bits(NULL); st.set(d, t) }
            LoadTrue(d) => { let t = self.types.bits(TRUE); st.set(d, t) }
            LoadFalse(d) => { let t = self.types.bits(FALSE); st.set(d, t) }
            LoadZero(d) => { let t = self.types.int(0, 0); st.set(d, t) }
            LoadI8 { dst, imm } => { let t = self.types.int(imm.into(), imm.into()); st.set(dst, t) }
            LoadI32 { dst, imm } => { let t = self.types.int(imm.into(), imm.into()); st.set(dst, t) }
            LoadConstF64 { dst, idx } => {
                let t = match self.view.const_f64(idx) {
                    Some(d) => self.types.number(d),
                    None => self.types.bits(NUM),
                };
                st.set(dst, t)
            }
            LoadStr { dst, sid } => { let n = self.sid(sid); let t = self.types.name(n); st.set(dst, t) }
            LoadGlobal(d) => { let t = self.types.obj(0); st.set(d, t) }
            LoadThis(d) => {
                let t = self.ctxs[at.cx as usize].this;
                // The receiver may have become shared since the function was entered.
                let t = match State::locals_in(&self.types, t)[..] {
                    [o] if !st.locals.contains_key(&o) => super::state::rename(&mut self.types, t, o | LOCAL, o),
                    _ => t,
                };
                st.set(d, t)
            }
            Add { dst, a, b } | AddN { dst, a, b } | Sub { dst, a, b } | SubN { dst, a, b } | Mul { dst, a, b } | MulN { dst, a, b } | Div { dst, a, b } | DivN { dst, a, b } | Mod { dst, a, b } => {
                let t = self.arith(at, st, op, reg(st, a), reg(st, b));
                ret!(dst, Some(t))
            }
            AddI8N { dst, src, imm } => { let i = self.types.int(imm.into(), imm.into()); let t = self.arith(at, st, AddN { dst, a: src, b: src }, reg(st, src), i); ret!(dst, Some(t)) }
            IncDec { dst, old, delta } => {
                let i = self.types.int(delta.into(), delta.into());
                let v = self.coerce_number(at, st, reg(st, old));
                let t = self.arith(at, st, AddN { dst, a: old, b: old }, v, i);
                ret!(dst, Some(t))
            }
            IncAndJLessN { ra, .. } => {
                let i = self.types.int(1, 1);
                let t = self.arith(at, st, AddN { dst: ra, a: ra, b: ra }, reg(st, ra), i);
                ret!(ra, Some(t))
            }
            Neg { dst, src } => {
                let v = self.coerce_number(at, st, reg(st, src));
                let t = self.types.get(v).clone();
                let r = if t.bits & INT != 0 { self.types.put(Type { lo: -t.hi, hi: -t.lo, ..t.clone() }) } else { v };
                let r = if t.bits & INT != 0 && t.lo <= 0 && t.hi >= 0 { self.maybe(r, ODD, true) } else { r };
                ret!(dst, Some(r))
            }
            BitAnd { dst, a, b } | BitOr { dst, a, b } | BitXor { dst, a, b } | Shl { dst, a, b } | Shr { dst, a, b } | UShr { dst, a, b } => {
                let t = self.bitop(at, st, op, reg(st, a), reg(st, b));
                st.set(dst, t)
            }
            BitAndI8N { dst, src, imm } => { let i = self.types.int(imm.into(), imm.into()); let t = self.bitop(at, st, BitAnd { dst, a: src, b: src }, reg(st, src), i); st.set(dst, t) }
            BitAndU16N { dst, src, imm } => { let i = self.types.int(imm.into(), imm.into()); let t = self.bitop(at, st, BitAnd { dst, a: src, b: src }, reg(st, src), i); st.set(dst, t) }
            ShlI8 { dst, src, imm } => { let i = self.types.int((imm & 31).into(), (imm & 31).into()); let t = self.bitop(at, st, Shl { dst, a: src, b: src }, reg(st, src), i); st.set(dst, t) }
            ShrI8 { dst, src, imm } => { let i = self.types.int((imm & 31).into(), (imm & 31).into()); let t = self.bitop(at, st, Shr { dst, a: src, b: src }, reg(st, src), i); st.set(dst, t) }
            UShrI8 { dst, src, imm } => { let i = self.types.int((imm & 31).into(), (imm & 31).into()); let t = self.bitop(at, st, UShr { dst, a: src, b: src }, reg(st, src), i); st.set(dst, t) }
            BitNot { dst, src } => {
                let (lo, hi, big) = self.int32(at, st, reg(st, src));
                let t = self.types.int(!hi, !lo);
                let t = if big { let b = self.types.bits(BIG); self.types.join(t, b) } else { t };
                st.set(dst, t)
            }
            Not { dst, src } => {
                let cond = st.conds[src as usize].filter(|c| !mentions(c.0, dst) && !matches!(c.0, Cond::TypeName(_))).map(|(c, n)| (c, !n));
                let cond = cond.or((dst != src).then_some((Cond::Truthy(src), true)));
                let t = self.types.bits(BOOL);
                st.set(dst, t);
                st.conds[dst as usize] = cond;
            }
            TypeOf { dst, src } => {
                // Keep the result even when a following load reuses the source register.
                let ty = self.types.get(reg(st, src));
                let bits = ty.bits;
                let obj = ty.is_obj();
                let kinds = [(UNDEF, "undefined"), (NULL, "object"), (BOOL, "boolean"), (NUM, "number"),
                    (STR, "string"), (SYM, "symbol"), (BIG, "bigint"), (UNK, "function")];
                let names = kinds.into_iter()
                    .filter(|(mask, _)| bits & mask != 0 || (obj && matches!(*mask, NULL | UNK)))
                    .map(|(_, name)| self.intern(name.as_bytes())).collect();
                let t = self.types.names(names);
                st.set(dst, t);
                if dst != src {
                    st.conds[dst as usize] = Some((Cond::TypeName(src), false));
                }
            }
            Eq { dst, a, b } | Neq { dst, a, b } | StrictEq { dst, a, b } | StrictNeq { dst, a, b } => {
                let strict = matches!(op, StrictEq { .. } | StrictNeq { .. });
                let not = matches!(op, Neq { .. } | StrictNeq { .. });
                if !strict {
                    let (x, y) = (self.types.get(reg(st, a)).clone(), self.types.get(reg(st, b)).clone());
                    for (p, q, v) in [(&x, &y, a), (&y, &x, b)] {
                        if p.is_obj() && q.bits & PRIM & !NULLISH != 0 {
                            self.coerce_primitive(at, st, reg(st, v));
                        }
                    }
                }
                let cond = self.typeof_test(st, a, b).unwrap_or(Cond::Cmp(Cmp::Eq { strict }, a, b));
                let truth = self.same_string(st, a, b);
                let t = self.types.bits(match truth { Some(v) if v != not => TRUE, Some(_) => FALSE, None => BOOL });
                st.set(dst, t);
                st.conds[dst as usize] = (!mentions(cond, dst)).then_some((cond, not));
            }
            Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b } => {
                self.coerce_primitive(at, st, reg(st, a));
                self.coerce_primitive(at, st, reg(st, b));
                let c = match op { Lt { .. } => Cmp::Lt, Le { .. } => Cmp::Le, Gt { .. } => Cmp::Gt, _ => Cmp::Ge };
                let t = self.types.bits(BOOL);
                st.set(dst, t);
                st.conds[dst as usize] = (dst != a && dst != b).then_some((Cond::Cmp(c, a, b), false));
            }
            JLess { a, b, .. } => {
                self.coerce_primitive(at, st, reg(st, a));
                self.coerce_primitive(at, st, reg(st, b));
            }
            Jmp { .. } | Jmp32 { .. } | JTrue { .. } | JFalse { .. } | JLessN { .. } | JLeN { .. } | JStrictEq { .. } | JStrictNeq { .. } | JStrictEqI8 { .. } | JStrictNeqI8 { .. } | JTypeOf { .. } | JNullish { .. }
            | JNotNullish { .. } | RequireObject { .. } | IterClose { .. } => {}
            NewObject { dst, .. } => {
                let o = self.fresh(at, st, Kind::Literal, "Object.prototype");
                let t = self.types.obj(o | LOCAL);
                st.set(dst, t)
            }
            NewObjectWithProto { .. } => { self.give_up("class or __proto__ literal"); return false }
            NewObjectWithBuffer { dst, tid } => {
                let o = self.fresh(at, st, Kind::Literal, "Object.prototype");
                for (sid, c) in self.view.obj_template(tid).unwrap_or_default() {
                    let (n, t) = (self.sid(sid), self.literal(c));
                    st.locals.get_mut(&o).unwrap().fields.push((n, t));
                }
                let t = self.types.obj(o | LOCAL);
                st.set(dst, t)
            }
            PutOwnBySlot { obj, slot, val } => {
                let (o, v) = (reg(st, obj), reg(st, val));
                let field = match self.types.get(o).objs[..] {
                    [o] if o & LOCAL != 0 => st.locals.get_mut(&(o & !LOCAL)).and_then(|l| l.fields.get_mut(usize::from(slot))),
                    _ => None,
                };
                match field {
                    Some(f) => f.1 = v,
                    None => { self.give_up("slot store"); return false }
                }
            }
            GetById { dst, obj, atom, .. } => { let n = self.sid(atom.into()); let t = self.get_of(at, st, reg(st, obj), n); ret!(dst, Some(t)) }
            GetLength { dst, obj } => { let n = self.intern(b"length"); let t = self.get_of(at, st, reg(st, obj), n); ret!(dst, Some(t)) }
            PutById { obj, val, atom, .. } => { let n = self.sid(atom.into()); self.put(at, st, reg(st, obj), n, reg(st, val)) }
            GetGlobalById { dst, atom, .. } => { let n = self.sid(atom.into()); let t = self.global(at, st, n); ret!(dst, Some(t)) }
            PutGlobalById { val, atom, .. } => { let (n, g) = (self.sid(atom.into()), self.types.obj(0)); self.put(at, st, g, n, reg(st, val)) }
            GetByVal { dst, obj, key } => { let t = self.get_key(at, st, reg(st, obj), reg(st, key)); ret!(dst, Some(t)) }
            GetByIdx { dst, obj, .. } => { let t = self.get_elem(at, st, reg(st, obj)); ret!(dst, Some(t)) }
            PutByVal { obj, key, val } => {
                // `to[k] = from[k]` copies property by property.
                let names = match &self.types.get(reg(st, key)).strs { Strs::Of(n) if self.types.get(reg(st, key)).bits == STR => Some(n.clone()), _ => None };
                let from = f.fa.pc_to_idx[&at.pc].checked_sub(1).and_then(|i| match f.fa.insts[i].op {
                    GetByVal { dst, obj, key: k } if dst == val && k == key && obj != dst => Some(obj),
                    _ => None,
                });
                match (names, from) {
                    (Some(names), Some(from)) => {
                        for n in names {
                            let v = self.get_of(at, st, reg(st, from), n);
                            if v != NEVER {
                                self.put_weak(at, st, reg(st, obj), n, v);
                            }
                        }
                    }
                    _ => self.put_key(at, st, reg(st, obj), reg(st, key), reg(st, val)),
                }
            }
            PutByIdx { obj, val, .. } => self.put_elem(at, st, reg(st, obj), reg(st, val)),
            NewArray { dst, .. } | NewArrayWithBuffer { dst, .. } => {
                let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                if let NewArrayWithBuffer { tid, .. } = op {
                    for c in self.view.arr_template(tid).unwrap_or_default() {
                        let t = self.literal(c);
                        let l = st.locals.get_mut(&o).unwrap();
                        l.elems = Ty0(self.types.join(l.elems.0, t));
                    }
                }
                let t = self.types.obj(o | LOCAL);
                st.set(dst, t)
            }
            ArrayPush { arr, val } => self.put_elem(at, st, reg(st, arr), reg(st, val)),
            DeleteById { dst, .. } => { let t = self.types.bits(BOOL); st.set(dst, t) }
            DeleteByVal { dst, obj, key } => {
                // Elements read as `undefined` afterwards, as they already may.
                let k = self.types.get(reg(st, key)).clone();
                if k.bits & (STR | SYM) != 0 || k.is_obj() {
                    match k.strs {
                        Strs::Of(names) if !k.is_obj() => {
                            for n in names {
                                if self.deleted.insert(n) { self.wake_all() }
                            }
                        }
                        _ => {
                            let objs = self.types.get(reg(st, obj)).objs.clone();
                            for o in objs {
                                self.publish_obj(at, st, o & !LOCAL);
                                let names: Vec<u32> = self.objs[(o & !LOCAL) as usize].props.keys().copied().collect();
                                for n in names {
                                    if self.deleted.insert(n) { self.wake_all() }
                                }
                            }
                        }
                    }
                }
                let t = self.types.bits(BOOL);
                st.set(dst, t)
            }
            NewClosure { dst, fn_id, nuv } => {
                let c = self.closure(fn_id.into(), at.f, at.pc, at.time.clone().filter(|_| at.exact), &vec![NEVER; nuv.into()]);
                self.start_closure(at, st, c, usize::from(nuv));
                let t = self.types.obj(c | LOCAL);
                st.set(dst, t)
            }
            NewClosure1 { dst, fn_id, uv } => {
                let v = reg(st, uv);
                let c = self.closure(fn_id.into(), at.f, at.pc, at.time.clone().filter(|_| at.exact), &[NEVER]);
                self.start_closure(at, st, c, 1);
                // An older closure of this site may have been in `uv`.
                let v = match State::locals_in(&self.types, v).contains(&c) { true => super::state::rename(&mut self.types, v, c | LOCAL, c), false => v };
                st.locals.get_mut(&c).unwrap().upvals[0] = v;
                let t = self.types.obj(c | LOCAL);
                st.set(dst, t)
            }
            SetClosureUpval { cl, idx, val } => {
                let v = reg(st, val);
                let o = self.types.get(reg(st, cl)).objs.clone();
                match o[..] {
                    [o] if o & LOCAL != 0 => {
                        let u = &mut st.locals.get_mut(&(o & !LOCAL)).unwrap().upvals;
                        if u.len() <= usize::from(idx) { u.resize(usize::from(idx) + 1, NEVER) }
                        u[usize::from(idx)] = v;
                    }
                    _ => {
                        let v = self.publish(at, st, v);
                        for o in o {
                            let u = &mut self.objs[(o & !LOCAL) as usize].upvals;
                            if u.len() <= usize::from(idx) { u.resize(usize::from(idx) + 1, NEVER) }
                            let j = self.types.join(u[usize::from(idx)], v);
                            if std::mem::replace(&mut u[usize::from(idx)], j) != j { self.wake_obj(o & !LOCAL) }
                        }
                    }
                }
            }
            GetUpval { dst, idx } => { let t = self.upval(at, idx); ret!(dst, Some(t)) }
            GetUpvals { dst, start, count } => {
                for k in 0..count {
                    let t = self.upval(at, start + k);
                    ret!(dst + k, Some(t))
                }
            }
            NewCell { dst, src } => {
                let v = reg(st, src);
                let o = self.fresh(at, st, Kind::Cell, "");
                let v = match State::locals_in(&self.types, v).contains(&o) { true => super::state::rename(&mut self.types, v, o | LOCAL, o), false => v };
                st.locals.get_mut(&o).unwrap().cell = Ty0(v);
                let t = self.types.obj(o | LOCAL);
                st.set(dst, t)
            }
            LoadCell { dst, cell } => { let t = self.load_cell(at, st, reg(st, cell)); ret!(dst, Some(t)) }
            StoreCell { cell, val } => self.store_cell(at, st, reg(st, cell), reg(st, val)),
            Call { dst, base, argc } => { let a = list(st, base + 2, argc); let r = self.call(at, st, reg(st, base), reg(st, base + 1), &a, false); ret!(dst, r) }
            Construct { dst, base, argc } => { let a = list(st, base + 2, argc); let r = self.call(at, st, reg(st, base), self.undef, &a, true); ret!(dst, r) }
            Call0 { dst, callee } => { let r = self.call(at, st, reg(st, callee), self.undef, &Args::default(), false); ret!(dst, r) }
            Call1 { dst, callee, a0 } => { let a = args(st, &[a0]); let r = self.call(at, st, reg(st, callee), self.undef, &a, false); ret!(dst, r) }
            Call2 { dst, callee, a0, a1 } => { let a = args(st, &[a0, a1]); let r = self.call(at, st, reg(st, callee), self.undef, &a, false); ret!(dst, r) }
            Call3 { dst, callee, a0, a1, a2 } => { let a = args(st, &[a0, a1, a2]); let r = self.call(at, st, reg(st, callee), self.undef, &a, false); ret!(dst, r) }
            CallThis0 { dst, callee, this_r } => { let r = self.call(at, st, reg(st, callee), reg(st, this_r), &Args::default(), false); ret!(dst, r) }
            CallThis1 { dst, callee, this_r, a0 } => { let a = args(st, &[a0]); let r = self.call(at, st, reg(st, callee), reg(st, this_r), &a, false); ret!(dst, r) }
            CallThis2 { dst, callee, this_r, a0, a1 } => { let a = args(st, &[a0, a1]); let r = self.call(at, st, reg(st, callee), reg(st, this_r), &a, false); ret!(dst, r) }
            CallProp0 { dst, obj, atom, .. } => { let r = self.call_prop(at, st, obj, atom, &Args::default()); ret!(dst, r) }
            CallProp1 { dst, obj, a0, atom, .. } => { let a = args(st, &[a0]); let r = self.call_prop(at, st, obj, atom, &a); ret!(dst, r) }
            CallProp2 { dst, obj, a0, a1, atom, .. } => { let a = args(st, &[a0, a1]); let r = self.call_prop(at, st, obj, atom, &a); ret!(dst, r) }
            CallBuiltin { dst, bid, base, argc } => {
                let a = list(st, base, argc);
                let r = match bid {
                    170 => self.types.bits(UNK),
                    502 => reg(st, base),
                    549 => { self.coerce_primitive(at, st, a.list[0]); self.types.keep(a.list[0], NUM | STR | SYM, false) }
                    568 => {
                        let names = self.enumerable(at, st, a.list[0]);
                        let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                        st.locals.get_mut(&o).unwrap().elems = Ty0(names);
                        self.types.obj(o | LOCAL)
                    }
                    _ => {
                        for &x in &a.list {
                            self.escape(at, st, x);
                        }
                        self.any
                    }
                };
                let r = if r == NEVER { self.types.bits(STR) } else { r };
                st.set(dst, r)
            }
            NewRestArray { dst, start } => {
                let c = &self.ctxs[at.cx as usize];
                let (tuple, extra): (Vec<Ty>, Ty) = (c.args.iter().skip(start.into()).copied().collect(), c.extra);
                let o = self.fresh(at, st, Kind::Args, "Array.prototype");
                let op = self.native("Object.prototype");
                let op = self.types.obj(op);
                let j = self.types.join(self.objs[o as usize].proto, op);
                self.objs[o as usize].proto = j;
                let l = st.locals.get_mut(&o).unwrap();
                (l.tuple, l.elems) = (tuple, Ty0(extra));
                let t = self.types.obj(o | LOCAL);
                st.set(dst, t)
            }
            InstanceOf { dst, lhs, rhs } => {
                let t = self.types.bits(BOOL);
                let cond = (dst != lhs && dst != rhs).then_some((Cond::InstanceOf(lhs, rhs), false));
                st.set(dst, t);
                st.conds[dst as usize] = cond;
            }
            In { dst, .. } => { let t = self.types.bits(BOOL); st.set(dst, t) }
            IterOpen { dst, src } => {
                let t = self.types.get(reg(st, src)).clone();
                if t.bits & !NULLISH != 0 || t.objs.iter().any(|o| self.objs[(o & !LOCAL) as usize].kind != Kind::Array) {
                    self.give_up("iterator");
                    return false;
                }
                st.set(dst, reg(st, src))
            }
            IterNext { dst, iter, .. } => { let t = self.get_elem(at, st, reg(st, iter)); ret!(dst, Some(t)) }
            DefineOwn { obj, key, val, flags } => {
                let names = match &self.types.get(reg(st, key)).strs { Strs::Of(n) if self.types.get(reg(st, key)).bits == STR && n.len() == 1 => n[0], _ => { self.give_up("computed definition"); return false } };
                if flags & ibex_bc::spec::DEFINE_KIND_MASK != ibex_bc::spec::DEFINE_KIND_VALUE { self.give_up("accessor"); return false }
                self.put(at, st, reg(st, obj), names, reg(st, val))
            }
        }
        true
    }

    /// The variable `n`: reading one that does not exist throws.
    fn global(&mut self, at: &At, st: &State, n: u32) -> Ty {
        let (t, absent) = self.own(at, st, 0, n);
        if !absent {
            return t;
        }
        let b = super::natives::global(self, n).unwrap_or(NEVER);
        self.types.join(t, b)
    }

    fn start_closure(&mut self, at: &At, st: &mut State, c: u32, nuv: usize) {
        self.renew(at, st, c);
        let l = st.locals.get_mut(&c).unwrap();
        l.upvals = vec![NEVER; nuv];
        // The `prototype` object is already in the heap; a local closure reads it from there.
        l.partial = true;
    }

    fn upval(&mut self, at: &At, idx: u8) -> Ty {
        let c = self.ctxs[at.cx as usize].clos as usize;
        self.objs[c].readers.insert(at.cx);
        self.objs[c].upvals.get(usize::from(idx)).copied().unwrap_or(NEVER)
    }

    fn call_prop(&mut self, at: &At, st: &mut State, obj: u8, atom: u16, args: &Args) -> Option<Ty> {
        let n = self.sid(atom.into());
        let v = st.regs[obj as usize];
        // Each kind of receiver only meets its own method.
        let t = self.types.get(v).clone();
        if t.bits & !NULLISH != 0 || t.objs.len() < 2 {
            let f = self.get_of(at, st, v, n);
            let v = self.types.keep(v, !NULLISH, true);
            return self.call(at, st, f, v, args, false);
        }
        let v = self.publish(at, st, v);
        let mut args = args.clone();
        for a in &mut args.list {
            *a = self.publish(at, st, *a);
        }
        let mut r = None;
        for o in self.types.get(v).objs.clone() {
            let this = self.types.obj(o);
            let f = self.get(at, st, o, n, 0);
            if let Some(x) = self.call(at, st, f, this, &args, false) {
                r = Some(r.map_or(x, |r| self.types.join(r, x)));
            }
        }
        r
    }

    /// The names a primitive key stands for, besides numbers, which count as integer keys.
    /// `None` when they are not known.
    fn key_names(&mut self, k: Ty) -> Option<Vec<u32>> {
        let t = self.types.get(k).clone();
        if t.bits & (SYM | BIG | UNK) != 0 || !t.objs.is_empty() {
            return None;
        }
        let Strs::Of(mut names) = t.strs else { return None };
        for (bit, n) in [(NULL, &b"null"[..]), (UNDEF, b"undefined"), (TRUE, b"true"), (FALSE, b"false")] {
            if t.bits & bit != 0 {
                names.push(self.intern(n));
            }
        }
        Some(names)
    }

    fn numeric(&self, n: u32) -> bool {
        self.name(n).parse::<f64>().is_ok()
    }

    fn get_key(&mut self, at: &At, st: &State, v: Ty, k: Ty) -> Ty {
        let mut r = if self.types.get(k).bits & NUM != 0 { self.get_elem(at, st, v) } else { NEVER };
        let Some(names) = self.key_names(k) else {
            let x = self.get_unknown(at, st, v);
            return self.types.join(r, x);
        };
        for n in names {
            let x = if self.numeric(n) { self.get_elem(at, st, v) } else { self.get_of(at, st, v, n) };
            r = self.types.join(r, x);
        }
        r
    }

    fn put_key(&mut self, at: &At, st: &mut State, v: Ty, k: Ty, x: Ty) {
        let Some(names) = self.key_names(k) else { return self.put_unknown(at, st, v, x) };
        let number = self.types.get(k).bits & NUM != 0;
        if number || names.iter().any(|&n| self.numeric(n)) {
            self.put_elem(at, st, v, x);
        }
        for &n in names.iter().filter(|&&n| !self.numeric(n)).collect::<Vec<_>>() {
            if names.len() == 1 && !number {
                self.put(at, st, v, n, x);
            } else {
                self.put_weak(at, st, v, n, x);
            }
        }
    }

    /// A store that may not happen.
    fn put_weak(&mut self, at: &At, st: &mut State, v: Ty, n: u32, x: Ty) {
        let v = self.publish(at, st, v);
        let x = self.publish(at, st, x);
        for o in self.types.get(v).objs.clone() {
            self.store(at, st, o, n, x, false);
        }
        if self.types.get(v).bits & UNK != 0 {
            self.escape(at, st, x);
        }
    }

    /// The names `for (k in v)` visits.
    fn enumerable(&mut self, at: &At, st: &mut State, v: Ty) -> Ty {
        let v = self.publish(at, st, v);
        let t = self.types.get(v).clone();
        let (mut names, mut chain) = (Vec::new(), t.objs.clone());
        if t.bits & !NULLISH != 0 {
            return self.types.bits(STR);
        }
        while let Some(o) = chain.pop() {
            let obj = &mut self.objs[o as usize];
            obj.readers.insert(at.cx);
            if obj.any != NEVER || obj.elems != NEVER || obj.escaped || !obj.tuple.is_empty() || matches!(obj.kind, Kind::Array | Kind::Args | Kind::Global) {
                return self.types.bits(STR);
            }
            names.extend(obj.props.iter().filter(|p| p.1.assigned()).map(|p| *p.0));
            let p = self.types.get(self.objs[o as usize].proto).objs.clone();
            chain.extend(p);
        }
        if names.is_empty() { NEVER } else { self.types.names(names) }
    }

    // ---- branches ------------------------------------------------------------------------

    /// What the equality of `typeof x` in one register and a literal name in the other says about `x`.
    fn typeof_test(&self, st: &State, a: u8, b: u8) -> Option<Cond> {
        [(a, b), (b, a)].into_iter().find_map(|(x, y)| match (st.conds[x as usize], &self.types.get(st.regs[y as usize]).strs) {
            (Some((Cond::TypeName(r), _)), Strs::Of(n)) if n.len() == 1 => ibex_bc::spec::typeof_tag(self.name(n[0])).map(|t| Cond::TypeOf(r, t)),
            _ => None,
        })
    }

    /// Whether two registers hold the same string, when their known values decide it.
    fn same_string(&self, st: &State, a: u8, b: u8) -> Option<bool> {
        let (x, y) = (self.types.get(st.regs[a as usize]), self.types.get(st.regs[b as usize]));
        match (&x.strs, &y.strs) {
            (Strs::Of(xs), Strs::Of(ys)) if x.bits == STR && y.bits == STR && !x.is_obj() && !y.is_obj() => {
                if xs.len() == 1 && xs == ys { Some(true) }
                else if !xs.iter().any(|k| ys.contains(k)) { Some(false) }
                else { None }
            }
            _ => None,
        }
    }

    /// Narrow `st` by the jump `op` being `taken`. `false` when that cannot happen.
    pub(crate) fn branch(&mut self, st: &mut State, op: DecodedOp, taken: bool) -> bool {
        match op {
            JTrue { cond, .. } => self.truth(st, cond, taken),
            JFalse { cond, .. } => self.truth(st, cond, !taken),
            JLess { a, b, .. } | JLessN { a, b, .. } => self.assume(st, Cond::Cmp(Cmp::Lt, a, b), taken),
            IncAndJLessN { ra, rb, .. } => self.assume(st, Cond::Cmp(Cmp::Lt, ra, rb), taken),
            JLeN { a, b, .. } => self.assume(st, Cond::Cmp(Cmp::Le, a, b), taken),
            JStrictEq { a, b, .. } | JStrictNeq { a, b, .. } => {
                let eq = taken == matches!(op, JStrictEq { .. });
                if self.same_string(st, a, b) == Some(!eq) {
                    return false;
                }
                let cond = self.typeof_test(st, a, b).unwrap_or(Cond::Cmp(Cmp::Eq { strict: true }, a, b));
                self.assume(st, cond, eq)
            }
            JStrictEqI8 { a, imm, .. } | JStrictNeqI8 { a, imm, .. } => {
                let eq = taken == matches!(op, JStrictEqI8 { .. });
                let v = i64::from(imm);
                st.refine(a, &mut |t| {
                    if eq {
                        let t = self.types.keep(t, INT, false);
                        return self.types.clamp(t, v, v);
                    }
                    let x = self.types.get(t);
                    let (lo, hi) = (if x.lo == v { v + 1 } else { x.lo }, if x.hi == v { v - 1 } else { x.hi });
                    if x.bits & INT != 0 { self.types.clamp(t, lo, hi) } else { t }
                })
            }
            JTypeOf { src, tag, .. } => self.assume(st, Cond::TypeOf(src, tag & !ibex_bc::spec::TYPEOF_TAG_NEGATE), taken == (tag & ibex_bc::spec::TYPEOF_TAG_NEGATE == 0)),
            JNullish { cond, .. } => self.nullish(st, cond, taken),
            JNotNullish { cond, .. } => self.nullish(st, cond, !taken),
            _ => true,
        }
    }

    fn nullish(&mut self, st: &mut State, r: u8, yes: bool) -> bool {
        st.refine(r, &mut |t| if yes { self.types.keep(t, NULLISH, false) } else { self.types.keep(t, !NULLISH, true) })
    }

    fn truth(&mut self, st: &mut State, r: u8, yes: bool) -> bool {
        let cond = st.conds[r as usize];
        let live = st.refine(r, &mut |t| {
            if yes {
                let t = self.types.keep(t, !(NULLISH | FALSE), true);
                let x = self.types.get(t);
                let (lo, hi) = (if x.lo == 0 { 1 } else { x.lo }, if x.hi == 0 { -1 } else { x.hi });
                if x.bits & INT != 0 { self.types.clamp(t, lo, hi) } else { t }
            } else {
                let t = self.types.keep(t, !TRUE & !SYM & !UNK, false);
                self.types.clamp(t, 0, 0)
            }
        });
        live && match cond {
            Some((c, not)) => self.assume(st, c, yes != not),
            None => true,
        }
    }

    fn assume(&mut self, st: &mut State, c: Cond, yes: bool) -> bool {
        match c {
            Cond::Truthy(r) => self.truth(st, r, yes),
            Cond::TypeName(_) => true,
            Cond::TypeOf(r, tag) => {
                let (bits, objs) = match tag {
                    ibex_bc::spec::TYPEOF_TAG_UNDEFINED => (UNDEF, false),
                    ibex_bc::spec::TYPEOF_TAG_OBJECT => (NULL | UNK, true),
                    ibex_bc::spec::TYPEOF_TAG_BOOLEAN => (BOOL, false),
                    ibex_bc::spec::TYPEOF_TAG_NUMBER => (NUM, false),
                    ibex_bc::spec::TYPEOF_TAG_STRING => (STR, false),
                    ibex_bc::spec::TYPEOF_TAG_SYMBOL => (SYM, false),
                    ibex_bc::spec::TYPEOF_TAG_BIGINT => (BIG, false),
                    _ => (UNK, true),
                };
                st.refine(r, &mut |t| {
                    let function = tag == ibex_bc::spec::TYPEOF_TAG_FUNCTION;
                    let mut x = self.types.get(t).clone();
                    if yes { x.bits &= bits } else { x.bits &= !bits | UNK | if objs && !function { 0 } else { NULL } }
                    if objs || !yes {
                        let keep = |o: &u32| {
                            let f = matches!(&self.objs[(o & !LOCAL) as usize].kind, Kind::Closure(_)) || matches!(&self.objs[(o & !LOCAL) as usize].kind, Kind::Native(_));
                            !objs || (f == function) == yes || matches!(&self.objs[(o & !LOCAL) as usize].kind, Kind::Native(_))
                        };
                        x.objs.retain(keep);
                    } else {
                        x.objs.clear();
                    }
                    self.types.put(x)
                })
            }
            Cond::InstanceOf(a, b) => {
                if !yes {
                    return true;
                }
                let n = self.intern(b"prototype");
                let ctors = self.types.get(st.regs[b as usize]).clone();
                let mut protos = BTreeSet::new();
                let mut known = ctors.bits & UNK == 0;
                for o in ctors.objs {
                    let o = (o & !LOCAL) as usize;
                    known &= matches!(self.objs[o].kind, Kind::Closure(_)) && !self.objs[o].escaped;
                    if let Some(p) = self.objs[o].props.get(&n) {
                        let t = p.all(&mut self.types);
                        protos.extend(self.types.get(t).objs.iter().copied());
                        known &= self.types.get(t).bits & UNK == 0;
                    }
                }
                st.refine(a, &mut |t| {
                    let mut x = self.types.get(t).clone();
                    x.bits &= UNK;
                    if known {
                        x.objs.retain(|&o| self.inherits(o & !LOCAL, &protos, 0));
                    }
                    self.types.put(x)
                })
            }
            Cond::Cmp(Cmp::Eq { strict }, a, b) => {
                let (x, y) = (self.types.get(st.regs[a as usize]).clone(), self.types.get(st.regs[b as usize]).clone());
                let one = |t: &Type| t.objs.is_empty() && ([NULL, UNDEF, TRUE, FALSE].contains(&t.bits) || (t.bits == INT && t.lo == t.hi));
                let mut live = true;
                for (r, t, o) in [(a, &x, &y), (b, &y, &x)] {
                    let kind = |t: &Type| if strict { t.bits } else if t.bits & NULLISH != 0 { t.bits | NULLISH } else { t.bits };
                    let comparable = strict || (o.bits & !NULLISH == 0 && o.objs.is_empty()) || (o.bits | t.bits) & (BOOL | STR | NUM | BIG | SYM) == 0 || (o.bits == INT && t.bits & !NUM & !NULLISH == 0 && t.objs.is_empty());
                    if yes && comparable {
                        let mut m = t.clone();
                        // -0 equals 0, and an integer equals itself whatever it came from.
                        m.bits &= kind(o) | if o.bits & NUM != 0 { NUM } else { 0 };
                        if o.bits & UNK == 0 && t.bits & UNK == 0 {
                            m.objs.retain(|x| o.objs.binary_search(x).is_ok());
                        }
                        if o.bits & NUM == INT && m.bits & INT != 0 {
                            (m.lo, m.hi) = (m.lo.max(o.lo), m.hi.min(o.hi));
                            if m.lo > m.hi { m.bits &= !INT }
                        }
                        let m = self.types.put(m);
                        live &= st.refine(r, &mut |_| m);
                    } else if !yes && one(o) {
                        let drop = if strict { o.bits } else if o.bits & NULLISH != 0 { NULLISH } else { 0 };
                        let mut m = t.clone();
                        if o.bits == INT {
                            if m.bits & INT != 0 && m.lo == o.lo { m.lo += 1 }
                            if m.bits & INT != 0 && m.hi == o.lo { m.hi -= 1 }
                            if m.lo > m.hi { m.bits &= !INT }
                        } else {
                            m.bits &= !drop;
                        }
                        let m = self.types.put(m);
                        live &= st.refine(r, &mut |_| m);
                    }
                }
                live
            }
            Cond::Cmp(c, a, b) => {
                let (a, b, strict) = match (c, yes) {
                    (Cmp::Lt, true) => (a, b, true),
                    (Cmp::Le, true) => (a, b, false),
                    (Cmp::Gt, true) => (b, a, true),
                    (Cmp::Ge, true) => (b, a, false),
                    (Cmp::Lt, false) => (b, a, false),
                    (Cmp::Le, false) => (b, a, true),
                    (Cmp::Gt, false) => (a, b, false),
                    _ => (a, b, true),
                };
                // Now `a < b` (or `<=`), unless a NaN made the comparison false.
                let (x, y) = (self.types.get(st.regs[a as usize]).clone(), self.types.get(st.regs[b as usize]).clone());
                let d = i64::from(strict);
                let mut live = true;
                if yes {
                    for r in [a, b] {
                        live &= st.refine(r, &mut |t| self.types.keep(t, !UNDEF, true)); // NaN is never less
                    }
                }
                let sure = |o: &Type| o.bits == INT && o.objs.is_empty() || (yes && o.bits & !UNDEF == INT && o.objs.is_empty());
                if sure(&y) {
                    live &= st.refine(a, &mut |t| self.types.clamp(t, -SAFE, y.hi - d));
                }
                if sure(&x) {
                    live &= st.refine(b, &mut |t| self.types.clamp(t, x.lo + d, SAFE));
                }
                live
            }
        }
    }

    fn inherits(&self, o: u32, protos: &BTreeSet<u32>, hops: usize) -> bool {
        let p = self.types.get(self.objs[o as usize].proto);
        hops > 16 || p.bits & UNK != 0 || p.objs.iter().any(|p| protos.contains(p) || self.inherits(*p, protos, hops + 1))
    }

}

/// `t` with `NaN` and `-0` counted as the integer 0.
fn zeroed(t: &Type) -> Type {
    let mut t = t.clone();
    if t.bits & ODD != 0 {
        (t.lo, t.hi) = if t.bits & INT != 0 { (t.lo.min(0), t.hi.max(0)) } else { (0, 0) };
        t.bits |= INT;
    }
    t
}

fn mentions(c: Cond, r: u8) -> bool {
    match c {
        Cond::Cmp(_, a, b) | Cond::InstanceOf(a, b) => a == r || b == r,
        Cond::TypeOf(a, _) | Cond::Truthy(a) | Cond::TypeName(a) => a == r,
    }
}
