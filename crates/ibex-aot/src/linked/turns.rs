//! @ref LLP 0037.000#107 — share type sampling, verification and lowering.
use super::analyze;
use crate::analyze::{DecodedOp as Op, FuncAnalysis};
use ibex_bc::ModuleView;
use std::collections::BTreeMap;
mod compile;
mod family;
pub(crate) use family::signature;
mod machine;
mod ranges;
mod reserve;
pub use compile::lower;
pub const GUARD: &str = concat!(
    include_str!("turns/guard.h"),
    include_str!("turns/records.h")
);
pub const OBSERVE: &str = include_str!("turns/observe.c");

type Result<T> = std::result::Result<T, String>;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Hint {
    Receiver,
    Undefined,
    Integer,
    Double,
    View(u8),
    Closure(u32),
    Pow,
    Array,
    Record,
}
// Successive controls isolate each widening of the checked body. The
// unselected mode, including the standalone SSA entry, stays on plain jumps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Policy {
    Jumps,
    Branches,
    Indexes,
    Records,
    Families,
    Finish,
    Counted,
    Buffers,
    Paths,
    Doubles,
    Signed,
}
impl Policy {
    fn configured() -> Result<Self> {
        match std::env::var("IBEX_AOT_IBEX4_BRANCHES").as_deref() {
            Err(std::env::VarError::NotPresent) => Ok(Self::Jumps),
            Ok("conditional") => Ok(Self::Branches),
            Ok("indexes") => Ok(Self::Indexes),
            Ok("records") => Ok(Self::Records),
            Ok("families") => Ok(Self::Families),
            Ok("finish") => Ok(Self::Finish),
            Ok("counted") => Ok(Self::Counted),
            Ok("buffers") => Ok(Self::Buffers),
            Ok("paths") => Ok(Self::Paths),
            Ok("doubles") => Ok(Self::Doubles),
            Ok("signed") => Ok(Self::Signed),
            _ => Err("expected conditional, indexes, records, families, finish, counted, buffers, paths, doubles or signed for IBEX_AOT_IBEX4_BRANCHES".into()),
        }
    }
}

pub type Samples = BTreeMap<(u32, u8, u16), Hint>;
pub const REG: u8 = b'r';
pub(crate) const IC: u8 = b'i';
pub const UV: u8 = b'u';

pub fn site(s: &str) -> Result<(u32, usize)> {
    let (f, p) = s.split_once(':').ok_or("expected fn_id:header_pc")?;
    Ok((
        f.parse().map_err(|_| "invalid function")?,
        p.parse().map_err(|_| "invalid PC")?,
    ))
}

pub fn read_sample(text: &str, hash: &str) -> Result<(u32, usize, Samples)> {
    let mut lines = text.lines().filter(|s| s.starts_with("ibex-turn"));
    let sample = parse_sample(&mut lines, hash)?;
    if lines.next().is_some() {
        return Err("extra turn records".into());
    }
    Ok(sample)
}

fn parse_sample<'a>(
    mut lines: impl Iterator<Item = &'a str>,
    hash: &str,
) -> Result<(u32, usize, Samples)> {
    let mut head = lines
        .next()
        .and_then(|s| s.strip_prefix("ibex-turn "))
        .ok_or("missing turn sample")?
        .split_ascii_whitespace();
    if head.next() != Some(hash) {
        return Err("turn profile is for a different IBC image".into());
    }
    let (f, h) = site(head.next().ok_or("missing turn site")?)?;
    if head.next().is_some() {
        return Err("bad turn header".into());
    }
    let mut out = Samples::new();
    for line in lines {
        let line = line.strip_prefix("ibex-turn ").ok_or("incomplete sample")?;
        if line == "end" {
            return Ok((f, h, out));
        }
        let words = line.split_ascii_whitespace().collect::<Vec<_>>();
        let [func, src, idx, ty] = words.as_slice() else {
            return Err("bad turn sample".into());
        };
        let tag = match *src {
            "r" => REG,
            "u" => UV,
            "i" => IC,
            _ => return Err("unknown turn source".into()),
        };
        let key = (
            func.parse().map_err(|_| "bad function")?,
            tag,
            idx.parse().map_err(|_| "bad operand")?,
        );
        let hint = match *ty {
            "A" => Hint::Array,
            "R" => Hint::Record,
            "P" => Hint::Pow,
            "O" => Hint::Receiver,
            "U" => Hint::Undefined,
            "I" => Hint::Integer,
            "D" => Hint::Double,
            "V5" => Hint::View(5),
            "V6" => Hint::View(6),
            "V8" => Hint::View(8),
            other => Hint::Closure(
                other
                    .strip_prefix('F')
                    .ok_or("bad kind")?
                    .parse()
                    .map_err(|_| "bad child")?,
            ),
        };
        if out.insert(key, hint).is_some_and(|prev| prev != hint) {
            return Err("ambiguous turn sample".into());
        }
    }
    Err("incomplete turn sample".into())
}

pub const LIMIT: usize = 4096;
const MAX_SAMPLES: usize = 128;
const SAMPLE_AT: u64 = 64;
type Site = (u32, usize);

pub fn prelude(hash: &str, len: usize) -> String {
    format!(
        "#define IMAGE_LEN {len}u\n#define IMAGE_HASH \"{hash}\"\n#define SAMPLE_AT {SAMPLE_AT}u\n#define MAX_SAMPLES {MAX_SAMPLES}u\n{}",
        include_str!("turns/train.c")
    )
}

pub fn live(fa: &FuncAnalysis, start: usize) -> (String, usize) {
    let regs: Vec<_> = fa.live_in[start].iter().map(|r| r.to_string()).collect();
    let init = if regs.is_empty() {
        "0".into()
    } else {
        regs.join(",")
    };
    (format!("(const unsigned char[]){{{init}}}"), regs.len())
}

pub struct Candidate {
    pub at: Site,
    pub hits: u64,
    pub hints: Samples,
}

pub fn parse(text: &str, hash: &str) -> Result<Vec<Candidate>> {
    let mut lines = text.lines().filter(|s| s.starts_with("ibex-turn"));
    if lines.next() != Some(&format!("ibex-turn-auto {hash}")) {
        return Err("missing or stale automatic turn header".into());
    }
    let mut counts = BTreeMap::new();
    let mut samples = BTreeMap::new();
    let mut done = false;
    while let Some(line) = lines.next() {
        if let Some(end) = line.strip_prefix("ibex-turn-done ") {
            done = end == hash && lines.next().is_none();
            break;
        }
        if let Some(row) = line.strip_prefix("ibex-turn-hits ") {
            let (key, value) = row.split_once(' ').ok_or("missing turn count")?;
            let hits = value.parse::<u64>().map_err(|_| "bad turn count")?;
            if hits == 0 || counts.insert(site(key)?, hits).is_some() || counts.len() > LIMIT {
                return Err("invalid turn counts".into());
            }
            continue;
        }
        if !counts.is_empty() || samples.len() >= MAX_SAMPLES {
            return Err("unexpected turn sample".into());
        }
        let (id, pc, hints) = parse_sample(std::iter::once(line).chain(&mut lines), hash)?;
        if samples.insert((id, pc), hints).is_some() {
            return Err("duplicate turn sample".into());
        }
    }
    if !done {
        return Err("missing or stale automatic turn footer".into());
    }
    samples
        .into_iter()
        .map(|(at, hints)| {
            let hits = *counts
                .get(&at)
                .filter(|&&n| n >= SAMPLE_AT)
                .ok_or("missing or short turn count")?;
            Ok(Candidate { at, hits, hints })
        })
        .collect()
}

mod plan;
pub(crate) use plan::Plan;
