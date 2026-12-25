//! Unicode RegExp `\p{...}` / `\P{...}` properties of code points. All tables, including the
//! names, take less than 20 KiB.
//!
//! The packed tables expand one property at a time, when an expression first names it.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — compact RegExp Unicode property tables

mod tables;

use ibex_bc::unicode_names::{PROPERTY_NAMES, SCRIPT_NAMES, UnicodeName, count, resolve};
use std::sync::OnceLock;
use tables::*;

const PROPERTY_COUNT: usize = count(PROPERTY_NAMES);
const SCRIPT_COUNT: usize = count(SCRIPT_NAMES);

/// Properties, then scripts, then script extensions.
static SETS: [OnceLock<Box<Members>>; PROPERTY_COUNT + 2 * SCRIPT_COUNT] =
    [const { OnceLock::new() }; PROPERTY_COUNT + 2 * SCRIPT_COUNT];

/// Total static table footprint in bytes (must stay strictly < 20 KiB per LLP 0005.005).
pub const UNICODE_TABLE_BYTES: usize = PROPERTY_NAMES.len()
    + PROPERTIES.len()
    + CATEGORY_RUNS.len()
    + SCRIPT_NAMES.len()
    + SCRIPT_RUNS.len()
    + SCRIPT_EXTENSIONS.len()
    + SCRIPT_SETS.len();

/// Code points below this need no search.
const LOW: usize = 0x600;

struct Members {
    low: [u64; LOW / 64],
    toggles: Box<[u32]>,
}

#[derive(Copy, Clone)]
pub struct UnicodeProperty(&'static Members);

impl PartialEq for UnicodeProperty {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for UnicodeProperty {}

impl std::fmt::Debug for UnicodeProperty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UnicodeProperty({} toggles)", self.0.toggles.len())
    }
}

impl UnicodeProperty {
    /// Parse the content inside `\p{...}` / `\P{...}` per ES2024 property aliases.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let index = match resolve(spec) {
            Some(UnicodeName::Property(i)) => i,
            Some(UnicodeName::Script(i)) => PROPERTY_COUNT + i,
            Some(UnicodeName::ScriptExtensions(i)) => PROPERTY_COUNT + SCRIPT_COUNT + i,
            None => return Err(format!("Unknown Unicode property \\p{{{spec}}} in RegExp")),
        };
        Ok(Self(
            SETS[index].get_or_init(|| Box::new(Members::new(index))),
        ))
    }

    /// Match this property (with optional `\P` negation) under `/iu` Unicode simple case-folding:
    /// per ES2024, `\P{X}` complements BEFORE case closure, so `cp` matches iff `cp` or any
    /// simple-case-folding equivalent `x` satisfies `self.matches(x) != negated`.
    ///
    /// @ref LLP 0035#23-exact-ecma-262-222282-canonicalize-sound-charclass-wb-p-and-backref-regexp_unicoders-regexprs-regexp_execrs — exact Simple Case Folding under `/iu`
    #[inline]
    pub fn matches_with_case(self, cp: u32, negated: bool, icase: bool) -> bool {
        if self.matches(cp) != negated {
            return true;
        }
        if !icase {
            return false;
        }
        crate::regexp_canon::any_iu_case_equiv(cp, |v| v != cp && self.matches(v) != negated)
    }

    /// Test whether Unicode code point `cp` satisfies this property.
    #[inline]
    pub fn matches(self, cp: u32) -> bool {
        match self.0.low.get(cp as usize / 64) {
            Some(word) => word >> (cp % 64) & 1 != 0,
            None => cp <= 0x10_FFFF && within(&self.0.toggles, cp),
        }
    }
}

impl Members {
    fn new(index: usize) -> Self {
        let toggles = match index.checked_sub(PROPERTY_COUNT) {
            None => property(index),
            Some(script) => scripts((script % SCRIPT_COUNT) as u8, script >= SCRIPT_COUNT),
        };
        let mut low = [0; LOW / 64];
        for cp in 0..LOW {
            low[cp / 64] |= u64::from(within(&toggles, cp as u32)) << (cp % 64);
        }
        Self {
            low,
            toggles: toggles.into(),
        }
    }
}

/// Membership changes at each toggle, starting from absent.
fn within(toggles: &[u32], cp: u32) -> bool {
    toggles.partition_point(|&t| t <= cp) % 2 == 1
}

struct Reader(&'static [u8]);

impl Reader {
    fn done(&self) -> bool {
        self.0.is_empty()
    }

    fn byte(&mut self) -> u8 {
        let (&first, rest) = self.0.split_first().unwrap();
        self.0 = rest;
        first
    }

    fn number(&mut self) -> u32 {
        let (mut value, mut shift) = (0, 0);
        loop {
            let byte = self.byte();
            value |= u32::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return value;
            }
            shift += 7;
        }
    }

    fn take(&mut self, len: usize) -> Reader {
        let (head, rest) = self.0.split_at(len);
        self.0 = rest;
        Reader(head)
    }
}

#[derive(Default)]
struct Toggles(Vec<u32>);

impl Toggles {
    /// Set membership from `cp` on. Calls come in ascending order.
    fn set(&mut self, cp: u32, member: bool) {
        if member == (self.0.len() % 2 == 1) {
            return;
        }
        if self.0.last() == Some(&cp) {
            self.0.pop();
        } else {
            self.0.push(cp);
        }
    }
}

/// The members of exactly one of two sets change where either one does, but not both.
fn combine(mut a: Vec<u32>, b: Vec<u32>) -> Vec<u32> {
    a.extend(b);
    a.sort_unstable();
    let mut out = Vec::with_capacity(a.len());
    for cp in a {
        if out.last() == Some(&cp) {
            out.pop();
        } else {
            out.push(cp);
        }
    }
    out
}

fn property(index: usize) -> Vec<u32> {
    let mut table = Reader(PROPERTIES);
    for _ in 0..index {
        let len = table.number();
        table.take(len as usize);
    }
    let len = table.number();
    let mut entry = table.take(len as usize);
    let mut out = categories(entry.number());
    for _ in 0..entry.byte() {
        out = combine(out, property(entry.byte() as usize));
    }
    let (mut own, mut cp) = (Vec::new(), 0);
    while !entry.done() {
        cp += entry.number();
        own.push(cp);
    }
    combine(out, own)
}

fn categories(mask: u32) -> Vec<u32> {
    let (mut out, mut runs, mut cp) = (Toggles::default(), Reader(CATEGORY_RUNS), 0);
    let mut alternating = None;
    while mask != 0 && !runs.done() {
        let run = runs.number();
        let next = cp + (run >> 4);
        if let Some(first) = alternating {
            for cp in cp..next {
                out.set(cp, mask >> ((cp ^ first) & 1) & 1 != 0);
            }
        }
        (cp, alternating) = (next, (run & 15).checked_sub(13));
        if alternating.is_none() {
            out.set(cp, mask >> (run & 15) & 1 != 0);
        }
    }
    out.0
}

fn scripts(script: u8, extended: bool) -> Vec<u32> {
    let mut sets = Vec::new();
    let mut table = Reader(SCRIPT_SETS);
    while !table.done() {
        let len = table.byte();
        sets.push(table.take(len.into()).0.contains(&script));
    }
    let mut extensions = Reader(if extended { SCRIPT_EXTENSIONS } else { &[] });
    let mut range = |after: u32| {
        (!extensions.done()).then(|| {
            let start = after + extensions.number();
            (
                start,
                start + extensions.number(),
                sets[extensions.byte() as usize],
            )
        })
    };
    let (mut out, mut runs, mut start) = (Toggles::default(), Reader(SCRIPT_RUNS), 0);
    let mut pending = range(0);
    while !runs.done() {
        start += runs.number();
        let member = runs.byte() == script;
        out.set(start, member);
        // A range never crosses the end of a run of one script.
        let end = if runs.done() {
            0x11_0000
        } else {
            start + Reader(runs.0).number()
        };
        while let Some((from, to, listed)) = pending.filter(|r| r.0 < end) {
            out.set(from, listed);
            out.set(to, member);
            pending = range(to);
        }
    }
    out.0
}

#[test]
fn members_match_node() {
    use ibex_bc::unicode_names::CATEGORIES;
    // FNV-1a over the toggles of each entry, in table order, and an end marker.
    fn hash(sets: impl Iterator<Item = usize>) -> u64 {
        sets.map(Members::new)
            .flat_map(|set| set.toggles.into_iter().chain([0x11_0000]))
            .fold(0xcbf2_9ce4_8422_2325, |h, cp| {
                (h ^ u64::from(cp)).wrapping_mul(0x100_0000_01b3)
            })
    }
    let scripts = |from| {
        let named = SCRIPT_NAMES.split(';').enumerate().filter(|s| s.1 != "}");
        hash(named.map(move |s| from + s.0))
    };
    // From Node 26.13.1, which cannot name Katakana_Or_Hiragana either.
    assert_eq!(hash(0..CATEGORIES), 0xd96d_5aca_effb_adc7);
    assert_eq!(hash(CATEGORIES..PROPERTY_COUNT), 0x788f_fd05_e871_af19);
    assert_eq!(scripts(PROPERTY_COUNT), 0x3617_0e62_6d0b_981b);
    assert_eq!(
        scripts(PROPERTY_COUNT + SCRIPT_COUNT),
        0x31f7_18b9_84cd_7c88
    );
}

#[test]
fn lookups_agree_below_and_above_the_bitmap() {
    let parse = |spec| UnicodeProperty::parse(spec).unwrap();
    assert_eq!(parse("Lu"), parse("gc=Uppercase_Letter"));
    // U+0964 is Common but used with Devanagari.
    assert!(!parse("sc=Deva").matches(0x964) && parse("scx=Deva").matches(0x964));
    assert!(parse("Any").matches(0x10_FFFF) && !parse("Any").matches(0x11_0000));
    for spec in ["L", "Alphabetic", "sc=Common", "Case_Ignorable"] {
        let prop = parse(spec);
        assert!(
            (0..0x3000).all(|cp| prop.matches(cp) == within(&prop.0.toggles, cp)),
            "{spec}"
        );
    }
}
