//! Value types of the whole-program analysis: which kinds of value a register, property or
//! return value can hold, interned so that a type is one `Ty` number.

use std::collections::HashMap;

/// Integer-valued number, not `-0`, within the type's range.
pub(crate) const INT: u16 = 1;
/// Any number that is neither `INT` nor `ODD`.
pub(crate) const DBL: u16 = 1 << 1;
pub(crate) const TRUE: u16 = 1 << 2;
pub(crate) const FALSE: u16 = 1 << 3;
pub(crate) const NULL: u16 = 1 << 4;
pub(crate) const UNDEF: u16 = 1 << 5;
pub(crate) const STR: u16 = 1 << 6;
pub(crate) const SYM: u16 = 1 << 7;
pub(crate) const BIG: u16 = 1 << 8;
/// An object the analysis does not know: anything a builtin made, or any escaped object.
pub(crate) const UNK: u16 = 1 << 9;
/// The marker of an uninitialized binding.
pub(crate) const EMPTY: u16 = 1 << 10;
/// NaN or `-0`: the numbers besides integers that integer arithmetic gives. Both convert to 0.
pub(crate) const ODD: u16 = 1 << 11;
pub(crate) const BOOL: u16 = TRUE | FALSE;
pub(crate) const NULLISH: u16 = NULL | UNDEF;
pub(crate) const NUM: u16 = INT | DBL | ODD;
pub(crate) const PRIM: u16 = NUM | BOOL | NULLISH | STR | SYM | BIG;
pub(crate) const ANY: u16 = PRIM | UNK;

/// Integers a heap slot holds without a box.
pub(crate) const SMI_LO: i64 = -(1 << 28);
pub(crate) const SMI_HI: i64 = (1 << 28) - 1;
/// Doubles represent every integer up to here exactly.
pub(crate) const SAFE: i64 = 1 << 53;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ty(pub(crate) u32);
/// No value: code not reached yet.
pub(crate) const NEVER: Ty = Ty(0);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Strs {
    Any,
    /// One of these names.
    Of(Vec<u32>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Type {
    pub(crate) bits: u16,
    /// Subset of `bits` that only unusual events produce: reads past the end of an array,
    /// integer overflow. Generated code handles them, but does not choose a form for them.
    pub(crate) rare: u16,
    pub(crate) lo: i64,
    pub(crate) hi: i64,
    /// Known objects, sorted.
    pub(crate) objs: Vec<u32>,
    pub(crate) strs: Strs,
}

impl Type {
    fn of(bits: u16) -> Self {
        let (lo, hi) = if bits & INT != 0 { (-SAFE, SAFE) } else { (0, 0) };
        let strs = if bits & STR != 0 { Strs::Any } else { Strs::Of(Vec::new()) };
        Self { bits, rare: 0, lo, hi, objs: Vec::new(), strs }
    }

    pub(crate) fn is_obj(&self) -> bool {
        self.bits & UNK != 0 || !self.objs.is_empty()
    }
}

const MAX_STRS: usize = 64;

pub(crate) struct Types {
    all: Vec<Type>,
    ids: HashMap<Type, u32>,
    joins: HashMap<(Ty, Ty), Ty>,
}

impl Types {
    pub(crate) fn new() -> Self {
        let mut t = Self { all: Vec::new(), ids: HashMap::new(), joins: HashMap::new() };
        assert_eq!(t.put(Type::of(0)), NEVER);
        t
    }

    pub(crate) fn get(&self, t: Ty) -> &Type {
        &self.all[t.0 as usize]
    }

    pub(crate) fn put(&mut self, mut t: Type) -> Ty {
        t.rare &= t.bits;
        if t.bits & INT == 0 {
            (t.lo, t.hi) = (0, 0);
        }
        if t.bits & STR == 0 {
            t.strs = Strs::Of(Vec::new());
        }
        if let Some(&i) = self.ids.get(&t) {
            return Ty(i);
        }
        let i = self.all.len() as u32;
        self.all.push(t.clone());
        self.ids.insert(t, i);
        Ty(i)
    }

    pub(crate) fn bits(&mut self, bits: u16) -> Ty {
        self.put(Type::of(bits))
    }

    pub(crate) fn int(&mut self, lo: i64, hi: i64) -> Ty {
        self.put(Type { lo, hi, ..Type::of(INT) })
    }

    /// The numbers `lo..=hi`, where a bound past the exactly representable integers means the
    /// value can also be another number.
    pub(crate) fn ints(&mut self, lo: i64, hi: i64, rare: bool) -> Ty {
        if lo >= -SAFE && hi <= SAFE {
            return self.int(lo, hi);
        }
        let t = Type { rare: if rare { DBL } else { 0 }, lo: lo.max(-SAFE), hi: hi.min(SAFE), ..Type::of(INT | DBL) };
        self.put(t)
    }

    pub(crate) fn number(&mut self, d: f64) -> Ty {
        if d.fract() == 0.0 && d.abs() <= SAFE as f64 && !(d == 0.0 && d.is_sign_negative()) {
            self.int(d as i64, d as i64)
        } else if d.is_nan() || d == 0.0 {
            self.bits(ODD)
        } else {
            self.bits(DBL)
        }
    }

    pub(crate) fn obj(&mut self, o: u32) -> Ty {
        self.put(Type { objs: vec![o], ..Type::of(0) })
    }

    pub(crate) fn name(&mut self, n: u32) -> Ty {
        self.put(Type { strs: Strs::Of(vec![n]), ..Type::of(STR) })
    }

    pub(crate) fn names(&mut self, mut n: Vec<u32>) -> Ty {
        n.sort_unstable();
        n.dedup();
        let strs = if n.len() > MAX_STRS { Strs::Any } else { Strs::Of(n) };
        self.put(Type { strs, ..Type::of(STR) })
    }

    pub(crate) fn join(&mut self, a: Ty, b: Ty) -> Ty {
        if a == b || b == NEVER {
            return a;
        }
        if a == NEVER {
            return b;
        }
        let key = if a < b { (a, b) } else { (b, a) };
        if let Some(&r) = self.joins.get(&key) {
            return r;
        }
        let (x, y) = (self.get(a), self.get(b));
        let (lo, hi) = match (x.bits & INT != 0, y.bits & INT != 0) {
            (true, true) => (x.lo.min(y.lo), x.hi.max(y.hi)),
            (true, false) => (x.lo, x.hi),
            _ => (y.lo, y.hi),
        };
        let mut objs = x.objs.clone();
        objs.extend(&y.objs);
        objs.sort_unstable();
        objs.dedup();
        let strs = match (&x.strs, &y.strs) {
            (Strs::Of(p), Strs::Of(q)) => {
                let mut n = [&p[..], &q[..]].concat();
                n.sort_unstable();
                n.dedup();
                if n.len() > MAX_STRS { Strs::Any } else { Strs::Of(n) }
            }
            _ => Strs::Any,
        };
        let rare = (x.rare & y.rare) | (x.rare & !y.bits) | (y.rare & !x.bits);
        let t = Type { bits: x.bits | y.bits, rare, lo, hi, objs, strs };
        let r = self.put(t);
        self.joins.insert(key, r);
        r
    }

    /// `join`, with integer ranges that jump to the next round bound when they grow, so that
    /// a loop or a counter in the heap settles after a few steps.
    pub(crate) fn widen(&mut self, old: Ty, new: Ty) -> Ty {
        let j = self.join(old, new);
        let (o, t) = (self.get(old), self.get(j));
        if j == old || o.bits & INT == 0 || (t.lo == o.lo && t.hi == o.hi) {
            return j;
        }
        let mut t = t.clone();
        let (lo, hi) = (o.lo, o.hi);
        if t.hi > hi {
            t.hi = [0, 1, 0xff, 0xffff, SMI_HI - 1, SMI_HI, i64::from(i32::MAX) - 1, i64::from(i32::MAX), SAFE].into_iter().find(|&b| b >= t.hi).unwrap();
        }
        if t.lo < lo {
            t.lo = [0, -1, -0x8000, SMI_LO + 1, SMI_LO, i64::from(i32::MIN) + 1, i64::from(i32::MIN), -SAFE].into_iter().find(|&b| b <= t.lo).unwrap();
        }
        self.put(t)
    }

    /// `t` with only the kinds in `bits`; `objs` keeps the known objects.
    pub(crate) fn keep(&mut self, t: Ty, bits: u16, objs: bool) -> Ty {
        let mut n = self.get(t).clone();
        n.bits &= bits;
        if !objs {
            n.objs.clear();
        }
        self.put(n)
    }

    pub(crate) fn mark_rare(&mut self, t: Ty, rare: u16) -> Ty {
        let mut n = self.get(t).clone();
        n.rare |= rare;
        self.put(n)
    }

    /// `t` limited to integers in `lo..=hi` when every number it holds is an integer.
    pub(crate) fn clamp(&mut self, t: Ty, lo: i64, hi: i64) -> Ty {
        let x = self.get(t);
        if x.bits & INT == 0 {
            return t;
        }
        let (lo, hi) = (x.lo.max(lo), x.hi.min(hi));
        let mut n = x.clone();
        if lo > hi {
            n.bits &= !INT;
        } else {
            (n.lo, n.hi) = (lo, hi);
        }
        self.put(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_and_widening() {
        let mut t = Types::new();
        let (a, b, u) = (t.int(0, 3), t.int(10, 10), t.bits(UNDEF));
        let j = t.join(a, b);
        assert_eq!((t.get(j).lo, t.get(j).hi), (0, 10));
        let w = t.widen(a, b);
        assert_eq!((t.get(w).lo, t.get(w).hi), (0, 255));
        let ru = t.mark_rare(u, UNDEF);
        let r = t.join(a, ru);
        assert_eq!(t.get(r).rare, UNDEF);
        let both = t.join(r, u);
        assert_eq!(t.get(both).rare, 0);
        assert_eq!(t.join(NEVER, r), r);
    }
}
