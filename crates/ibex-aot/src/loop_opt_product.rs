//! Recombine a split product only when the stored low bits and the
//! loop-carried high bits together reduce to a cheaper polynomial.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact bounded integer operations
use super::Loop;
use crate::analyze::{DecodedOp::*, RegSet};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Input(u8),
    Load(usize),
    Quotient(usize),
}

// Coefficients in Z/(2^64). The range pass has separately proved every
// original intermediate fits signed i32. Thus equal residues at a shift
// denote equal operands, and the final joined value fits in 62 bits.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Poly(BTreeMap<Vec<Atom>, u64>);

impl Poly {
    fn atom(a: Atom) -> Self {
        Self(BTreeMap::from([(vec![a], 1)]))
    }

    fn add_scaled(mut self, rhs: &Self, scale: u64) -> Option<Self> {
        for (term, coefficient) in &rhs.0 {
            let v = self.0.entry(term.clone()).or_default();
            *v = v.wrapping_add(coefficient.wrapping_mul(scale));
        }
        self.0.retain(|_, v| *v != 0);
        (self.0.len() <= 16).then_some(self)
    }

    fn mul(&self, rhs: &Self) -> Option<Self> {
        let mut result = Self(BTreeMap::new());
        for (a, x) in &self.0 {
            for (b, y) in &rhs.0 {
                if a.len() + b.len() > 2 {
                    return None;
                }
                let mut term = [a.as_slice(), b.as_slice()].concat();
                term.sort_unstable();
                let v = result.0.entry(term).or_default();
                *v = v.wrapping_add(x.wrapping_mul(*y));
            }
        }
        result.0.retain(|_, v| *v != 0);
        (result.0.len() <= 16).then_some(result)
    }

    fn constant(&self) -> Option<u64> {
        (self.0.len() == 1).then(|| self.0.get(&Vec::new()).copied())?
    }

    fn render(&self) -> Option<String> {
        let mut sum = Vec::new();
        for (term, &coeff) in &self.0 {
            let mut product = vec![format!("{coeff}ull")];
            for atom in term {
                product.push(match atom {
                    Atom::Input(r) => format!("_u{r}"),
                    Atom::Load(pc) => format!("_v{pc}"),
                    Atom::Quotient(_) => return None,
                });
            }
            sum.push(product.join(" * "));
        }
        (1..=6).contains(&sum.len()).then(|| sum.join(" + "))
    }
}

pub(in crate::loop_opt_affine) fn fuse(plan: &Loop<'_>, inputs: RegSet, saved: RegSet) -> Option<String> {
    let mut carried = saved.iter();
    let carry = carried.next()?;
    if carried.next().is_some() {
        return None;
    }
    let mut regs: [Option<Poly>; 256] = std::array::from_fn(|_| None);
    for r in inputs.iter() {
        regs[r as usize] = Some(Poly::atom(Atom::Input(r)));
    }
    let mut loads = BTreeMap::new();
    let mut quotients = BTreeMap::new();
    let mut masks = [None; 256];
    let mut products = 0;
    for inst in plan.body {
        let get = |r: u8| regs[r as usize].clone();
        let mut quotient = |p: Poly, k: u8| {
            let id = *quotients.entry((p, k)).or_insert(inst.pc);
            Poly::atom(Atom::Quotient(id))
        };
        let mut mask = None;
        let mut low = |p: Poly, m: u64| {
            let base = m.checked_add(1)?;
            if !base.is_power_of_two() || base > 1 << 31 {
                return None;
            }
            mask = Some(m);
            let q = quotient(p.clone(), base.trailing_zeros() as u8);
            p.add_scaled(&q, base.wrapping_neg())
        };
        let (dst, value) = match inst.op {
            GetByVal { dst, .. } => {
                let pc = *loads.entry(plan.accesses[&inst.pc]).or_insert(inst.pc);
                (dst, Some(Poly::atom(Atom::Load(pc))))
            }
            Mov { dst, src } => (dst, get(src)),
            IncDec { dst, .. } | AddI8N { dst, .. } => (dst, None),
            LoadI32 { dst, imm } => (dst, Some(Poly(BTreeMap::from([(vec![], imm as u64)])))),
            BitAndU16N { dst, src, imm } => (dst, low(get(src)?, imm.into())),
            BitAnd { dst, a, b } => (dst, low(get(a)?, get(b)?.constant()?)),
            ShrI8 { dst, src, imm } | UShrI8 { dst, src, imm } => {
                (dst, Some(quotient(get(src)?, imm)))
            }
            ShlI8 { dst, src, imm } => (
                dst,
                Poly(BTreeMap::new()).add_scaled(&get(src)?, 1u64 << imm),
            ),
            Add { dst, a, b } | AddN { dst, a, b } => (dst, get(a)?.add_scaled(&get(b)?, 1)),
            Mul { dst, a, b } | MulN { dst, a, b } => {
                products += 1;
                (dst, get(a)?.mul(&get(b)?))
            }
            PutByVal { val, .. } if products >= 2 && val != carry => {
                let m: u64 = masks[val as usize]?;
                let joined = get(val)?.add_scaled(&get(carry)?, m + 1)?;
                if joined.0.keys().filter(|term| term.len() == 2).count() >= products {
                    return None;
                }
                return Some(format!(
                    "                uint64_t _joined = {};
                _u{val} = (uint32_t)(_joined & {m}u);
                _u{carry} = (uint32_t)(_joined >> {}u);\n",
                    joined.render()?,
                    (m + 1).trailing_zeros()
                ));
            }
            _ => return None,
        };
        regs[dst as usize] = value;
        masks[dst as usize] = mask;
    }
    None
}
