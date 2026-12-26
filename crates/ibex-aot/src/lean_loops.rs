//! A second copy of small loops, over plain numbers and lists whose place is known. The first one stays as it is, and
//! runs from the instruction on where the copy meets anything else.
//!
//! @ref LLP 0024#2411-loops-over-plain-numbers — which loops have a copy, and when it runs
use super::Operand::{self, Int, Reg};
use super::calls::{named, read_by};
use super::{ADD, Fact, Lean, Part, kinds};
use crate::analyze::{DecodedOp as Op, op_normal_succs, op_use_def};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The longest loop with a copy, in instructions. One with typed arrays can be four times as long: it mostly computes.
const LONG: usize = 240;
type Range = (i64, i64);
const SMALL: Range = (-(1 << 28), (1 << 28) - 1);
const INT32: Range = (i32::MIN as i64, i32::MAX as i64);
/// Integers up to this one are exact as doubles.
const EXACT: i64 = 1 << 53;

/// How the copy holds a number: `i` is an integer in a range and `d` a double.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Num { Whole(Range), Double }

pub(super) struct Loop {
    pub from: usize,
    pub to: usize,
    /// The jumps back in the first loop lead to these instructions of the copy.
    entries: RefCell<BTreeSet<usize>>,
    pub nums: BTreeMap<usize, Num>,
    /// Numbers that the loop only reads. Their usual names stay right.
    fixed: BTreeSet<usize>,
    lists: BTreeMap<usize, List>,
    /// Planned groups that bail out of the copy on a shape miss, so `Fact::Plan` needs no `LN_EXACT` test.
    pub exact: BTreeSet<usize>,
    /// Instructions inside the copy whose slow path bails out to the original loop so `exact` groups stay valid.
    pub bails: BTreeSet<usize>,
    /// It can go round without a call, so what is known of a list can last.
    calm: bool,
    /// Where the copy leaves for the first loop or for the rest of the function.
    pub exits: RefCell<BTreeSet<usize>>,
}
/// How to look at a list before a read, and what the loop wants to know of it: `ln_list` tells the bits.
struct List { look: &'static str, want: u8, view: Option<u8> }
impl List {
    /// Its type becomes `to`. `e` is the length of a typed array of the expected kind, or 0: the only test before an
    /// element.
    fn now(&self, w: usize, to: &str) -> String { format!("t{w} = {to}; {}", if self.view.is_some() { format!("e{w} = 0; ") } else { String::new() }) }
    fn seen(&self, w: usize) -> String { self.view.map_or_else(String::new, |kind| format!("e{w} = t{w} == {} ? n{w} : 0; ", 8 + kind)) }
}
impl Loop {
    fn has(&self, i: usize) -> bool { (self.from..=self.to).contains(&i) }
    /// Does its function start in the copy?
    pub(super) fn is_whole(&self) -> bool { self.entries.borrow().contains(&0) }
}

/// What an instruction does with numbers and lists.
#[derive(Clone, Copy)]
enum Act {
    Constant(u8, f64),
    Copy(u8, u8),
    Math(u8, Operand, Operand, u32),
    Negate(u8, u8),
    Compare(u32, u8, u8),
    Equal(u8, Operand),
    Truth(u8),
    Type(u8, u8),
    /// `++a < b`
    Step(u8, u8),
    Length(u8, u8),
    Item(u8, u8, Operand),
    Store(u8, Operand, u8),
    /// Read `push` or `pop` of a list.
    Method(u8, u8, &'static str),
    /// Calls of methods of a list: the last register holds the method unless the call reads it.
    Code(u8, u8, u8, Option<u8>),
    Push(u8, u8, u8, Option<u8>),
    Pop(u8, u8, Option<u8>),
    /// A function from numbers to a number.
    Function(u8, &'static str, u8, Option<u8>, Option<u8>),
    Other,
}

/// What the instructions of a loop tell about its names. What an index is made of is whole and short.
#[derive(Default)]
struct Evidence { num: BTreeSet<usize>, int: BTreeSet<usize>, index: BTreeSet<usize>, list: BTreeSet<usize>, views: BTreeMap<usize, u8>, calm: bool }

/// The C code of an operand.
enum Read { Whole(String, Range), Double(String), Value(String) }
impl Read {
    fn constant(n: f64) -> Self {
        if is_whole(n) { Self::Whole(format!("INT64_C({})", n as i64), (n as i64, n as i64)) } else { Self::Double(format!("u64_to_f64(UINT64_C(0x{:x}))", crate::loop_opt::canonical_f64_bits(n))) }
    }
}

/// Element `k` of list `w`, a typed array of this kind.
fn element(kind: u8, w: usize, k: &str) -> Read {
    let whole = |cast: &str, unit: &str, low: i64, high: i64| Read::Whole(format!("{cast}((L{unit} *)p{w})[{k}].v"), (low, high));
    match kind {
        1 => whole("(int8_t)", "Byte", -128, 127),
        3 => whole("(int16_t)", "Half", -32768, 32767),
        4 => whole("", "Half", 0, 65535),
        5 => whole("(int32_t)", "Word", INT32.0, INT32.1),
        6 => whole("(int64_t)", "Word", 0, u32::MAX.into()),
        7 => Read::Double(format!("(double)((LFloat *)p{w})[{k}].v")),
        8 => Read::Double(format!("u64_to_f64(LN_ITEM64(p{w}, {k}))")),
        _ => whole("", "Byte", 0, 255),
    }
}
/// The code that stores `x` there, unless that needs more than a cast.
fn set_element(kind: u8, w: usize, k: &str, x: &Read) -> Option<String> {
    let (bits, number) = match x { Read::Whole(x, _) => (format!("({x})"), format!("(double)({x})")), Read::Double(x) => (format!("js_to_i32({x})"), x.clone()), Read::Value(_) => return None };
    Some(match kind {
        0 | 1 => format!("((LByte *)p{w})[{k}].v = (uint8_t){bits};"),
        3 | 4 => format!("((LHalf *)p{w})[{k}].v = (uint16_t){bits};"),
        5 | 6 => format!("((LWord *)p{w})[{k}].v = (uint32_t){bits};"),
        7 => format!("((LFloat *)p{w})[{k}].v = (float)u64_to_f64(f64_to_u64({number}));"),
        8 => format!("LN_ITEM64(p{w}, {k}) = f64_to_u64({number});"),
        _ => return None,
    })
}

fn within(a: Range, b: Range) -> bool { a.0 >= b.0 && a.1 <= b.1 }
fn is_whole(n: f64) -> bool { n.fract() == 0.0 && n.abs() < EXACT as f64 && (n != 0.0 || n.is_sign_positive()) }
fn is_bits(op: u32) -> bool { (5..=10).contains(&op) }
fn outside(x: &str, to: Range) -> String { if to == INT32 { format!("{x} != (int32_t){x}") } else { format!("{x} < INT64_C({}) || {x} > INT64_C({})", to.0, to.1) } }
fn as_bits(r: Range) -> Range { if within(r, INT32) { r } else if r.0 == r.1 { let n = i64::from(r.0 as i32); (n, n) } else { INT32 } }

/// The range of `a op b`, when it is exact.
fn range_of(op: u32, a: Range, b: Range) -> Option<Range> {
    let low = |n: i64| ((n as u64 + 1).next_power_of_two() - 1) as i64;
    let r = if is_bits(op) {
        let (a, b) = (as_bits(a), as_bits(b));
        let shift = (b.0 == b.1).then_some(b.0 & 31);
        match op {
            5 if a.0 >= 0 && b.0 >= 0 => (0, a.1.min(b.1)),
            5 if a.0 >= 0 => (0, a.1),
            5 if b.0 >= 0 => (0, b.1),
            6 | 7 if a.0 >= 0 && b.0 >= 0 => (0, low(a.1.max(b.1))),
            8 if a.0 >= 0 && shift.is_some_and(|n| a.1 << n <= INT32.1) => (0, a.1 << shift?),
            9 => shift.map_or(INT32, |n| (a.0 >> n, a.1 >> n)),
            10 if a.0 >= 0 => (0, a.1 >> shift.unwrap_or(0)),
            10 => (0, i64::from(u32::MAX) >> shift.unwrap_or(0)),
            _ => INT32,
        }
    } else {
        match op {
            0 | ADD => (a.0 + b.0, a.1 + b.1),
            1 => (a.0 - b.1, a.1 - b.0),
            2 => {
                let all = [a.0, a.1].map(|x| [b.0, b.1].map(|y| i128::from(x) * i128::from(y)));
                let all = all.as_flattened();
                (i64::try_from(*all.iter().min()?).ok()?, i64::try_from(*all.iter().max()?).ok()?)
            }
            4 => (0, (b.1 - 1).clamp(0, a.1.max(0))),
            _ => return None,
        }
    };
    within(r, (-EXACT, EXACT)).then_some(r)
}

impl Lean<'_> {
    fn copied(&self) -> Option<&Loop> { self.within.map(|l| &self.loops[l]) }
    fn num(&self, web: usize) -> Option<Num> { self.copied()?.nums.get(&web).copied() }
    /// The number of a name that has no other form where the code is.
    pub(super) fn plain(&self, web: usize) -> Option<Num> { if self.copied()?.fixed.contains(&web) { None } else { self.num(web) } }
    /// The place of instruction `t`.
    pub(super) fn label(&self, t: usize) -> String {
        let Some(k) = self.within else { return format!("F_{t}") };
        if self.loops[k].has(t) { return format!("L{k}_{t}"); }
        self.loops[k].exits.borrow_mut().insert(t);
        format!("X{k}_{t}")
    }
    /// The same for a jump back at instruction `i`. It takes the first loop to its copy: most loops that a program
    /// comes to are over before that.
    pub(super) fn back(&self, i: usize, t: usize) -> String {
        let Some(k) = self.loops.iter().position(|l| self.within.is_none() && l.has(i) && l.has(t)) else { return self.label(t) };
        self.loops[k].entries.borrow_mut().insert(t);
        format!("T{k}_{t}")
    }
    /// Go on in the first loop.
    fn leave(&self, i: usize) -> String { format!("goto X{}_{i};", self.within.expect("a copy")) }
    /// Anything may have happened to the lists.
    pub(super) fn forget(&self) -> String { self.copied().map_or_else(String::new, |l| l.lists.iter().map(|(&w, list)| list.now(w, "LT_LATER")).collect()) }
    /// Only the array in `o` may have changed, which other names can hold as well.
    fn changed(&self, i: usize, o: u8) -> String {
        let (web, o) = (self.webs.input[i][&o], self.u(i, o));
        self.copied().expect("a copy").lists.iter().map(|(&w, list)| if w == web { list.now(w, "LT_ASK") } else { format!("if ({} == {o}) {{ {}}} ", self.name(w), list.now(w, "LT_ASK")) }).collect()
    }

    /// The number that `web` always holds.
    fn literal(&self, web: usize) -> Option<f64> {
        let &[d] = self.webs.defs[web].as_slice() else { return None };
        if d == usize::MAX { return None; }
        if let Act::Constant(_, n) = self.act(d) { Some(n) } else { None }
    }
    fn act(&self, i: usize) -> Act {
        if self.body.forms.contains_key(&i) || self.body.cold.contains(&i) { return Act::Other; }
        let input = &self.webs.input[i];
        // Which method `callee` most likely is.
        let method = |callee: u8| read_by(self.fa, &self.webs, input[&callee]).and_then(|atom| named(self.prep, atom));
        let list = |r: u8| !self.flat.contains(&input[&r]);
        match self.fa.insts[i].op {
            Op::LoadZero(d) => Act::Constant(d, 0.0),
            Op::LoadI8 { dst, imm } => Act::Constant(dst, imm.into()),
            Op::LoadI32 { dst, imm } => Act::Constant(dst, imm.into()),
            Op::LoadConstF64 { dst, idx } => self.prep.view.const_f64(idx).map_or(Act::Other, |n| Act::Constant(dst, n)),
            Op::Mov { dst, src } | Op::IncDec { dst, old: src, delta: 0 } => Act::Copy(dst, src),
            // Their number stands for the arguments that the caller left.
            Op::GetLength { dst, obj } if !list(obj) => Act::Copy(dst, obj),
            Op::IncDec { dst, old, delta } => Act::Math(dst, Reg(old), Int(delta.into()), 0),
            Op::Add { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), ADD),
            Op::AddN { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 0),
            Op::Sub { dst, a, b } | Op::SubN { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 1),
            Op::Mul { dst, a, b } | Op::MulN { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 2),
            Op::Div { dst, a, b } | Op::DivN { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 3),
            Op::Mod { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 4),
            Op::BitAnd { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 5),
            Op::BitOr { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 6),
            Op::BitXor { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 7),
            Op::Shl { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 8),
            Op::Shr { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 9),
            Op::UShr { dst, a, b } => Act::Math(dst, Reg(a), Reg(b), 10),
            Op::AddI8N { dst, src, imm } => Act::Math(dst, Reg(src), Int(imm.into()), 0),
            Op::BitAndI8N { dst, src, imm } => Act::Math(dst, Reg(src), Int(imm.into()), 5),
            Op::BitAndU16N { dst, src, imm } => Act::Math(dst, Reg(src), Int(imm.into()), 5),
            Op::ShlI8 { dst, src, imm } => Act::Math(dst, Reg(src), Int(i32::from(imm & 31)), 8),
            Op::ShrI8 { dst, src, imm } => Act::Math(dst, Reg(src), Int(i32::from(imm & 31)), 9),
            Op::UShrI8 { dst, src, imm } => Act::Math(dst, Reg(src), Int(i32::from(imm & 31)), 10),
            Op::BitNot { dst, src } => Act::Math(dst, Reg(src), Int(-1), 7),
            Op::Neg { dst, src } => Act::Negate(dst, src),
            Op::Lt { a, b, .. } | Op::JLess { a, b, .. } | Op::JLessN { a, b, .. } => Act::Compare(0, a, b),
            Op::Le { a, b, .. } | Op::JLeN { a, b, .. } => Act::Compare(1, a, b),
            Op::Gt { a, b, .. } => Act::Compare(2, a, b),
            Op::Ge { a, b, .. } => Act::Compare(3, a, b),
            Op::StrictEq { a, b, .. } | Op::StrictNeq { a, b, .. } | Op::JStrictEq { a, b, .. } | Op::JStrictNeq { a, b, .. } => Act::Equal(a, Reg(b)),
            Op::JStrictEqI8 { a, imm, .. } | Op::JStrictNeqI8 { a, imm, .. } => Act::Equal(a, Int(imm.into())),
            Op::Not { src: cond, .. } | Op::JTrue { cond, .. } | Op::JFalse { cond, .. } => Act::Truth(cond),
            Op::JTypeOf { src, tag, .. } => Act::Type(src, tag),
            Op::IncAndJLessN { ra, rb, .. } => Act::Step(ra, rb),
            Op::GetLength { dst, obj } => Act::Length(dst, obj),
            Op::GetByVal { dst, obj, key } if list(obj) => Act::Item(dst, obj, Reg(key)),
            Op::GetByIdx { dst, obj, idx } if list(obj) && !self.targets.variable(self.prep, self.body, &self.webs, input[&obj], idx) => Act::Item(dst, obj, Int(idx.into())),
            Op::PutByVal { obj, key, val } => Act::Store(obj, Reg(key), val),
            Op::GetById { dst, obj, atom, .. } => match named(self.prep, atom) { Some(b"push") => Act::Method(dst, obj, "push"), Some(b"pop") => Act::Method(dst, obj, "pop"), _ => Act::Other },
            Op::CallProp0 { dst, obj, atom, .. } if named(self.prep, atom) == Some(b"pop") => Act::Pop(dst, obj, None),
            Op::CallProp1 { dst, obj, a0, atom, .. } => match named(self.prep, atom) {
                Some(b"push") => Act::Push(dst, obj, a0, None),
                Some(b"charCodeAt") => Act::Code(dst, obj, a0, None),
                _ => self.function(dst, self.method(atom), a0, None, None),
            },
            Op::CallProp2 { dst, a0, a1, atom, .. } => self.function(dst, self.method(atom), a0, Some(a1), None),
            Op::CallThis0 { dst, callee, this_r } if method(callee) == Some(b"pop") => Act::Pop(dst, this_r, Some(callee)),
            Op::CallThis1 { dst, callee, this_r, a0 } => match method(callee) {
                Some(b"push") => Act::Push(dst, this_r, a0, Some(callee)),
                Some(b"charCodeAt") => Act::Code(dst, this_r, a0, Some(callee)),
                _ => self.function(dst, self.builtin(input[&callee]), a0, None, None),
            },
            Op::CallThis2 { dst, callee, a0, a1, .. } => self.function(dst, self.builtin(input[&callee]), a0, Some(a1), None),
            Op::Call { dst, base, argc: 3 } => self.function(dst, self.builtin(input[&base]), base + 2, Some(base + 3), Some(base + 4)),
            Op::Call1 { dst, callee, a0 } => self.function(dst, self.builtin(input[&callee]), a0, None, None),
            Op::Call2 { dst, callee, a0, a1 } => self.function(dst, self.builtin(input[&callee]), a0, Some(a1), None),
            Op::Call3 { dst, callee, a0, a1, a2 } => self.function(dst, self.builtin(input[&callee]), a0, Some(a1), Some(a2)),
            _ => Act::Other,
        }
    }
    fn function(&self, dst: u8, bid: Option<&'static str>, a: u8, b: Option<u8>, c: Option<u8>) -> Act {
        self.numeric(bid, 1 + usize::from(b.is_some()) + usize::from(c.is_some())).map_or(Act::Other, |(bid, _)| Act::Function(dst, bid, a, b, c))
    }

    /// The outermost loops of a fitting size that gain from a copy, or all of a function that mostly computes.
    pub(super) fn find_loops(&self, leaves: &[bool]) -> Vec<Loop> {
        let mut last: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, inst) in self.fa.insts.iter().enumerate() {
            if let Some(t) = inst.op.jump_target().map(|t| self.fa.pc_to_idx[&t]).filter(|&t| t <= i) { last.entry(t).and_modify(|e| *e = i.max(*e)).or_insert(i); }
        }
        let end = self.fa.insts.len() - 1;
        if end < LONG && super::is_numeric(self.prep, self.fa) && let Some(l) = self.loop_at(0, end, self.turns(0, end, leaves) || !leaves.contains(&true)) {
            l.entries.borrow_mut().insert(0);
            return vec![l];
        }
        let mut found: Vec<Loop> = Vec::new();
        for (from, to) in last {
            if to - from >= 4 * LONG || found.last().is_some_and(|l| l.to >= from) { continue; }
            found.extend(self.loop_at(from, to, self.turns(from, to, leaves)).filter(|l| to - from < LONG || l.lists.values().any(|l| l.view.is_some())));
        }
        found
    }
    /// Can a loop go round without any of `leaves`?
    fn turns(&self, from: usize, to: usize, leaves: &[bool]) -> bool {
        let mut rest: BTreeSet<usize> = (from..=to).filter(|&i| !leaves[i]).collect();
        loop {
            let kept: BTreeSet<usize> = rest.iter().copied().filter(|&i| op_normal_succs(self.fa.insts[i].op, i, self.fa.insts.len(), &self.fa.pc_to_idx).into_iter().flatten().any(|s| rest.contains(&s))).collect();
            if kept.len() == rest.len() { return !kept.is_empty(); }
            rest = kept;
        }
    }
    fn loop_at(&self, from: usize, to: usize, calm: bool) -> Option<Loop> {
        let fa = self.fa;
        let has = |i: usize| (from..=to).contains(&i);
        if self.runs.values().any(|run| run.puts.iter().any(|&i| has(i))) { return None; }
        let names: BTreeSet<usize> = (from..=to).flat_map(|i| {
            op_use_def(fa.insts[i].op, fa.meta.num_regs).0.iter().filter_map(move |r| self.webs.input[i].get(&r).copied()).chain(self.webs.output[i].values().copied())
        }).collect();

        let mut e = Evidence { num: names.iter().copied().filter(|&w| self.flat.contains(&w) || (self.kinds[w] != 0 && self.kinds[w] & !kinds::NUMBER == 0)).collect(), calm, ..Evidence::default() };
        e.views = names.iter().filter_map(|&w| Some((w, self.targets.view(self.prep, self.body, &self.webs, w)?))).collect();
        loop {
            let size = (e.num.len(), e.int.len(), e.index.len(), e.list.len());
            for i in from..=to { self.gather(i, &mut e); }
            if (e.num.len(), e.int.len(), e.index.len(), e.list.len()) == size { break; }
        }
        // A handler reads the usual names.
        let handled: BTreeSet<usize> = fa.handlers.iter().filter(|h| (from..=to).any(|i| (h.try_start as usize..h.try_end as usize).contains(&fa.insts[i].pc)))
            .flat_map(|h| self.webs.input[fa.pc_to_idx[&(h.handler_pc as usize)]].values().copied()).collect();
        // The code has the constants from outside.
        let given = |w: usize| self.literal(w).is_some() && !has(self.webs.defs[w][0]);
        let mut raw: BTreeSet<usize> = names.iter().copied().filter(|w| e.num.contains(w) && self.again[*w].is_none() && !given(*w) && !handled.contains(w) && !self.flat.contains(w) && !self.types.contains_key(w)).collect();
        loop {
            let kept: BTreeSet<usize> = raw.iter().copied().filter(|&w| self.webs.defs[w].iter().all(|&i| !has(i) || self.makes(i, &e)) && (from..=to).any(|i| self.takes(i, w, &raw, &e))).collect();
            if kept.len() == raw.len() { break; }
            raw = kept;
        }
        let fixed: BTreeSet<usize> = raw.iter().copied().filter(|&w| !self.webs.defs[w].iter().any(|&i| has(i))).collect();
        let mut doubles = BTreeSet::new();
        let ranges = loop {
            loop {
                let size = doubles.len();
                for i in from..=to { self.fractions(i, &raw, &fixed, &e, &mut doubles); }
                if doubles.len() == size { break; }
            }
            match self.ranges(from..=to, &raw, &fixed, &e, &doubles) { Ok(ranges) => break ranges, Err(web) => { doubles.insert(web); } }
        };
        let gains = |i: usize| match self.act(i) {
            Act::Length(..) | Act::Code(..) => true,
            Act::Pop(..) | Act::Push(..) => calm,
            Act::Item(_, _, Reg(k)) => raw.contains(&self.webs.input[i][&k]),
            Act::Store(_, Reg(k), _) => calm && raw.contains(&self.webs.input[i][&k]),
            Act::Math(_, Reg(a), ..) | Act::Compare(_, a, _) | Act::Step(a, _) => raw.contains(&self.webs.input[i][&a]),
            _ => false,
        };
        if (from..=to).filter(|&i| gains(i)).count() < 2 { return None; }
        let numbers = |w: usize| (from..=to).any(|i| match self.act(i) { Act::Item(d, o, _) => self.webs.input[i][&o] == w && raw.contains(&self.webs.output[i][&d]), Act::Store(o, _, v) => self.webs.input[i][&o] == w && raw.contains(&self.webs.input[i][&v]), _ => false });
        let viewed: BTreeSet<usize> = e.list.iter().copied().filter(|&w| numbers(w)).collect();
        let nums: BTreeMap<usize, Num> = raw.into_iter().map(|w| (w, if doubles.contains(&w) { Num::Double } else { Num::Whole(ranges.get(&w).copied().unwrap_or(INT32)) })).collect();
        let any = |w: usize, is: &dyn Fn(Act) -> Option<u8>| (from..=to).any(|i| is(self.act(i)).is_some_and(|o| self.webs.input[i][&o] == w));
        let lists: BTreeMap<usize, List> = e.list.into_iter().map(|w| (w, List {
            view: e.views.get(&w).copied(),
            look: if e.views.contains_key(&w) { "LN_LOOK_AGAIN" } else if any(w, &|act| if let Act::Code(_, o, ..) = act { Some(o) } else { None }) { "LN_LOOK_TEXT" } else if viewed.contains(&w) { "LN_LOOK_VIEW" } else { "LN_LOOK" },
            want: [
                any(w, &|act| if let Act::Length(_, o) = act { Some(o) } else { None }),
                any(w, &|act| if let Act::Push(_, o, ..) | Act::Method(_, o, "push") = act { Some(o) } else { None }),
                any(w, &|act| if let Act::Pop(_, o, _) | Act::Method(_, o, "pop") = act { Some(o) } else { None }),
            ].iter().rev().fold(0, |bits, &wants| bits << 1 | u8::from(wants)) << 1,
        })).collect();
        let mut exact = BTreeSet::new();
        let mut bails = BTreeSet::new();
        for g in 0..self.groups.len() {
            if !self.groups[g].all_planned() { continue; }
            let mut accesses = 0usize;
            let mut safe = true;
            let mut g_bails = Vec::new();
            for i in from..=to {
                let op = fa.insts[i].op;
                let act = self.act(i);
                let is_g = matches!(act, Act::Other) && match op {
                    Op::GetById { obj, atom, .. } if !self.body.forms.contains_key(&i) => {
                        self.grouped(i, obj, (atom, Part::Read)).is_some_and(|(gg, f)| gg == g && self.groups[g].at[f >> 16] != 0)
                            && self.read_method(atom, &self.u(i, obj)).is_none()
                    }
                    Op::PutById { obj, atom, .. } if !self.body.forms.contains_key(&i) => {
                        self.grouped(i, obj, (atom, Part::Store)).is_some_and(|(gg, f)| gg == g && self.groups[g].at[f >> 16] != 0)
                    }
                    _ => false,
                };
                if is_g { accesses += 1; continue; }
                if !self.after[i].contains(&(g, Fact::Plan)) { continue; }
                if self.body.cold.contains(&i) && self.throw(i) == "return SV_EMPTY;" { continue; }
                let pure = !self.body.forms.contains_key(&i) && match op {
                    Op::Mov { .. } | Op::LoadUndef(_) | Op::LoadNull(_) | Op::LoadTrue(_) | Op::LoadFalse(_) | Op::LoadZero(_) | Op::LoadI8 { .. }
                    | Op::LoadThis(_) | Op::GetUpval { .. } | Op::GetUpvals { .. } | Op::LoadCell { .. } | Op::StrictEq { .. } | Op::StrictNeq { .. } | Op::Not { .. }
                    | Op::Jmp { .. } | Op::Jmp32 { .. } | Op::JTrue { .. } | Op::JFalse { .. } | Op::JNullish { .. } | Op::JNotNullish { .. }
                    | Op::JStrictEq { .. } | Op::JStrictNeq { .. } | Op::JStrictEqI8 { .. } | Op::JStrictNeqI8 { .. } => true,
                    Op::LoadI32 { dst, .. } => nums.contains_key(&self.webs.output[i][&dst]) || self.only_bits(self.webs.output[i][&dst]),
                    _ => match act {
                        Act::Math(d, ..) | Act::Negate(d, ..) => nums.contains_key(&self.webs.output[i][&d]),
                        _ => false,
                    },
                };
                if pure { continue; }
                let bail = !self.body.forms.contains_key(&i) && match act {
                    Act::Method(_, o, "push" | "pop") | Act::Push(_, o, ..) if calm && lists.contains_key(&self.webs.input[i][&o]) => true,
                    Act::Length(_, o) if lists.contains_key(&self.webs.input[i][&o]) => true,
                    Act::Other => match op {
                        Op::GetById { obj, atom, .. } => self.grouped(i, obj, (atom, Part::Read)).is_none() && self.read_method(atom, &self.u(i, obj)).is_none(),
                        Op::NewArray { .. } | Op::ArrayPush { .. } => true,
                        Op::Call1 { callee, .. } => self.is_holder_call(self.webs.input[i][&callee], 1),
                        Op::Call2 { callee, .. } => self.is_holder_call(self.webs.input[i][&callee], 2),
                        _ => false,
                    },
                    _ => false,
                };
                if bail { g_bails.push(i); continue; }
                safe = false;
                break;
            }
            if safe && accesses >= 2 { exact.insert(g); bails.extend(g_bails); }
        }
        Some(Loop { from, to, entries: RefCell::default(), nums, fixed, lists, exact, bails, calm, exits: RefCell::default() })
    }

    /// Follow one instruction from numbers to numbers.
    fn gather(&self, i: usize, e: &mut Evidence) {
        let (input, output) = (&self.webs.input[i], &self.webs.output[i]);
        let web = |x: Operand| if let Reg(r) = x { Some(input[&r]) } else { None };
        match self.act(i) {
            Act::Constant(d, _) => { e.num.insert(output[&d]); }
            Act::Copy(d, s) => {
                let (d, s) = (output[&d], input[&s]);
                if e.num.contains(&d) || e.num.contains(&s) { e.num.extend([d, s]); }
                if e.int.contains(&d) { e.int.insert(s); }
                if e.index.contains(&d) { e.index.insert(s); }
            }
            Act::Math(d, a, b, op) => {
                let d = output[&d];
                if op == ADD {
                    if [a, b].iter().any(|&x| web(x).is_some_and(|w| self.kinds[w] & kinds::NUMBER == 0 && self.kinds[w] != kinds::BOOL)) { return; }
                    // An operand of any kind is most likely a number as well, but not one that a text was given to.
                    let plain = |x: Operand| web(x).is_none_or(|w| e.num.contains(&w) || matches!(self.kinds[w], kinds::ANY | kinds::BOOL));
                    if [a, b].iter().all(|&x| plain(x)) && [a, b].iter().any(|&x| web(x).is_none_or(|w| e.num.contains(&w))) { e.num.insert(d); }
                    if !e.num.contains(&d) { return; }
                }
                e.num.extend([a, b].into_iter().filter_map(web).chain([d]));
                if is_bits(op) { e.int.insert(d); }
                if e.int.contains(&d) && !matches!(op, 2 | 3) { e.int.extend([a, b].into_iter().filter_map(web)); }
                if e.index.contains(&d) && matches!(op, 0..=2 | ADD) { e.index.extend([a, b].into_iter().filter_map(web)); }
            }
            Act::Negate(d, s) => e.num.extend([output[&d], input[&s]]),
            // Few comparisons are of texts.
            Act::Compare(_, a, b) | Act::Step(a, b) => if [a, b].iter().all(|&r| self.kind(i, r) & kinds::NUMBER != 0) { e.num.extend([input[&a], input[&b]]); },
            Act::Length(d, o) => { e.list.insert(input[&o]); e.num.insert(output[&d]); e.int.insert(output[&d]); }
            Act::Item(_, o, k) | Act::Store(o, k, _) => {
                let view = e.views.get(&input[&o]).copied();
                if view.is_some() { e.list.insert(input[&o]); }
                if let (Some(kind), Act::Item(d, ..)) = (view, self.act(i)) { e.num.insert(output[&d]); if kind < 7 { e.int.insert(output[&d]); } }
                let Some(k) = web(k) else { return };
                if e.num.contains(&k) { e.list.insert(input[&o]); }
                if e.list.contains(&input[&o]) { e.num.insert(k); e.int.insert(k); e.index.insert(k); }
            }
            Act::Code(d, o, k, _) => { e.list.insert(input[&o]); e.num.extend([input[&k], output[&d]]); e.int.extend([input[&k], output[&d]]); e.index.insert(input[&k]); }
            Act::Push(_, o, ..) | Act::Pop(_, o, _) => { e.list.insert(input[&o]); }
            Act::Function(d, bid, a, b, c) => {
                let args = [Some(a), b, c].map(|r| Some(input[&r?]));
                e.num.extend(args.into_iter().flatten().chain([output[&d]]));
                if matches!(bid, "MATH_FLOOR" | "MATH_CEIL" | "MATH_TRUNC" | "MATH_IMUL") { e.int.insert(output[&d]); }
                if bid == "MATH_IMUL" { e.int.extend(args.into_iter().flatten()); }
                if e.index.contains(&output[&d]) && matches!(bid, "MATH_ABS" | "MATH_MIN" | "MATH_MAX") { e.index.extend(args.into_iter().flatten()); }
            }
            _ => {}
        }
    }
    /// Can instruction `i` give a plain number?
    fn makes(&self, i: usize, e: &Evidence) -> bool {
        let input = &self.webs.input[i];
        let num = |x: Operand| if let Reg(r) = x { e.num.contains(&input[&r]) } else { true };
        match self.act(i) {
            Act::Constant(..) | Act::Negate(..) | Act::Length(..) | Act::Code(..) | Act::Function(..) | Act::Step(..) => true,
            Act::Pop(..) => e.calm,
            Act::Copy(_, s) => num(Reg(s)),
            Act::Math(_, a, b, op) => op != ADD || [a, b].iter().all(|&x| num(x) || matches!(x, Reg(r) if self.kind(i, r) == kinds::BOOL)),
            Act::Item(_, o, k) => e.list.contains(&input[&o]) && num(k),
            _ => false,
        }
    }
    /// Can it read `web` as one?
    fn takes(&self, i: usize, web: usize, raw: &BTreeSet<usize>, e: &Evidence) -> bool {
        let input = &self.webs.input[i];
        let is = |r: u8| input.get(&r) == Some(&web);
        let any = |x: Operand| matches!(x, Reg(r) if is(r));
        if let Op::Ret(r) = self.fa.insts[i].op { return is(r); }
        match self.act(i) {
            Act::Copy(d, s) => is(s) && raw.contains(&self.webs.output[i][&d]),
            Act::Math(_, a, b, _) => any(a) || any(b),
            Act::Negate(_, s) | Act::Truth(s) | Act::Type(s, _) => is(s),
            Act::Compare(_, a, b) | Act::Step(a, b) => is(a) || is(b),
            Act::Equal(a, b) => is(a) || any(b),
            Act::Item(_, o, k) => any(k) && e.list.contains(&input[&o]),
            Act::Store(o, k, v) => (any(k) || is(v)) && e.list.contains(&input[&o]),
            Act::Code(_, _, k, _) => is(k),
            Act::Push(_, _, v, _) => is(v),
            Act::Function(_, _, a, b, c) => is(a) || b.is_some_and(is) || c.is_some_and(is),
            _ => false,
        }
    }
    /// Which names hold numbers that need not be whole?
    fn fractions(&self, i: usize, raw: &BTreeSet<usize>, fixed: &BTreeSet<usize>, e: &Evidence, doubles: &mut BTreeSet<usize>) {
        let (input, output) = (&self.webs.input[i], &self.webs.output[i]);
        let broken = |x: Operand, doubles: &BTreeSet<usize>| matches!(x, Reg(r) if doubles.contains(&input[&r]) || self.literal(input[&r]).is_some_and(|n| !is_whole(n)));
        // A number from outside takes the form of the ones that it meets.
        let meet = |of: &[Operand], doubles: &mut BTreeSet<usize>| for &x in of { if let Reg(r) = x && fixed.contains(&input[&r]) && !e.int.contains(&input[&r]) && !e.index.contains(&input[&r]) { doubles.insert(input[&r]); } };
        let to = |d: u8| Some(output[&d]).filter(|w| raw.contains(w));
        match self.act(i) {
            Act::Constant(d, n) if !is_whole(n) => doubles.extend(to(d)),
            Act::Copy(d, s) | Act::Negate(d, s) if broken(Reg(s), doubles) => doubles.extend(to(d)),
            Act::Math(d, a, b, op) if !is_bits(op) && (op == 3 || broken(a, doubles) || broken(b, doubles)) => { doubles.extend(to(d)); meet(&[a, b], doubles); }
            Act::Compare(_, a, b) if broken(Reg(a), doubles) || broken(Reg(b), doubles) => meet(&[Reg(a), Reg(b)], doubles),
            Act::Item(d, ..) | Act::Pop(d, ..) => doubles.extend(to(d).filter(|w| !e.int.contains(w) && !e.index.contains(w))),
            Act::Function(d, bid, a, b, c) => {
                let any = [Some(a), b, c].into_iter().flatten().any(|r| broken(Reg(r), doubles));
                if matches!(bid, "MATH_SQRT" | "MATH_POW") || (any && matches!(bid, "MATH_ABS" | "MATH_MIN" | "MATH_MAX")) { doubles.extend(to(d)); }
            }
            _ => {}
        }
    }
    /// The range of each whole number, or a name whose numbers are not exact.
    fn ranges(&self, all: std::ops::RangeInclusive<usize>, raw: &BTreeSet<usize>, fixed: &BTreeSet<usize>, e: &Evidence, doubles: &BTreeSet<usize>) -> Result<BTreeMap<usize, Range>, usize> {
        // A number that the first loop passes on is only tested against its range, so a guess does.
        let mut known: BTreeMap<usize, Range> = raw.difference(doubles).filter(|w| self.webs.defs[**w].iter().any(|i| !all.contains(i))).map(|&w| (w, if fixed.contains(&w) { INT32 } else { SMALL })).collect();
        let mut capped = BTreeSet::new();
        for round in 0.. {
            let mut changed = BTreeSet::new();
            for i in all.clone() {
                let (input, output) = (&self.webs.input[i], &self.webs.output[i]);
                let of = |x: Operand| match x {
                    Int(n) => Some((n.into(), n.into())),
                    Reg(r) => match self.literal(input[&r]) {
                        Some(n) if is_whole(n) => Some((n as i64, n as i64)),
                        _ if !raw.contains(&input[&r]) || doubles.contains(&input[&r]) => Some(INT32),
                        _ => known.get(&input[&r]).copied(),
                    },
                };
                let made = match self.act(i) {
                    Act::Constant(d, n) => Some((d, Some((n as i64, n as i64)))),
                    Act::Copy(d, s) => Some((d, of(Reg(s)))),
                    Act::Math(d, a, b, op) => Some((d, if let (Some(a), Some(b)) = (of(a), of(b)) {
                        let r = range_of(op, a, b).or((op == 2 && e.index.contains(&output[&d])).then_some(INT32));
                        if r.is_none() && raw.contains(&output[&d]) && !doubles.contains(&output[&d]) { return Err(output[&d]); }
                        r
                    } else { None })),
                    Act::Step(a, _) => Some((a, of(Reg(a)).map(|r| (r.0 + 1, r.1 + 1)))),
                    Act::Negate(d, s) => Some((d, of(Reg(s)).map(|r| (-r.1, -r.0)))),
                    Act::Length(d, _) => Some((d, Some((0, INT32.1)))),
                    Act::Code(d, ..) => Some((d, Some((0, 0xffff)))),
                    Act::Item(d, o, _) if let Some(&kind) = e.views.get(&input[&o]) && let Read::Whole(_, r) = element(kind, 0, "") => Some((d, Some(r))),
                    Act::Item(d, ..) | Act::Pop(d, ..) => Some((d, Some(INT32))),
                    Act::Function(d, "MATH_MIN" | "MATH_MAX", a, Some(b), c) => Some((d, if let (Some(a), Some(b), Some(c)) = (of(Reg(a)), of(Reg(b)), of(Reg(c.unwrap_or(b)))) { Some((a.0.min(b.0).min(c.0), a.1.max(b.1).max(c.1))) } else { None })),
                    Act::Function(d, "MATH_ABS", a, ..) => Some((d, of(Reg(a)).map(|r| (0, r.1.max(-r.0))))),
                    Act::Function(d, ..) => Some((d, Some(INT32))),
                    _ => None,
                };
                let Some((d, Some(r))) = made else { continue };
                let web = output[&d];
                if !raw.contains(&web) || doubles.contains(&web) || capped.contains(&web) { continue; }
                let old = known.get(&web).copied().unwrap_or(r);
                let new = (old.0.min(r.0), old.1.max(r.1));
                if known.insert(web, new) != Some(new) { changed.insert(web); }
            }
            if changed.is_empty() { break; }
            // What still grows gets a limit, and a test where it is computed.
            if round > 3 { for w in changed { known.insert(w, if within(known[&w], INT32) { INT32 } else { (INT32.0, u32::MAX.into()) }); capped.insert(w); } }
        }
        Ok(known)
    }

    fn read(&self, i: usize, x: Operand) -> Read {
        let r = match x { Int(n) => return Read::Whole(format!("INT64_C({n})"), (n.into(), n.into())), Reg(r) => r };
        let web = self.webs.input[i][&r];
        match (self.literal(web), self.num(web)) {
            (Some(n), _) => Read::constant(n),
            (_, Some(Num::Whole(range))) => Read::Whole(format!("i{web}"), range),
            (_, Some(Num::Double)) => Read::Double(format!("d{web}")),
            _ => Read::Value(self.name(web)),
        }
    }
    /// `x` as an integer, in `code` that leaves when it is none.
    fn whole(x: Read, name: &str, code: &mut String, leave: &str) -> (String, Range) {
        match x {
            Read::Whole(x, range) => return (x, range),
            Read::Double(x) => { let _ = write!(code, "int64_t {name} = ln_integer({x}); if (UNLIKELY({name} == INT64_MIN)) {leave} "); }
            Read::Value(x) => { let _ = write!(code, "uint32_t {name}_v = {x}; if (UNLIKELY(TAG({name}_v) != STAG_SMI)) {leave} int32_t {name} = (int32_t){name}_v >> 3; "); return (name.to_owned(), SMALL); }
        }
        (name.to_owned(), (-EXACT, EXACT))
    }
    fn double(x: Read, name: &str, code: &mut String, leave: &str) -> String {
        match x {
            Read::Whole(x, _) => format!("(double)({x})"),
            Read::Double(x) => x,
            Read::Value(x) => { let _ = write!(code, "double {name}; if (UNLIKELY(!ln_f64(cage, {x}, &{name}))) {leave} "); name.to_owned() }
        }
    }
    /// The lowest 32 bits of it.
    fn bits(x: Read, name: &str, code: &mut String, leave: &str) -> (String, Range) {
        match x {
            Read::Whole(x, range) => (if within(range, INT32) { format!("(int32_t)({x})") } else { format!("(int32_t)(uint32_t)(uint64_t)({x})") }, as_bits(range)),
            Read::Double(x) => (format!("js_to_i32({x})"), INT32),
            Read::Value(x) => { let _ = write!(code, "int32_t {name}; if (UNLIKELY(!ln_i32(cage, {x}, &{name}))) {leave} "); (name.to_owned(), INT32) }
        }
    }
    /// Give `x` to `d`, unless that takes another form.
    fn give(&self, i: usize, d: u8, x: Read, leave: &str) -> String {
        let web = self.webs.output[i][&d];
        match (self.num(web), x) {
            (Some(Num::Whole(to)), Read::Whole(x, r)) if within(r, to) => format!("i{web} = {x}; "),
            (Some(Num::Whole(to)), Read::Whole(x, _)) => format!("int64_t x = {x}; if (UNLIKELY({})) {leave} i{web} = x; ", outside("x", to)),
            (Some(Num::Whole(to)), Read::Double(x)) => format!("int64_t x = ln_integer({x}); if (UNLIKELY({})) {leave} i{web} = x; ", outside("x", to)),
            (Some(Num::Whole(to)), Read::Value(x)) => format!("int64_t x = ln_integer_of(cage, {x}); if (UNLIKELY({})) {leave} i{web} = x; ", outside("x", to)),
            (Some(Num::Double), Read::Value(x)) => format!("double x; if (UNLIKELY(!ln_f64(cage, {x}, &x))) {leave} d{web} = x; "),
            (Some(Num::Double), Read::Whole(x, _)) => format!("d{web} = (double)({x}); "),
            (Some(Num::Double), Read::Double(x)) => format!("d{web} = {x}; "),
            (None, Read::Whole(x, r)) if within(r, SMALL) => format!("{} = SMI({x}); ", self.d(i, d)),
            (None, Read::Whole(x, _)) => format!("int64_t x = {x}; if (UNLIKELY(!LN_FITS(x))) {leave} {} = SMI(x); ", self.d(i, d)),
            (None, Read::Double(x)) => format!("uint32_t x = ln_small(vm, {x}); if (UNLIKELY(x == SV_EMPTY)) {leave} {} = x; ", self.d(i, d)),
            (None, Read::Value(x)) => format!("{} = {x}; ", self.d(i, d)),
        }
    }
    /// Take what a condition decides.
    fn decide(&mut self, i: usize, cond: &str) {
        let op = self.fa.insts[i].op;
        let cond = if matches!(op, Op::StrictNeq { .. } | Op::JStrictNeq { .. } | Op::JStrictNeqI8 { .. } | Op::Not { .. } | Op::JFalse { .. }) { format!("!({cond})") } else { cond.to_owned() };
        if let Some(target) = op.jump_target() { self.branch(i, &cond, target); return; }
        for &dst in self.webs.output[i].keys() { let _ = writeln!(self.out, "{} = SVB({cond});", self.d(i, dst)); }
    }

    /// The instruction as the first loop runs it.
    fn usual(&mut self, i: usize) {
        for r in op_use_def(self.fa.insts[i].op, self.fa.meta.num_regs).0.iter() {
            let Some(&web) = self.webs.input[i].get(&r) else { continue };
            let code = match self.plain(web) {
                Some(Num::Whole(range)) if !within(range, SMALL) => format!("if (UNLIKELY(!LN_FITS(i{web}))) {} ", self.leave(i)),
                Some(Num::Double) if self.unboxed.contains(&web) => format!("{} = SV_EMPTY; ", self.name(web)),
                Some(Num::Double) => format!("if (UNLIKELY(({} = ln_small(vm, d{web})) == SV_EMPTY)) {} ", self.name(web), self.leave(i)),
                _ => continue,
            };
            self.out += &code;
        }
        self.operation(i);
    }
    fn copied_inst(&mut self, i: usize) {
        let start = self.out.len();
        if self.typed(i) {
            // What is no plain number here is read as a value.
            let boxes: String = op_use_def(self.fa.insts[i].op, self.fa.meta.num_regs).0.iter()
                .filter(|r| self.webs.input[i].get(r).is_some_and(|&web| self.num(web).is_none()) && !self.reads_number(i, *r)).map(|r| self.need(i, r)).collect();
            self.out.insert_str(start, &boxes);
            for &g in &self.reset[i] { let _ = write!(self.out, "g{g} = (LView *)1; "); }
        } else {
            self.usual(i);
            // Whatever else changes an array tells the runtime first, and `slow` takes that into account.
            match self.fa.insts[i].op {
                Op::PutByVal { obj, .. } | Op::PutByIdx { obj, .. } | Op::ArrayPush { arr: obj, .. } => self.out += &self.changed(i, obj),
                Op::PutById { obj, atom, .. } if super::is_length(self.prep, atom) => self.out += &self.changed(i, obj),
                _ => if let Act::Push(_, o, ..) | Act::Pop(_, o, _) = self.act(i) { self.out += &self.changed(i, o); },
            }
        }
        let made = self.webs.output[i].values().chain(match self.fa.insts[i].op { Op::IterNext { dst, .. } => self.webs.input[i].get(&dst), _ => None });
        let lists = &self.copied().expect("a copy").lists;
        let new: String = made.filter(|w| self.again[**w].is_none()).filter_map(|w| Some(format!("{}f{w} = 0; ", lists.get(w)?.now(*w, "LT_ASK")))).collect();
        self.out += &new;
        self.out.push('\n');
        if self.out[start..].contains(&self.leave(i)) { self.copied().expect("a copy").exits.borrow_mut().insert(i); }
    }

    /// The code of an instruction over plain numbers and known lists, if it has one.
    #[allow(clippy::too_many_lines)]
    fn typed(&mut self, i: usize) -> bool {
        let act = self.act(i);
        let leave = self.leave(i);
        let mut code = "{ ".to_owned();
        let known = |x: &Read| !matches!(x, Read::Value(_));
        let is_num = |l: &Self, d: u8| l.num(l.webs.output[i][&d]).is_some();
        match act {
            Act::Constant(d, n) if is_num(self, d) => code += &self.give(i, d, Read::constant(n), &leave),
            Act::Copy(d, s) => {
                let x = self.read(i, Reg(s));
                if !is_num(self, d) && !known(&x) { return false; }
                code += &self.give(i, d, x, &leave);
            }
            Act::Math(d, a, b, op) => {
                let [x, y] = [a, b].map(|x| match x {
                    Reg(r) if self.kind(i, r) == kinds::BOOL => Read::Whole(format!("({} == SV_TRUE)", self.u(i, r)), (0, 1)),
                    x => self.read(i, x),
                });
                if !is_num(self, d) && !(known(&x) && known(&y)) { return false; }
                let x = self.math(op, x, y, self.num(self.webs.output[i][&d]), &mut code, &leave);
                code += &self.give(i, d, x, &leave);
            }
            Act::Negate(d, s) => {
                let x = match self.read(i, Reg(s)) {
                    Read::Whole(x, r) => { if r.0 <= 0 && r.1 >= 0 { let _ = write!(code, "if (UNLIKELY({x} == 0)) {leave} "); } Read::Whole(format!("-(int64_t)({x})"), (-r.1, -r.0)) }
                    x if known(&x) || is_num(self, d) => Read::Double(format!("-({})", Self::double(x, "a", &mut code, &leave))),
                    _ => return false,
                };
                code += &self.give(i, d, x, &leave);
            }
            Act::Compare(op, a, b) => {
                let (Some(x), Some(y)) = (Some(self.read(i, Reg(a))).filter(known), Some(self.read(i, Reg(b))).filter(known)) else { return false };
                self.decide(i, &Self::order(x, ["<", "<=", ">", ">="][op as usize], y));
                return true;
            }
            Act::Equal(a, b) => {
                let cond = match (self.read(i, Reg(a)), self.read(i, b)) {
                    // Constants have better tests.
                    (Read::Value(v), Read::Whole(n, r)) | (Read::Whole(n, r), Read::Value(v)) if r.0 != r.1 => {
                        if !within(r, SMALL) { let _ = write!(self.out, "if (UNLIKELY(!LN_FITS({n}))) {leave} "); }
                        format!("ln_seq_int(vm, {v}, SMI({n}))")
                    }
                    (Read::Value(v), Read::Double(d)) | (Read::Double(d), Read::Value(v)) => { let _ = write!(self.out, "double same{i}; "); format!("(ln_f64(cage, {v}, &same{i}) && same{i} == {d})") }
                    (Read::Value(_), _) | (_, Read::Value(_)) => return false,
                    (x, y) => Self::order(x, "==", y),
                };
                self.decide(i, &cond);
                return true;
            }
            Act::Truth(c) => {
                let cond = match self.read(i, Reg(c)) { Read::Whole(x, _) => format!("{x} != 0"), Read::Double(x) => format!("({x} < 0 || {x} > 0)"), Read::Value(_) => return false };
                self.decide(i, &cond);
                return true;
            }
            Act::Type(s, tag) => {
                if !known(&self.read(i, Reg(s))) { return false; }
                self.decide(i, &u8::from((tag & 0x7f == 3) != (tag >> 7 != 0)).to_string());
                return true;
            }
            Act::Step(a, b) => {
                let (x, y) = (self.read(i, Reg(a)), self.read(i, Reg(b)));
                let web = self.webs.output[i][&a];
                let Some(num) = self.num(web) else { return false };
                let y = if known(&y) { y } else { Read::Double(Self::double(y, "y", &mut code, &leave)) };
                let next = self.math(0, x, Read::Whole("1".to_owned(), (1, 1)), Some(num), &mut code, &leave);
                code += &self.give(i, a, next, &leave);
                self.out += &code;
                self.decide(i, &Self::order(if let Num::Whole(r) = num { Read::Whole(format!("i{web}"), r) } else { Read::Double(format!("d{web}")) }, "<", y));
            }
            Act::Function(d, bid, a, b, c) => return self.call_function(i, d, bid, a, b, c),
            _ => return self.on_list(i, act),
        }
        if !matches!(act, Act::Step(..)) { self.out += &code; }
        self.out.push('}');
        true
    }
    fn order(x: Read, op: &str, y: Read) -> String {
        match (x, y) {
            (Read::Whole(x, _), Read::Whole(y, _)) => format!("{x} {op} {y}"),
            (x, y) => { let mut none = String::new(); let (x, y) = (Self::double(x, "a", &mut none, ""), Self::double(y, "b", &mut none, "")); format!("{x} {op} {y}") }
        }
    }
    /// The result of `x op y` for a name that holds `to`, in the numbering of `ln_binop`.
    fn math(&self, op: u32, x: Read, y: Read, to: Option<Num>, code: &mut String, leave: &str) -> Read {
        let range = |x: &Read| match x { Read::Whole(_, r) => Some(*r), Read::Value(_) => Some(SMALL), Read::Double(_) => None };
        if is_bits(op) {
            let ((x, a), (y, b)) = (Self::bits(x, "a", code, leave), Self::bits(y, "b", code, leave));
            let text = match op {
                5 => format!("({x} & {y})"),
                6 => format!("({x} | {y})"),
                7 => format!("({x} ^ {y})"),
                8 => format!("(int32_t)((uint32_t){x} << ({y} & 31))"),
                9 => format!("({x} >> ({y} & 31))"),
                _ => format!("(int64_t)((uint32_t){x} >> ({y} & 31))"),
            };
            return Read::Whole(text, range_of(op, a, b).unwrap_or(INT32));
        }
        // A name for whole numbers takes a product of any length, and tests it.
        let long = |a, b| (op == 2 && matches!(to, Some(Num::Whole(_))) && within(a, INT32) && within(b, INT32)).then_some((-(1 << 62), 1 << 62));
        let whole = if to == Some(Num::Double) || op == 3 { None } else { range(&x).zip(range(&y)).and_then(|(a, b)| range_of(op, a, b).or_else(|| long(a, b))) };
        let Some(range) = whole else {
            let (p, q) = (Self::double(x, "a", code, leave), Self::double(y, "b", code, leave));
            return Read::Double(match op { 1 => format!("({p} - {q})"), 2 => format!("({p} * {q})"), 3 => format!("({p} / {q})"), 4 => format!("aot_fmod({p}, {q})"), _ => format!("({p} + {q})") });
        };
        let ((x, a), (y, b)) = (Self::whole(x, "a", code, leave), Self::whole(y, "b", code, leave));
        match op {
            2 => {
                if a.0 < 0 || b.0 < 0 { let _ = write!(code, "if (UNLIKELY({x} == 0 || {y} == 0) && ({x} < 0 || {y} < 0)) {leave} "); }
                Read::Whole(format!("(int64_t)({x}) * ({y})"), range)
            }
            4 => {
                let _ = write!(code, "if (UNLIKELY({x} < 0) || UNLIKELY({y} <= 0)) {leave} ");
                Read::Whole(if within(a, INT32) && within(b, INT32) { format!("(int32_t)((uint32_t)({x}) % (uint32_t)({y}))") } else { format!("(int64_t)({x}) % ({y})") }, range)
            }
            _ => Read::Whole(format!("(int64_t)({x}) {} ({y})", if op == 1 { "-" } else { "+" }), range),
        }
    }
    fn call_function(&mut self, i: usize, d: u8, bid: &'static str, a: u8, b: Option<u8>, c: Option<u8>) -> bool {
        if self.num(self.webs.output[i][&d]).is_none() { return false; }
        let leave = self.leave(i);
        let mut code = "{ ".to_owned();
        let test = match self.fa.insts[i].op {
            Op::CallThis1 { callee, .. } | Op::CallThis2 { callee, .. } | Op::Call { base: callee, .. } | Op::Call1 { callee, .. } | Op::Call2 { callee, .. } | Op::Call3 { callee, .. } => format!("ln_is_native(cage, {}, BID_{bid})", self.u(i, callee)),
            Op::CallProp1 { obj, atom, ic, .. } | Op::CallProp2 { obj, atom, ic, .. } => {
                let (k, o) = (self.method_site(i, atom, ic), self.u(i, obj));
                format!("(ln_knows(cage, {o}, &meths[{k}].site) && ln_is_native(cage, ln_known_field(cage, {o}, &meths[{k}].site), BID_{bid}))")
            }
            _ => return false,
        };
        let _ = write!(code, "if (UNLIKELY(!{test})) {leave} ");
        let (x, y) = (self.read(i, Reg(a)), b.map(|b| self.read(i, Reg(b))));
        let mut most = |x: Read, y: Read, name: &str| match (x, y) {
            (Read::Whole(x, r), Read::Whole(y, s)) => Read::Whole(format!("({x} {} {y} ? (int64_t)({x}) : (int64_t)({y}))", if bid == "MATH_MIN" { "<" } else { ">" }), (r.0.min(s.0), r.1.max(s.1))),
            (x, y) => Read::Double(format!("{}({}, {})", if bid == "MATH_MIN" { "ibex_js_min" } else { "ibex_js_max" }, Self::double(x, "a", &mut code, &leave), Self::double(y, name, &mut code, &leave))),
        };
        let result = match (bid, x, y) {
            ("MATH_MIN" | "MATH_MAX", x, Some(y)) => { let x = most(x, y, "b"); if let Some(c) = c { most(x, self.read(i, Reg(c)), "c") } else { x } }
            ("MATH_IMUL", x, Some(y)) => { let ((x, _), (y, _)) = (Self::bits(x, "a", &mut code, &leave), Self::bits(y, "b", &mut code, &leave)); Read::Whole(format!("(int32_t)((uint32_t){x} * (uint32_t){y})"), INT32) }
            ("MATH_FLOOR" | "MATH_CEIL" | "MATH_TRUNC", Read::Whole(x, r), _) => Read::Whole(x, r),
            ("MATH_ABS", Read::Whole(x, r), _) => Read::Whole(format!("({x} < 0 ? -(int64_t)({x}) : (int64_t)({x}))"), (0, r.1.max(-r.0))),
            (_, x, y) => {
                let x = Self::double(x, "a", &mut code, &leave);
                let _ = write!(code, "double p = {x}; ");
                if let Some(y) = y { let y = Self::double(y, "b", &mut code, &leave); let _ = write!(code, "double q = {y}; "); }
                match bid {
                    "MATH_POW" => Read::Double("ln_pow(p, q)".to_owned()),
                    "MATH_SQRT" => Read::Double("sqrt(p)".to_owned()),
                    "MATH_ABS" => Read::Double("fabs(p)".to_owned()),
                    "MATH_FLOOR" => Read::Double("floor(p)".to_owned()),
                    "MATH_CEIL" => Read::Double("ceil(p)".to_owned()),
                    _ => Read::Double("trunc(p)".to_owned()),
                }
            }
        };
        code += &self.give(i, d, result, &leave);
        self.out += &code;
        self.out.push('}');
        true
    }

    /// Look at list `w` to read it, unless the loop knows it. `most` is the type that it most likely has.
    fn look_at(&self, w: usize, most: &str) -> String {
        let list = &self.copied().expect("a copy").lists[&w];
        format!("if (UNLIKELY(t{w} != {most}) && t{w} <= LT_ASK) {{ {}({w}, {}, {}u) {}}} ", list.look, self.name(w), list.want, list.seen(w))
    }
    /// The same to write to it with instruction `i`. The code for LT_LAZY goes before that for anything unexpected.
    fn open_at(&self, i: usize, w: usize, most: &str) -> (String, String) {
        let (o, list, k) = (self.name(w), &self.copied().expect("a copy").lists[&w], self.within.expect("a copy"));
        let (want, seen) = (list.want, list.seen(w));
        let look = if most == "LT_VALUES" { format!("if (UNLIKELY(t{w} == LT_ASK)) {{ LN_ASK({w}, {o}, {want}u) {seen}}} ") } else { format!("if (UNLIKELY(t{w} != {most}) && t{w} <= LT_ASK) {{ LN_LOOK_OPEN({w}, {o}, {want}u) {seen}}} ") };
        (format!("{look}Q{k}_{i}: ; "), format!("if (t{w} == LT_VALUES && f{w} == LT_LAZY) {{ f{w} = ln_may({o}, {want}u); goto Q{k}_{i}; }} else "))
    }
    /// The array behind list `w` has another length. Other names can hold the same one.
    fn aliases(&self, w: usize) -> String { self.copied().expect("a copy").lists.iter().filter(|&(&x, _)| x != w).map(|(&x, list)| format!("if (p{x} == p{w}) {{ {}}} ", list.now(x, "LT_ASK"))).collect() }
    /// The code after `code` for anything else than it expects.
    fn or_usual(&mut self, i: usize, code: &str, after: &str) -> bool {
        if let Some(lk) = self.within && self.loops[lk].bails.contains(&i) {
            self.out += code;
            self.out += &self.leave(i);
            self.out.push('}');
            return true;
        }
        self.out += code;
        self.out += "{ ";
        self.usual(i);
        let _ = write!(self.out, "{after}}} }}");
        true
    }
    #[allow(clippy::too_many_lines)]
    fn on_list(&mut self, i: usize, act: Act) -> bool {
        let (o, key) = match act { Act::Length(_, o) | Act::Method(_, o, _) | Act::Push(_, o, ..) | Act::Pop(_, o, _) => (o, None), Act::Item(_, o, k) | Act::Store(o, k, _) => (o, Some(k)), Act::Code(_, o, k, _) => (o, Some(Reg(k))), _ => return false };
        let (w, calm) = (self.webs.input[i][&o], self.copied().is_some_and(|l| l.calm));
        if !self.copied().is_some_and(|l| l.lists.contains_key(&w)) || (!calm && matches!(act, Act::Method(..) | Act::Push(..) | Act::Pop(..) | Act::Store(..))) { return false; }
        let changed = self.changed(i, o);
        let (o, leave) = (self.name(w), self.leave(i));
        let mut code = "{ ".to_owned();
        let num = if let Act::Length(d, _) | Act::Item(d, ..) | Act::Pop(d, ..) | Act::Code(d, ..) = act { self.num(self.webs.output[i][&d]) } else { None };
        let k = if let Some(k) = key {
            let k = self.read(i, k);
            if num.is_none() && matches!(k, Read::Value(_)) { return false; }
            Self::whole(k, "k", &mut code, &leave).0
        } else { String::new() };
        let at = format!("LIKELY((uint64_t)({k}) < n{w})");
        // The most likely kind of a typed array comes first, and the code for anything else is short.
        let view = self.copied().and_then(|l| l.lists[&w].view);
        let most = view.and_then(|kind| {
            let (more, then) = match act {
                Act::Item(d, ..) => match element(kind, w, &k) {
                    Read::Whole(x, r) if num.is_none() && !within(r, SMALL) => (format!("LIKELY(LN_FITS({x}))"), format!("{} = SMI({x});", self.d(i, d))),
                    Read::Double(_) if num.is_none() => return None,
                    x => ("1".to_owned(), self.give(i, d, x, &leave)),
                },
                Act::Store(_, _, v) => ("1".to_owned(), set_element(kind, w, &k, &self.read(i, Reg(v)))?),
                _ => return None,
            };
            let (at, l) = (format!("(uint64_t)({k}) < e{w} && {more}"), self.within.expect("a copy"));
            Some(format!("if (LIKELY({at})) A{l}_{i}: {{ {then} }} else {{ {}if ({at}) goto A{l}_{i}; ", self.look_at(w, "LT_NONE")))
        });
        if let Some(most) = &most { code += most; }
        let called = |callee: Option<u8>, name: &str| callee.map_or_else(|| "1".to_owned(), |c| format!("{} == ln_fn[LQ_{name}]", self.u(i, c)));
        match act {
            Act::Length(d, _) if num.is_some() && view.is_some() => {
                let _ = write!(code, "uint32_t m = e{w}; if (UNLIKELY(m == 0)) {{ {}if (UNLIKELY(t{w} <= LT_NONE)) {leave} m = n{w}; }} ", self.look_at(w, "LT_NONE"));
                code += &self.give(i, d, Read::Whole("(int32_t)m".to_owned(), (0, INT32.1)), &leave);
            }
            Act::Length(d, _) if num.is_some() => {
                let _ = write!(code, "{}if (UNLIKELY(t{w} <= LT_NONE)) {leave} ", self.look_at(w, "LT_VALUES"));
                code += &self.give(i, d, Read::Whole(format!("(int32_t)n{w}"), (0, INT32.1)), &leave);
            }
            Act::Length(d, _) => {
                let slow = self.slow(i, &format!("ln_len_slow($T, {o})"));
                let _ = write!(code, "{}uint32_t v = LIKELY(t{w} > LT_NONE) && LIKELY(n{w} < (1u << 28)) ? SMI(n{w}) : ln_len(cage, {o}); if (UNLIKELY(v == SV_EMPTY)) {slow} {} = v; ", self.look_at(w, "LT_VALUES"), self.d(i, d));
            }
            Act::Item(d, ..) => match num {
                None => {
                    let slow = self.slow(i, &format!("ln_gbv_slow($T, {o}, SMI({k}))"));
                    let web = self.webs.output[i][&d];
                    let head = if most.is_some() { "{ uint32_t v = ".to_owned() } else {
                    let number = if self.unboxed.contains(&web) { format!("if (t{w} == LT_DOUBLES && {at}) {{ d{web} = u64_to_f64(LN_ITEM64(p{w}, {k})); {} = SV_EMPTY; }} else {{ ", self.name(web)) } else { "{ ".to_owned() };
                    format!("{}{number}uint32_t v; if (LIKELY(t{w} == LT_VALUES) && {at}) v = LN_ITEM(p{w}, {k}); else if (t{w} == LT_TEXT && {at}) v = ln_unit_text(vm, p{w}[{k}]); else if (t{w} == LT_BYTES && {at}) v = SMI(p{w}[{k}]); else if (t{w} - LT_WORDS < 2u && {at} && LN_FITS(LN_WORD(p{w}, {k}, t{w}))) v = SMI(LN_WORD(p{w}, {k}, t{w})); else v = ", self.look_at(w, "LT_VALUES"))
                    };
                    let _ = write!(code, "{head}t{w} > LT_NONE ? ln_item_value(p{w}, n{w}, t{w}, (uint64_t)({k})) : SV_EMPTY; \
                        if (UNLIKELY(v == SV_EMPTY)) {{ if (UNLIKELY(!LN_FITS({k}))) {leave} if (UNLIKELY((v = ln_at_index({o}, SMI({k}))) == SV_EMPTY)) {slow} }} {} = v; }} ", self.name(web));
                    if self.for_in_flat.contains(&w) { let _ = write!(code, "fj{w} = (uint64_t)({k}); "); }
                }
                Some(Num::Whole(to)) => {
                    let head = if most.is_some() { "{ int64_t x = ".to_owned() } else { format!("{}{{ int64_t x; if (LIKELY(t{w} == LT_BYTES) && {at}) x = p{w}[{k}]; else if (t{w} == LT_VALUES && {at} && LIKELY(TAG(LN_ITEM(p{w}, {k})) == STAG_SMI)) x = (int32_t)LN_ITEM(p{w}, {k}) >> 3; else if (t{w} - LT_WORDS < 2u && {at}) x = LN_WORD(p{w}, {k}, t{w}); else if (t{w} == LT_DOUBLES && {at}) x = ln_integer(u64_to_f64(LN_ITEM64(p{w}, {k}))); else x = ", self.look_at(w, "LT_BYTES")) };
                    let _ = write!(code, "{head}t{w} > LT_NONE ? ln_item_integer(cage, p{w}, n{w}, t{w}, (uint64_t)({k})) : INT64_MIN; if (UNLIKELY({})) {leave} i{} = x; }} ", outside("x", to), self.webs.output[i][&d]);
                }
                Some(Num::Double) => {
                    let head = if most.is_some() { "{ uint64_t x = ".to_owned() } else { format!("{}{{ uint64_t x; if (LIKELY(t{w} == LT_DOUBLES) && {at}) x = LN_ITEM64(p{w}, {k}); else if (t{w} == LT_BYTES && {at}) x = f64_to_u64(p{w}[{k}]); else x = ", self.look_at(w, "LT_DOUBLES")) };
                    let _ = write!(code, "{head}t{w} > LT_NONE ? ln_item_number(cage, p{w}, n{w}, t{w}, (uint64_t)({k})) : ETAG_EMPTY; if (UNLIKELY(x >= FIRST_TAG_BITS)) {leave} d{} = u64_to_f64(x); }} ", self.webs.output[i][&d]);
                }
            },
            // What a store does to an array can change it, unlike a typed one.
            Act::Store(..) if most.is_some() => return self.or_usual(i, &code, &format!("if (t{w} < LT_VIEW || t{w} == LT_DOUBLES) {{ {changed}}} }} ")),
            Act::Store(_, _, v) => {
                let (at, held) = (format!("{at} && LIKELY(f{w} & LT_OPEN)"), format!("LIKELY(LN_ITEM(p{w}, {k}) != SV_EMPTY)"));
                let x = self.read(i, Reg(v));
                let (look, lazy) = self.open_at(i, w, match x { Read::Whole(..) => "LT_BYTES", Read::Double(_) => "LT_DOUBLES", Read::Value(_) => "LT_VALUES" });
                let _ = match x {
                    Read::Whole(x, _) => write!(code, "{look}if (LIKELY(t{w} == LT_BYTES) && {at}) ((LByte *)p{w})[{k}].v = (uint8_t)({x}); else if (t{w} == LT_VALUES && {at} && LN_FITS({x}) && {held}) LN_ITEM(p{w}, {k}) = SMI({x}); \
                        else if (t{w} == LT_DOUBLES && {at}) LN_ITEM64(p{w}, {k}) = f64_to_u64((double)({x})); else if (t{w} - LT_WORDS < 2u && {at}) ((LWord *)p{w})[{k}].v = (uint32_t)({x}); else {lazy}"),
                    Read::Double(x) => write!(code, "{look}if (LIKELY(t{w} == LT_DOUBLES) && {at}) LN_ITEM64(p{w}, {k}) = f64_to_u64({x}); else if (t{w} == LT_BYTES && {at}) ((LByte *)p{w})[{k}].v = (uint8_t)js_to_i32({x}); else "),
                    Read::Value(x) => {
                        let boxed = if self.unboxed.contains(&self.webs.input[i][&v]) { format!(" && {x} != SV_EMPTY") } else { String::new() };
                        write!(code, "{look}if (LIKELY(t{w} == LT_VALUES) && {at} && {held}{boxed}) LN_ITEM(p{w}, {k}) = {x}; else {lazy}")
                    }
                };
                return self.or_usual(i, &code, &format!("if (t{w} < LT_VIEW || t{w} == LT_DOUBLES) {{ {changed}}} "));
            }
            Act::Method(d, _, name) => {
                let _ = write!(code, "if (LIKELY(t{w} > LT_NONE) && LIKELY(f{w} & {})) {} = ln_fn[LQ_{name}]; else ", if name == "push" { "LT_PUSH" } else { "LT_POP" }, self.d(i, d));
                return self.or_usual(i, &code, "");
            }
            Act::Code(d, _, _, callee) => {
                let test = if callee.is_some() { called(callee, "charCodeAt") } else { format!("(f{w} & LT_CODES)") };
                let _ = write!(code, "{}int32_t c = -1; if (LIKELY(t{w} == LT_TEXT) && {at} && LIKELY({test})) c = p{w}[{k}]; else if (t{w} == LT_WIDE && {at} && {test}) c = rd_u16(p{w} + 2 * ({k})); ", self.look_at(w, "LT_TEXT"));
                let give = self.give(i, d, Read::Whole("c".to_owned(), (0, 0xffff)), &leave);
                if num.is_none() { let _ = write!(code, "if (LIKELY(c >= 0)) {{ {give}}} else "); return self.or_usual(i, &code, ""); }
                let _ = write!(code, "if (UNLIKELY(c < 0)) {leave} {give}");
            }
            Act::Push(d, _, v, callee) => {
                let room = format!("LIKELY(f{w} & LT_PUSH) && LIKELY({}) && LIKELY(ln_item_next(cage, {o}, p{w}, n{w}))", called(callee, "push"));
                let after = format!("n{w}++; {}{} = SMI(n{w}); }} else ", self.aliases(w), self.d(i, d));
                let (look, lazy) = self.open_at(i, w, "LT_VALUES");
                code += &look;
                let _ = match self.read(i, Reg(v)) {
                    Read::Whole(x, _) => write!(code, "if (t{w} == LT_VALUES && LN_FITS({x}) && {room}) {{ LN_ITEM(p{w}, n{w}) = SMI({x}); {after}if (t{w} == LT_DOUBLES && {room}) {{ LN_ITEM64(p{w}, n{w}) = f64_to_u64((double)({x})); {after}{lazy}"),
                    Read::Double(x) => write!(code, "if (LIKELY(t{w} == LT_DOUBLES) && {room}) {{ LN_ITEM64(p{w}, n{w}) = f64_to_u64({x}); {after}"),
                    Read::Value(x) => write!(code, "if (LIKELY(t{w} == LT_VALUES) && {room}) {{ LN_ITEM(p{w}, n{w}) = {x}; {after}{lazy}"),
                };
                return self.or_usual(i, &code, &changed);
            }
            Act::Pop(d, _, callee) => {
                let test = format!("LIKELY(f{w} & LT_POP) && LIKELY({})", called(callee, "pop"));
                let after = format!("ln_item_last(cage, {o}, p{w}, n{w}); n{w}--; {}", self.aliases(w));
                if num.is_none() {
                    let (look, lazy) = self.open_at(i, w, "LT_VALUES");
                    let _ = write!(code, "uint32_t v = SV_EMPTY; {look}if (LIKELY(t{w} == LT_VALUES) && {test}) {{ if (UNLIKELY(n{w} == 0)) v = SV_UNDEFINED; else if ((v = LN_ITEM(p{w}, n{w} - 1u)) != SV_EMPTY) {{ LN_ITEM(p{w}, n{w} - 1u) = SV_EMPTY; {after}}} }} if (LIKELY(v != SV_EMPTY)) {} = v; else {lazy}", self.d(i, d));
                    return self.or_usual(i, &code, &changed);
                }
                let list = &self.copied().expect("a copy").lists[&w];
                let (want, seen) = (list.want, list.seen(w));
                let _ = write!(code, "if (UNLIKELY(t{w} <= LT_ASK)) {{ LN_ASK({w}, {o}, {want}u) {seen}}} if (UNLIKELY(f{w} == LT_LAZY)) f{w} = ln_may({o}, {want}u); \
                    uint64_t y = {test} && n{w} != 0 ? ln_item_number(cage, p{w}, n{w}, t{w}, n{w} - 1u) : ETAG_EMPTY; if (UNLIKELY(y >= FIRST_TAG_BITS)) {leave} ");
                code += &self.give(i, d, Read::Double("u64_to_f64(y)".to_owned()), &leave);
                let _ = write!(code, "if (t{w} == LT_VALUES) LN_ITEM(p{w}, n{w} - 1u) = SV_EMPTY; {after}");
            }
            _ => unreachable!("no list"),
        }
        if most.is_some() { code.push('}'); }
        self.out += &code;
        self.out.push('}');
        true
    }

    /// The copies of all loops, with the ways into and out of them.
    pub(super) fn copy_loops(&mut self) {
        for k in 0..self.loops.len() {
            let ways: String = self.loops[k].entries.borrow().iter().map(|&t| self.enter(k, t)).collect();
            self.out += &ways;
            self.within = Some(k);
            let (from, to) = (self.loops[k].from, self.loops[k].to);
            for i in from..=to {
                let _ = write!(self.out, "L{k}_{i}: ; ");
                self.copied_inst(i);
            }
            if op_normal_succs(self.fa.insts[to].op, to, self.fa.insts.len(), &self.fa.pc_to_idx).into_iter().flatten().any(|s| s == to + 1) { let _ = writeln!(self.out, "goto {};", self.label(to + 1)); }
            self.within = None;
            let ends: String = self.loops[k].exits.borrow().iter().map(|&t| self.exit(k, t)).collect();
            self.out += &ends;
        }
    }
    /// The way from the first loop to instruction `t` of the copy.
    fn enter(&self, k: usize, t: usize) -> String {
        let l = &self.loops[k];
        let mut code = format!("T{k}_{t}: ; if (UNLIKELY(W{k}.wait != 0)) {{ W{k}.wait--; goto F_{t}; }} ");
        let live: BTreeSet<usize> = self.webs.input[t].values().copied().collect();
        let fail = format!("{{ ln_gave_up(&W{k}, 0); goto F_{t}; }}");
        for (w, num) in l.nums.iter().filter(|(w, _)| live.contains(w)) {
            let name = self.name(*w);
            let _ = match num {
                Num::Whole(to) => {
                    let lazy = if self.unboxed.contains(w) { format!("v == SV_EMPTY ? ln_integer(d{w}) : ") } else { String::new() };
                    let (test, small) = (format!("if (UNLIKELY({})) {fail} ", outside("x", *to)), within(SMALL, *to));
                    write!(code, "{{ uint32_t v = {name}; int64_t x; if (LIKELY(TAG(v) == STAG_SMI)) x = (int32_t)v >> 3; else {{ x = {lazy}ln_wide_integer(cage, v); {}}} {}i{w} = x; }} ", if small { test.as_str() } else { "" }, if small { "" } else { test.as_str() })
                }
                Num::Double => write!(code, "if (UNLIKELY(!ln_number(cage, {name}, d{w}, &d{w}))) {fail} "),
            };
        }
        for (&w, list) in &l.lists { let _ = write!(code, "{}f{w} = 0; ", list.now(w, "LT_ASK")); }
        for &g in &l.exact {
            if self.before[t].contains(&(g, Fact::Plan)) { let _ = write!(code, "if (UNLIKELY(!LN_EXACT(g{g}))) {fail} "); }
            else if self.before[t].contains(&(g, Fact::May)) { let _ = write!(code, "if (UNLIKELY(!LN_EXACT(g{g}) && g{g} != (LView *)1)) {fail} "); }
        }
        let _ = writeln!(code, "u{k} = vm->fuel_budget_left; goto L{k}_{t};");
        code
    }
    fn exit(&self, k: usize, t: usize) -> String {
        let l = &self.loops[k];
        let mut code = format!("X{k}_{t}: ; ");
        if l.has(t) { let _ = write!(code, "ln_gave_up(&W{k}, u{k} - vm->fuel_budget_left); "); }
        let (plain, mut names): (BTreeSet<usize>, BTreeSet<usize>) = self.webs.input[t].values().copied().partition(|w| l.nums.contains_key(w) && !l.fixed.contains(w));
        for w in plain {
            let name = self.name(w);
            let (number, small) = match l.nums[&w] {
                Num::Whole(r) if within(r, SMALL) => { let _ = write!(code, "{name} = SMI(i{w}); "); names.insert(w); continue; }
                Num::Whole(_) => (format!("(double)i{w}"), format!("LN_FITS(i{w}) ? SMI(i{w}) : ")),
                Num::Double => (format!("d{w}"), String::new()),
            };
            if self.unboxed.contains(&w) { let _ = write!(code, "{name} = {small}SV_EMPTY; d{w} = {number}; "); } else {
                let a = self.around_names(t, names.clone(), self.ctx[t]);
                let _ = write!(code, "{{ uint32_t v = {small}ln_small(vm, {number}); if (UNLIKELY(v == SV_EMPTY)) {{ {}v = ln_box({}, {number}); {}if (v == SV_EMPTY) {} {}}} {name} = v; }} ", a.spill, a.top, a.reload, self.throw(t), self.establish(&self.before[t], &names));
            }
            names.insert(w);
        }
        let _ = writeln!(code, "goto F_{t};");
        code
    }
    /// The names of all copies.
    pub(super) fn plain_names(&self) -> String {
        let (mut c, mut whole, mut lists, mut doubles) = (String::new(), BTreeMap::new(), BTreeSet::<usize>::new(), BTreeSet::new());
        for (k, l) in self.loops.iter().enumerate() {
            let _ = write!(c, "static LTry W{k}; uint32_t u{k} = 0; ");
            for (&w, num) in &l.nums { if let Num::Whole(r) = num { *whole.entry(w).or_insert(false) |= !within(*r, INT32); } else { doubles.insert(w); } }
            lists.extend(l.lists.keys());
        }
        for (w, wide) in whole { let _ = write!(c, "{} i{w} = 0; ", if wide { "int64_t" } else { "int32_t" }); }
        for w in doubles.difference(&self.unboxed) { let _ = write!(c, "double d{w} = 0; "); }
        for w in lists { let _ = write!(c, "uint8_t *p{w} = NULL; uint32_t n{w} = 0, t{w} = 0, f{w} = 0, e{w} = 0; "); }
        c
    }
}

#[test]
fn ranges_of_results() {
    assert_eq!(range_of(5, INT32, (4_294_967_168, 4_294_967_168)), Some(INT32));
    assert_eq!(range_of(5, INT32, (255, 255)), Some((0, 255)));
    assert_eq!(range_of(6, (0, 4), (0, 9)), Some((0, 15)));
    assert_eq!(range_of(10, INT32, (0, 0)), Some((0, 4_294_967_295)));
    assert_eq!(range_of(9, INT32, (16, 16)), Some((-32768, 32767)));
    assert_eq!(range_of(8, (0, 255), (24, 24)), Some(INT32));
    assert_eq!(range_of(2, INT32, INT32), None);
    assert_eq!(range_of(4, INT32, (0, 8)), Some((0, 7)));
}
