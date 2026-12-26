//! Whether a pattern matches a text, read from a table in one pass.
//!
//! A state is the set of instructions where the matches tried so far wait for the next unit. The table moves all of
//! them at once, so a pass reads each unit once. It knows that there is a match but not which of several is the right
//! one, nor its captures. Its end is known when every match has the same length.
//!
//! @ref LLP 0003#2 — the table answers first on short one-byte texts, here and in `ibex_regexp_scan`, for one charge

use crate::regexp::{CompiledRegExp, FLAG_I, FLAG_M, FLAG_S, FLAG_U, FLAG_Y, Op, ascii_flip_case, units_eq};
use crate::regexp_canon::{DIGITS, SPACES, WORDS};
use crate::regexp_fast::FastMatcher;
use crate::shape::FxHashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

/// `ibex_regexp_table` reads the same layout: the symbol of each byte as 256 bytes, the number of symbols together with
/// the end of the text, the row for a start behind the first unit, the length of every match, and the rows. A row holds
/// where the next one starts for each symbol.
const STRIDE: usize = 128;
const LATER: usize = 129;
const LENGTH: usize = 130;
const ROWS: usize = 132;
/// Instead of a row: no match, or a match that ends before this unit.
const MISS: u16 = 0xfffe;
const HIT: u16 = 0xffff;
/// Instead of a later row or a length.
const UNKNOWN: u16 = 0xffff;

/// The units that one pass reads at most. The other matchers can skip through longer texts.
const REACH: usize = 256;
const MOST_CELLS: usize = 1024;
const MOST_STEPS: usize = 1 << 11;
const MOST_THREADS: usize = 64;
/// Longer counted loops need a state for every round.
const MOST_ROUNDS: usize = 8;

/// What stands before the next unit.
const WORD: u8 = 1;
const LINE: u8 = 2;
const START: u8 = 4;
const LINES: Units = [1 << b'\n' | 1 << b'\r', 0, 0, 0];

type Units = [u64; 4];

/// The table of a pattern, made when the pattern runs for the first time.
#[derive(Debug, Default)]
pub(crate) struct Lazy {
    made: OnceLock<Option<Automaton>>,
    /// The same table for `ibex_regexp_scan`, or null.
    pub(crate) cells: AtomicPtr<u16>,
}

impl Clone for Lazy {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Lazy {
    pub(crate) fn get(&self, c: &CompiledRegExp) -> Option<&Automaton> {
        self.made
            .get_or_init(|| {
                let made = Automaton::build(c)?;
                self.cells.store(made.0.as_ptr().cast_mut(), Ordering::Release);
                Some(made)
            })
            .as_ref()
    }
}

#[derive(Debug)]
pub(crate) struct Automaton(Box<[u16]>);

impl Automaton {
    /// What a table takes at most.
    pub(crate) const BYTES: usize = (ROWS + MOST_CELLS + 64) * size_of::<u16>();
    /// The length of every match, when there is only one and it has no captures.
    pub(crate) fn length(&self) -> Option<usize> {
        (self.0[LENGTH] != UNKNOWN).then_some(self.0[LENGTH] as usize)
    }

    /// Whether a match starts at `start` or behind it, and how many units that took.
    pub(crate) fn run(&self, text: &[u8], start: usize) -> Option<(bool, usize)> {
        let table = &*self.0;
        let mut row = if start == 0 { 0 } else { table[LATER] };
        if row == UNKNOWN {
            return None;
        }
        let rest = text.get(start..)?;
        for (i, &b) in rest.iter().take(REACH).enumerate() {
            let symbol = table[usize::from(b >> 1)].to_le_bytes()[usize::from(b & 1)];
            row = table[ROWS + usize::from(row) + usize::from(symbol)];
            if row >= MISS {
                return Some((row == HIT, i));
            }
        }
        if rest.len() > REACH {
            return None;
        }
        Some((table[ROWS + usize::from(row) + usize::from(table[STRIDE]) - 1] == HIT, rest.len()))
    }

    fn build(c: &CompiledRegExp) -> Option<Self> {
        // `ibex_regexp_scan` finds those by themselves.
        let alone = match &c.fast_matcher {
            FastMatcher::SingleClass { .. } | FastMatcher::AnchoredClassRun { end_anchor: true, min_len: 0 | 1, .. } => true,
            FastMatcher::Literal { bytes, anchored_start: false, anchored_end: false } => bytes.len() == 1,
            _ => false,
        };
        if alone && c.flags & FLAG_Y == 0 {
            return None;
        }
        let mut b = Builder::new(c)?;
        let starts = c.ops.iter().any(|op| matches!(op, Op::AnchorStart));
        let neighbours = b.multiline && starts || c.ops.iter().any(|op| matches!(op, Op::WordBoundary(_)));
        let anchored = c.anchored_start || c.flags & FLAG_Y != 0;
        let first = Thread::default();
        let later = State { threads: vec![first], before: 0 };
        let start = State { before: if starts { START } else { 0 }, ..later.clone() };

        let stride = b.parts.len() + 1;
        let mut table = vec![0u16; ROWS];
        for (symbol, part) in b.parts.iter().enumerate() {
            for u in 0..256 {
                if part[u / 64] >> (u % 64) & 1 != 0 {
                    table[u / 2] |= (symbol as u16) << (u % 2 * 8);
                }
            }
        }
        let mut states = vec![start.clone()];
        let mut ids = FxHashMap::from_iter([(start, 0u16)]);
        let mut place = |state: State, states: &mut Vec<State>| {
            *ids.entry(state).or_insert_with_key(|state| {
                states.push(state.clone());
                ((states.len() - 1) * stride) as u16
            })
        };
        table[STRIDE] = stride as u16;
        table[LATER] = if neighbours { UNKNOWN } else { place(later, &mut states) };
        table[LENGTH] = if c.num_captures == 1 { fixed_length(&c.ops).unwrap_or(UNKNOWN) } else { UNKNOWN };
        let mut at = 0;
        while at < states.len() {
            if states.len() * stride > MOST_CELLS {
                return None;
            }
            let state = states[at].clone();
            for symbol in 0..stride {
                let end = symbol + 1 == stride;
                let cell = match b.step(&state, (!end).then_some(symbol))? {
                    None => HIT,
                    Some(_) if end => MISS,
                    Some(mut threads) => {
                        if !anchored {
                            threads.push(first);
                        }
                        threads.sort_unstable();
                        threads.dedup();
                        let before = if neighbours { b.around(symbol) } else { 0 };
                        if threads.is_empty() { MISS } else { place(State { threads, before }, &mut states) }
                    }
                };
                table.push(cell);
            }
            at += 1;
        }
        Some(Self(table.into_boxed_slice()))
    }
}

/// A match that waits at `pc`, with the place inside that instruction and the rounds left in two loops.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Thread {
    pc: u16,
    at: u8,
    left: [u8; 2],
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct State {
    threads: Vec<Thread>,
    before: u8,
}

struct Builder<'a> {
    c: &'a CompiledRegExp,
    multiline: bool,
    /// The units that no instruction tells apart, one set for each symbol.
    parts: Vec<Units>,
    /// The symbols that each instruction takes or looks for.
    takes: Vec<u64>,
    words: u64,
    lines: u64,
    counters: Vec<u16>,
    steps: usize,
}

impl<'a> Builder<'a> {
    fn new(c: &'a CompiledRegExp) -> Option<Self> {
        let multiline = c.flags & FLAG_M != 0;
        let mut sets = Vec::with_capacity(c.ops.len());
        let mut counters = Vec::new();
        let mut parts = vec![[!0; 4]];
        let mut split = |set: Units| {
            for i in 0..parts.len() {
                let (inside, outside): (Units, Units) = (std::array::from_fn(|w| parts[i][w] & set[w]), std::array::from_fn(|w| parts[i][w] & !set[w]));
                if inside != [0; 4] && outside != [0; 4] {
                    parts[i] = inside;
                    parts.push(outside);
                }
            }
        };
        if c.ops.len() > 256 {
            return None;
        }
        for op in &c.ops {
            let set = match op {
                Op::LitBytes(bytes) => {
                    bytes.iter().for_each(|&b| split(one(b)));
                    [0; 4]
                }
                Op::Lookaround(id, _, false) => {
                    let [atom, Op::Match] = c.sub_progs[usize::from(*id)].ops.as_slice() else { return None };
                    // One unit decides a run only when the run needs exactly one.
                    if let Op::GreedyClass(_, min) | Op::PossessiveClass(_, min) | Op::GreedyDigit(_, min) | Op::GreedyWord(_, min)
                    | Op::GreedySpace(_, min) | Op::GreedyDot(min) | Op::PossessiveDot(min) = atom
                        && *min != 1
                    {
                        return None;
                    }
                    units(c, atom)?
                }
                Op::Strings(_) | Op::Backref(_) | Op::Lookaround(..) => return None,
                Op::SetCounter(slot, n) => {
                    if *n > MOST_ROUNDS || counters.len() == 2 {
                        return None;
                    }
                    counters.push(*slot);
                    [0; 4]
                }
                Op::WordBoundary(_) => WORDS,
                Op::AnchorStart | Op::AnchorEnd if multiline => LINES,
                _ => units(c, op).unwrap_or_default(),
            };
            split(set);
            sets.push(set);
        }
        if parts.len() > 63 {
            return None;
        }
        let symbols = |set: &Units| parts.iter().enumerate().filter(|(_, p)| (0..4).any(|w| p[w] & set[w] != 0)).fold(0, |all, (i, _)| all | 1u64 << i);
        let takes = sets.iter().map(symbols).collect();
        let (words, lines) = (symbols(&WORDS), symbols(&LINES));
        Some(Self { c, multiline, parts, takes, words, lines, counters, steps: 0 })
    }

    fn around(&self, symbol: usize) -> u8 {
        ((self.words >> symbol & 1) as u8 * WORD) | ((self.lines >> symbol & 1) as u8 * LINE)
    }

    /// The threads behind `symbol`, which is None at the end of the text, or no threads when a match ends before it.
    #[allow(clippy::option_option)]
    fn step(&mut self, state: &State, symbol: Option<usize>) -> Option<Option<Vec<Thread>>> {
        let next = symbol.map_or(0, |s| self.around(s));
        let (mut todo, mut seen, mut out) = (state.threads.clone(), Vec::<Thread>::new(), Vec::new());
        while let Some(mut t) = todo.pop() {
            if seen.contains(&t) {
                continue;
            }
            self.steps += 1;
            if seen.len() == MOST_THREADS || self.steps > MOST_STEPS {
                return None;
            }
            seen.push(t);
            let pc = usize::from(t.pc);
            let to = |pc: usize| Thread { pc: pc as u16, at: 0, ..t };
            let taken = symbol.is_some_and(|s| self.takes[pc] >> s & 1 != 0);
            let slot = |slot: &u16| self.counters.iter().position(|s| s == slot);
            match &self.c.ops[pc] {
                Op::Match => return Some(None),
                Op::Save(_) | Op::ClearCaptures(..) | Op::MarkProgress(_) | Op::CheckProgress(_) => todo.push(to(pc + 1)),
                Op::Jump(target) => todo.push(to(*target)),
                Op::Split(a, b) => {
                    for target in [*a, *b] {
                        let mut there = to(target);
                        // The rounds that a loop has left do not matter behind it.
                        if let Some(Op::JZero(s, after)) = pc.checked_sub(1).map(|i| &self.c.ops[i])
                            && *after == target
                        {
                            there.left[slot(s)?] = 0;
                        }
                        todo.push(there);
                    }
                }
                Op::AnchorStart => {
                    if state.before & START != 0 || (self.multiline && state.before & LINE != 0) {
                        todo.push(to(pc + 1));
                    }
                }
                Op::AnchorEnd => {
                    if symbol.is_none() || (self.multiline && next & LINE != 0) {
                        todo.push(to(pc + 1));
                    }
                }
                Op::WordBoundary(neg) => {
                    if ((state.before ^ next) & WORD != 0) != *neg {
                        todo.push(to(pc + 1));
                    }
                }
                Op::Lookaround(_, positive, _) => {
                    if taken == *positive {
                        todo.push(to(pc + 1));
                    }
                }
                Op::SetCounter(s, n) => {
                    t.left[slot(s)?] = *n as u8;
                    todo.push(Thread { pc: t.pc + 1, ..t });
                }
                Op::DecCounter(s) => {
                    t.left[slot(s)?] -= 1;
                    todo.push(Thread { pc: t.pc + 1, ..t });
                }
                Op::DecAndJnz(s, target) => {
                    let s = slot(s)?;
                    t.left[s] -= 1;
                    todo.push(Thread { pc: if t.left[s] > 0 { *target as u16 } else { t.pc + 1 }, ..t });
                }
                Op::JZero(s, target) => todo.push(to(if t.left[slot(s)?] == 0 { *target } else { pc + 1 })),
                Op::LitBytes(bytes) => {
                    let at = usize::from(t.at);
                    if symbol.is_some_and(|s| self.parts[s] == one(bytes[at])) {
                        out.push(if at + 1 == bytes.len() { to(pc + 1) } else { Thread { at: u8::try_from(at + 1).ok()?, ..t } });
                    }
                }
                Op::Lit(_) | Op::Dot | Op::Class(_) | Op::Digit(_) | Op::Word(_) | Op::Space(_) => {
                    if taken {
                        out.push(to(pc + 1));
                    }
                }
                Op::GreedyClass(_, min) | Op::PossessiveClass(_, min) | Op::GreedyDigit(_, min) | Op::GreedyWord(_, min)
                | Op::GreedySpace(_, min) | Op::GreedyDot(min) | Op::PossessiveDot(min) => {
                    let min = u8::try_from(*min).ok()?;
                    if t.at == min {
                        todo.push(to(pc + 1));
                    }
                    if taken {
                        out.push(Thread { at: (t.at + 1).min(min), ..t });
                    }
                }
                Op::Strings(_) | Op::Backref(_) => return None,
            }
        }
        Some(Some(out))
    }
}

fn one(b: u8) -> Units {
    std::array::from_fn(|w| if w == usize::from(b >> 6) { 1 << (b & 63) } else { 0 })
}

/// The one-byte units that an instruction for one unit takes.
fn units(c: &CompiledRegExp, op: &Op) -> Option<Units> {
    let flip = |set: Units, neg: bool| if neg { set.map(|w| !w) } else { set };
    Some(match *op {
        Op::Lit(u) if c.flags & FLAG_I == 0 => u8::try_from(u).map(one).unwrap_or_default(),
        Op::Lit(u) if u < 128 => {
            let (a, b) = (one(u as u8), one(ascii_flip_case(u as u8)));
            std::array::from_fn(|w| a[w] | b[w])
        }
        Op::Lit(u) => (0..=255).filter(|&b| units_eq(u16::from(b), u, true, c.flags & FLAG_U != 0)).fold([0; 4], |set, b| {
            let b = one(b);
            std::array::from_fn(|w| set[w] | b[w])
        }),
        Op::Dot | Op::GreedyDot(_) | Op::PossessiveDot(_) => if c.flags & FLAG_S != 0 { [!0; 4] } else { flip(LINES, true) },
        Op::Digit(neg) | Op::GreedyDigit(neg, _) => flip(DIGITS, neg),
        Op::Word(neg) | Op::GreedyWord(neg, _) => flip(WORDS, neg),
        Op::Space(neg) | Op::GreedySpace(neg, _) => flip(SPACES, neg),
        Op::Class(id) | Op::GreedyClass(id, _) | Op::PossessiveClass(id, _) => c.classes[usize::from(id)].latin1,
        _ => return None,
    })
}

/// How many units every match takes, when that is always the same.
fn fixed_length(ops: &[Op]) -> Option<u16> {
    let mut known = vec![None; ops.len()];
    let mut todo = vec![(0, 0u16)];
    let mut total = None;
    while let Some((pc, length)) = todo.pop() {
        match known[pc] {
            Some(other) if other == length => continue,
            Some(_) => return None,
            None => known[pc] = Some(length),
        }
        match &ops[pc] {
            Op::Match => total = Some(length),
            Op::Jump(target) => todo.push((*target, length)),
            Op::Split(a, b) => todo.extend([(*a, length), (*b, length)]),
            Op::Save(_) | Op::AnchorStart | Op::AnchorEnd | Op::WordBoundary(_) | Op::Lookaround(..) => todo.push((pc + 1, length)),
            Op::Lit(_) | Op::Dot | Op::Class(_) | Op::Digit(_) | Op::Word(_) | Op::Space(_) => todo.push((pc + 1, length + 1)),
            Op::LitBytes(bytes) => todo.push((pc + 1, length.checked_add(u16::try_from(bytes.len()).ok()?)?)),
            _ => return None,
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use crate::regexp::{FLAG_G, FLAG_I, FLAG_M, FLAG_S, FLAG_U, FLAG_Y, RegExpInput, compile_regexp};

    const UNITS: &[u8] = b"aabbc\n (*)-#19.eEkK \xe9\xc9\xb5\xff\r\t";

    #[test]
    fn table_agrees_with_the_matcher() {
        let mut seed = 7u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        for source in [
            r"^#[0-9a-c]{2}$", r"var\((--[a-c0-9-]+)\)", r"(^|[\t (])ab$", r".[\n('a]", r"[\t b(]|a(?=\*)", r"a(?!b|c)", r"a(?![bc])", r"a(?=b*)", r"(?!\s*)a", r"(?=.{2,})a", r"a(?!b+)",
            r"^\s*-?(\d+\.?|\.\d+|\d+\.\d+)([eE][-+]?\d+)?\s*$", r"\bab?\b", r"\B1", r"^a|b$", r"(?:a|ab)(?:c|bc){1,3}?$", r"(a*)*b", r"(?:a|b|)+?c",
            r"(?:ab){2,3}c", r"(?:a{2}b){2}", r"[^a-c]+?\W", r"\D\S\w", r"^", r"$", r"", r"(?:)", r"\u00e9c|\u00b5", r"[\u00c0-\u00ff]b?", r"a.c", r"\u212ab?|kk",
        ] {
            for flags in [0, FLAG_I, FLAG_M, FLAG_S, FLAG_U, FLAG_I | FLAG_U, FLAG_G, FLAG_Y, FLAG_M | FLAG_Y] {
                let re = compile_regexp(source, flags).unwrap();
                let Some(table) = re.automaton.get(&re) else {
                    // Only longer assertions go without.
                    assert!(["(?!b|c)", "b*)", "s*)", "{2,})", "b+)"].iter().any(|s| source.contains(s)), "/{source}/ {flags}");
                    continue;
                };
                let mut plain = re.clone();
                plain.automaton.made = None.into();
                for _ in 0..300 {
                    let text: Vec<u8> = (0..next(9)).map(|_| UNITS[next(UNITS.len())]).collect();
                    for start in 0..=text.len() {
                        let Some((hit, read)) = table.run(&text, start) else { continue };
                        let expected = plain.exec_at(RegExpInput::Latin1(&text), start).unwrap();
                        let context = format!("/{source}/ {flags} {:?} {start}", String::from_utf8_lossy(&text));
                        assert_eq!(hit, expected.is_some(), "{context}");
                        if let (Some(m), Some(length)) = (expected, table.length()) {
                            assert_eq!((m.start, m.end), (start + read - length, start + read), "{context}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn table_is_only_for_what_it_can_tell() {
        let length = |source, flags| {
            let re = compile_regexp(source, flags).unwrap();
            re.automaton.get(&re).map(super::Automaton::length)
        };
        assert_eq!(length(r"[ab]|c(?=d)", FLAG_G), Some(Some(1)));
        assert_eq!(length(r"ab|cd", 0), Some(Some(2)));
        assert_eq!(length(r"ab|c", 0), Some(None));
        assert_eq!(length(r"(ab)", 0), Some(None));
        for (source, flags) in [(r"(a)\1", 0), (r"a(?=bc)", 0), (r"(?<=a)b", 0), (r"a.{40}b", 0), (r"[ab]", 0), (r"^[ab]*$", 0)] {
            assert_eq!(length(source, flags), None, "{source}");
        }
        let re = compile_regexp("ab", 0).unwrap();
        let table = re.automaton.get(&re).unwrap();
        let mut text = vec![b'x'; 300];
        text.extend(b"ab");
        assert_eq!(table.run(&text, 0), None);
        assert_eq!(table.run(&text, 100), Some((true, 202)));
        assert_eq!(table.run(&text, 303), None);
    }
}
