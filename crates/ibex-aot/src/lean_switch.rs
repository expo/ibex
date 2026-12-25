//! The search for the case of a `switch` statement among small integers.
//!
//! @ref LLP 0024#2415-tables-of-cases — the bytecode compares one constant after another; the C compiler can make a table
use super::kinds::{self, SMALL};
use super::{Lean, Webs};
use crate::analyze::{DecodedOp as Op, FuncAnalysis, op_use_def};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The fewest constants that are worth a table.
const FEW: usize = 4;

/// Where the value in a register goes: the numbers for each instruction, and the one for all other small integers.
pub(super) struct Table { value: u8, cases: BTreeMap<usize, Vec<i32>>, other: usize }

type Test = (Option<i32>, fn(i32, i32) -> bool, usize);

/// What instruction `i` asks about the small integer in `web`: the constant, the question, and where it goes with a yes.
/// Jumps and constants for such questions belong to the search too.
fn test(fa: &FuncAnalysis, webs: &Webs, web: usize, i: usize) -> Option<Test> {
    let is = |r: u8| webs.input[i].get(&r) == Some(&web);
    let number = |r: u8| kinds::constant(fa, webs, *webs.input[i].get(&r)?).filter(|&n| kinds::of_int(n) == SMALL);
    let (number, holds, target): (_, fn(i32, i32) -> bool, _) = match fa.insts.get(i)?.op {
        Op::Jmp { target } | Op::Jmp32 { target } => (None, |_, _| true, target),
        Op::JTypeOf { src, tag, target } if is(src) => (None, if (tag & 127 == 3) == (tag & 128 == 0) { |_, _| true } else { |_, _| false }, target),
        Op::JStrictEq { a, b, target } if is(a) && is(b) => (None, |_, _| true, target),
        Op::JStrictNeq { a, b, target } if is(a) && is(b) => (None, |_, _| false, target),
        Op::JStrictEqI8 { a, imm, target } if is(a) => (Some(imm.into()), |n, k| n == k, target),
        Op::JStrictNeqI8 { a, imm, target } if is(a) => (Some(imm.into()), |n, k| n != k, target),
        Op::JStrictEq { a: x, b: k, target } | Op::JStrictEq { a: k, b: x, target } if is(x) => (Some(number(k)?), |n, k| n == k, target),
        Op::JStrictNeq { a: x, b: k, target } | Op::JStrictNeq { a: k, b: x, target } if is(x) => (Some(number(k)?), |n, k| n != k, target),
        Op::JLess { a, b, target } | Op::JLessN { a, b, target } if is(a) => (Some(number(b)?), |n, k| n < k, target),
        Op::JLess { a, b, target } | Op::JLessN { a, b, target } if is(b) => (Some(number(a)?), |n, k| n > k, target),
        Op::JLeN { a, b, target } if is(a) => (Some(number(b)?), |n, k| n <= k, target),
        Op::JLeN { a, b, target } if is(b) => (Some(number(a)?), |n, k| n >= k, target),
        Op::LoadZero(r) | Op::LoadI8 { dst: r, .. } | Op::LoadI32 { dst: r, .. } => {
            let made = webs.output[i][&r];
            let reads = |j: usize| op_use_def(fa.insts[j].op, fa.meta.num_regs).0.iter().any(|r| webs.input[j].get(&r) == Some(&made));
            return (0..fa.insts.len()).all(|j| !reads(j) || test(fa, webs, web, j).is_some()).then_some((None, |_, _| false, i + 1));
        }
        _ => return None,
    };
    let to = fa.pc_to_idx[&target];
    (to > i).then_some((number, holds, to))
}

/// The searches of a function by their first instruction.
pub(super) fn tables(fa: &FuncAnalysis, webs: &Webs) -> BTreeMap<usize, Table> {
    let (mut found, mut inside) = (BTreeMap::new(), BTreeSet::new());
    for first in 0..fa.insts.len() {
        if inside.contains(&first) { continue; }
        let regs = match fa.insts[first].op {
            Op::JTypeOf { src: a, .. } | Op::JStrictEqI8 { a, .. } | Op::JStrictNeqI8 { a, .. } => vec![a],
            Op::JStrictEq { a, b, .. } | Op::JStrictNeq { a, b, .. } | Op::JLess { a, b, .. } | Op::JLessN { a, b, .. } | Op::JLeN { a, b, .. } => vec![a, b],
            _ => continue,
        };
        for value in regs {
            let test = |i: usize| test(fa, webs, webs.input[first][&value], i);
            let (mut seen, mut todo, mut numbers) = (BTreeSet::new(), vec![first], BTreeSet::new());
            while let Some(i) = todo.pop() {
                let Some((number, _, to)) = test(i) else { continue };
                if seen.insert(i) { numbers.extend(number); todo.extend([i + 1, to]); }
            }
            if numbers.len() < FEW { continue; }
            let loads_ok = seen.iter().all(|&i| match fa.insts[i].op {
                Op::LoadZero(r) | Op::LoadI8 { dst: r, .. } | Op::LoadI32 { dst: r, .. } => {
                    let made = webs.output[i][&r];
                    (0..fa.insts.len()).all(|j| seen.contains(&j) || !op_use_def(fa.insts[j].op, fa.meta.num_regs).0.iter().any(|r| webs.input[j].get(&r) == Some(&made)))
                }
                _ => true,
            });
            if !loads_ok { continue; }
            let go = |n: i32| { let mut i = first; while let Some((k, holds, to)) = test(i) { i = if holds(n, k.unwrap_or(0)) { to } else { i + 1 }; } i };
            let mut others = numbers.iter().flat_map(|n| [n - 1, n + 1]).filter(|n| !numbers.contains(n)).map(go);
            let Some(other) = others.next() else { continue };
            if others.any(|to| to != other) { continue; }
            let mut cases = BTreeMap::<usize, Vec<i32>>::new();
            for &n in &numbers { let to = go(n); if to != other { cases.entry(to).or_default().push(n); } }
            inside.extend(seen);
            found.insert(first, Table { value, cases, other });
            break;
        }
    }
    found
}

impl Lean<'_> {
    /// The table before instruction `i`. The comparisons behind it stay for other values.
    pub(super) fn search(&mut self, i: usize) {
        let Some(t) = self.tables.get(&i) else { return };
        if self.within.is_some() || self.unboxed.contains(&self.webs.input[i][&t.value]) { return; }
        let v = self.u(i, t.value);
        let cases: String = t.cases.iter().map(|(&to, numbers)| numbers.iter().map(|n| format!("case {n}: ")).collect::<String>() + &format!("goto {}; ", self.label(to))).collect();
        let _ = writeln!(self.out, "if (LIKELY(TAG({v}) == STAG_SMI)) switch ((int32_t){v} >> 3) {{ {cases}default: goto {}; }}", self.label(t.other));
    }
}
