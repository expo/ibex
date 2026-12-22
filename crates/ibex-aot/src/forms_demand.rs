//! What later code can still learn from a register, for the whole function.
//!
//! `SIGN` and `VALUE` are facts: without `SIGN` nothing can tell -0 from 0, and without `VALUE` only
//! `ToInt32` of the number matters. The other bits describe the uses and only help to guess a form.
//!
//! @ref LLP 0024#18-loops-on-unboxed-registers-2026-12-19 — guesses come from the uses

use crate::analyze::{DecodedOp, DecodedOp::*, FuncAnalysis, op_normal_succs, op_use_def};

pub(crate) const SIGN: u16 = 1;
pub(crate) const VALUE: u16 = 2;
/// Operand of a 32-bit operator, also through sums and products.
pub(crate) const BITS: u16 = 4;
/// Array index, also through sums and products.
pub(crate) const INDEX: u16 = 8;
/// Compared, divided or used by a function of real numbers.
pub(crate) const COMPARE: u16 = 16;
/// Incremented.
pub(crate) const STEP: u16 = 32;
/// Compared with a register that is incremented or used as an index.
pub(crate) const LIMIT: u16 = 64;
/// Operand of arithmetic.
pub(crate) const NUMBER: u16 = 128;

const HINTS: u16 = BITS | INDEX | COMPARE | STEP;

pub(crate) struct Demand {
    before: Vec<Vec<u16>>,
    after: Vec<Vec<u16>>,
}

impl Demand {
    pub(crate) fn before(&self, idx: usize, reg: u8) -> u16 {
        self.before[idx][reg as usize]
    }
    pub(crate) fn after(&self, idx: usize, reg: u8) -> u16 {
        self.after[idx][reg as usize]
    }
}

pub(crate) fn analyze(fa: &FuncAnalysis) -> Demand {
    let n = fa.insts.len();
    let mut d = Demand {
        before: vec![vec![0; fa.meta.num_regs.into()]; n],
        after: vec![vec![0; fa.meta.num_regs.into()]; n],
    };
    let plain_zero = plain_zeros(fa);
    let mut changed = true;
    while changed {
        changed = false;
        for (i, inst) in fa.insts.iter().enumerate().rev() {
            let mut now = vec![0; fa.meta.num_regs.into()];
            for s in op_normal_succs(inst.op, i, n, &fa.pc_to_idx).into_iter().flatten() {
                now.iter_mut().zip(&d.before[s]).for_each(|(a, b)| *a |= b);
            }
            d.after[i].clone_from(&now);
            transfer(inst.op, fa.meta.num_regs, plain_zero[i], &mut now);
            changed |= now != d.before[i];
            d.before[i] = now;
        }
    }
    d
}

/// For every sum, whether its first and second operand are known not to be -0. Looks at straight-line code only.
fn plain_zeros(fa: &FuncAnalysis) -> Vec<[bool; 2]> {
    let mut known = vec![false; fa.meta.num_regs.into()];
    let mut out = Vec::with_capacity(fa.insts.len());
    for inst in &fa.insts {
        if fa.cfg_label_pcs.contains(&inst.pc) {
            known.fill(false);
        }
        let mut operands = [false; 2];
        let result = match inst.op {
            Add { a, b, .. } | AddN { a, b, .. } => {
                operands = [known[a as usize], known[b as usize]];
                // Only -0 + -0 is -0. A string is not -0 either.
                operands[0] || operands[1]
            }
            Mov { src, .. } => known[src as usize],
            BitAnd { .. } | BitOr { .. } | BitXor { .. } | Shl { .. } | Shr { .. } | UShr { .. } | BitNot { .. } => true,
            BitAndI8N { .. } | BitAndU16N { .. } | ShlI8 { .. } | ShrI8 { .. } | UShrI8 { .. } => true,
            // Not `GetLength`: an object can have an own `length` of -0.
            LoadZero(_) | LoadI8 { .. } | LoadI32 { .. } => true,
            _ => false,
        };
        for r in op_use_def(inst.op, fa.meta.num_regs).1.iter() {
            known[r as usize] = result;
        }
        out.push(operands);
    }
    out
}

fn transfer(op: DecodedOp, num_regs: u16, plain_zero: [bool; 2], now: &mut [u16]) {
    let mut take = |dst: u8| std::mem::take(&mut now[dst as usize]);
    let uses: [(u8, u16); 3] = match op {
        Mov { dst, src } | CallBuiltin { dst, bid: 549, base: src, argc: 1 } | IncDec { dst, old: src, delta: 0 } => {
            let d = take(dst);
            [(src, d), (src, 0), (src, 0)]
        }
        Add { dst, a, b } | AddN { dst, a, b } => {
            let d = take(dst) & (HINTS | SIGN) | VALUE | NUMBER;
            // The sum with a number that is not -0 hides the sign of the other zero.
            let seen = |other: bool| if other { d & !SIGN } else { d };
            [(a, seen(plain_zero[1])), (b, seen(plain_zero[0])), (b, 0)]
        }
        Sub { dst, a, b } | SubN { dst, a, b } | Mul { dst, a, b } | MulN { dst, a, b } => {
            let d = take(dst) & (HINTS | SIGN) | VALUE | NUMBER;
            [(a, d), (b, d), (b, 0)]
        }
        Mod { dst, a, b } => {
            let d = take(dst) & (HINTS | SIGN) | VALUE | NUMBER;
            [(a, d), (b, d & !SIGN), (b, 0)]
        }
        Div { dst, a, b } | DivN { dst, a, b } => {
            take(dst);
            let d = SIGN | VALUE | COMPARE | NUMBER;
            [(a, d), (b, d), (b, 0)]
        }
        Neg { dst, src } => {
            let d = take(dst) & (HINTS | SIGN) | VALUE | NUMBER;
            [(src, d), (src, 0), (src, 0)]
        }
        AddI8N { dst, src, .. } | IncDec { dst, old: src, .. } => {
            let d = take(dst) & HINTS | VALUE | NUMBER | STEP;
            [(src, d), (src, 0), (src, 0)]
        }
        BitAnd { dst, a, b } | BitOr { dst, a, b } | BitXor { dst, a, b } | Shl { dst, a, b } | Shr { dst, a, b } | UShr { dst, a, b } => {
            take(dst);
            [(a, BITS), (b, BITS), (b, 0)]
        }
        BitNot { dst, src } | BitAndI8N { dst, src, .. } | BitAndU16N { dst, src, .. } | ShlI8 { dst, src, .. } | ShrI8 { dst, src, .. } | UShrI8 { dst, src, .. } => {
            take(dst);
            [(src, BITS), (src, 0), (src, 0)]
        }
        Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b } => {
            take(dst);
            relation(now, a, b)
        }
        JLess { a, b, .. } | JLessN { a, b, .. } | JLeN { a, b, .. } => relation(now, a, b),
        IncAndJLessN { ra, rb, .. } => {
            let d = take(ra) & HINTS;
            [(ra, d | VALUE | NUMBER | STEP), (rb, VALUE | COMPARE | LIMIT), (rb, 0)]
        }
        JStrictEqI8 { a, .. } | JStrictNeqI8 { a, .. } => [(a, VALUE), (a, 0), (a, 0)],
        JTrue { cond, .. } | JFalse { cond, .. } | JNullish { cond, .. } | JNotNullish { cond, .. } => [(cond, VALUE), (cond, 0), (cond, 0)],
        Not { dst, src } => {
            take(dst);
            [(src, VALUE), (src, 0), (src, 0)]
        }
        StrictEq { dst, a, b } | StrictNeq { dst, a, b } => {
            take(dst);
            [(a, VALUE), (b, VALUE), (b, 0)]
        }
        JStrictEq { a, b, .. } | JStrictNeq { a, b, .. } => [(a, VALUE), (b, VALUE), (b, 0)],
        GetByVal { dst, obj, key } => {
            take(dst);
            [(obj, SIGN | VALUE), (key, VALUE | INDEX), (key, 0)]
        }
        PutByVal { obj, key, val } => [(obj, SIGN | VALUE), (key, VALUE | INDEX), (val, SIGN | VALUE)],
        // Any other use can see the whole value.
        _ => {
            let (uses, defs) = op_use_def(op, num_regs);
            for r in defs.iter() {
                now[r as usize] = 0;
            }
            for r in uses.iter() {
                now[r as usize] |= SIGN | VALUE;
            }
            return;
        }
    };
    for (r, d) in uses {
        now[r as usize] |= d;
    }
}

fn relation(now: &[u16], a: u8, b: u8) -> [(u8, u16); 3] {
    let limit = |other: u8| if now[other as usize] & (INDEX | STEP) != 0 { LIMIT } else { 0 };
    [(a, VALUE | COMPARE | limit(b)), (b, VALUE | COMPARE | limit(a)), (b, 0)]
}
