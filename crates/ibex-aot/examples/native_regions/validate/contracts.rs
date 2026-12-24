//! @ref LLP 0037.000.001#5-recover-exactly-once — rederive all class checks at verified calls.
use super::{Input, Program};
use crate::{
    profile::RESULT,
    schema::{ANY, CLOSURE},
};
use ibex_aot::pgo_feedback::ValueFeedback as V;

const OBJECT: u32 = (V::OBJECT | V::PLAIN | V::ARRAY | V::TYPED) as u32 | CLOSURE;
const CLASSES: [u32; 6] = [
    V::NUMBER as u32,
    V::STRING as u32,
    V::BOOL as u32,
    OBJECT,
    V::UNDEFINED as u32,
    V::NULL as u32,
];

// @ref LLP 0037.000.001#17-check-values-once-at-the-producer — independently classify the full union.
pub(super) fn storage(forms: u32) -> u32 {
    const EMPTY: u32 = (V::UNDEFINED | V::NULL) as u32;
    match forms {
        0 => 0,
        m if m & !u32::from(V::NUMBER | V::SMI) == 0 => 1,
        m if m == u32::from(V::UNDEFINED) => 2,
        m if m == u32::from(V::NULL) => 3,
        m if m & !(EMPTY | u32::from(V::BOOL)) == 0 => 4,
        m if m & !(EMPTY | OBJECT) == 0 => 5,
        m if m & !EMPTY == u32::from(V::STRING) => 6,
        m if m & !EMPTY == u32::from(V::CELL) => 7,
        _ => 0,
    }
}

pub(super) fn single(forms: u32) -> bool {
    forms.is_power_of_two() || (forms != 0 && forms & !OBJECT == 0)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Checks {
    pub contracts: usize,
    pub before: usize,
    pub external: usize,
    pub after: usize,
    pub resumed: usize,
    pub loop_checks: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Entry {
    Parameter(u32),
    Result(u32),
    Backedge,
}

// Count abstentions in the denominator. At most one observation in
// two hundred may differ. Work in misses rather than percentages.
fn choose(votes: &[u32; 9]) -> Result<u32, String> {
    let total = votes[2];
    if votes[3..].iter().map(|&n| u64::from(n)).sum::<u64>() > u64::from(total) {
        return Err("invalid counts for a call position".into());
    }
    Ok(votes[3..]
        .iter()
        .zip(CLASSES)
        .find_map(|(&n, form)| (n >= 512 && total - n <= total / 200).then_some(form))
        .unwrap_or(0))
}

pub(super) fn assumptions(
    p: &Program,
    input: &Input,
    starts: &[u32],
    slots: &mut [[u32; 3]],
) -> Result<Vec<u32>, String> {
    let mut needed = vec![0; slots.len()];
    for votes in &input.graph.votes {
        let owner = votes[0] as usize;
        let id = if votes[1] == RESULT {
            owner + 1
        } else {
            let body = &p.bodies[owner - 1];
            let rank = body.live_in[0]
                .iter()
                .position(|r| u32::from(r) == votes[1])
                .ok_or("guard proposed for a dead parameter")?;
            starts[owner - 1] as usize + rank
        };
        if slots[id][1] as usize != id || slots[id][2] != 0 {
            return Err("guard proposed on an alias or existing seed".into());
        }
        let required = choose(votes)?;
        needed[id] = required;
        slots[id][2] = required;
    }
    Ok(needed)
}

pub(super) fn verify(
    links: &[[u32; 2]],
    entries: &[(usize, Entry)],
    slots: &[[u32; 3]],
    needed: &[u32],
    functions: usize,
    proposed: &[[u32; 4]],
) -> Result<Checks, String> {
    let mut checks = Checks::default();
    // A forced result can be discharged only if every incoming normal
    // return satisfies it. Throwing edges never consume such a result.
    let mut returns = vec![false; functions + 1];
    let requires = |src: u32, dst: u32| {
        let guard = needed[dst as usize];
        guard != 0 && slots[src as usize][2] & !guard != 0
    };
    for &[src, dst] in links {
        if dst as usize <= functions && requires(src, dst) {
            returns[dst as usize] = true;
        }
    }
    let mut entries = entries.iter().peekable();
    for (i, (&[src, dst], row)) in links.iter().zip(proposed).enumerate() {
        let entry = entries
            .next_if(|&&(edge, _)| edge == i)
            .map(|&(_, kind)| kind);
        let allowed = slots[dst as usize][2];
        let external = if entry.is_some() && allowed != ANY {
            allowed
        } else {
            0
        };
        let mut expected = 0;
        match entry {
            Some(Entry::Parameter(site)) => {
                checks.external += usize::from(external != 0);
                if requires(src, dst) {
                    expected = site << 1;
                    checks.before += 1;
                }
            }
            Some(Entry::Result(site)) => {
                checks.resumed += usize::from(external != 0);
                if returns[src as usize] {
                    expected = (site << 1) | 1;
                    checks.after += 1;
                }
            }
            other => {
                if dst as usize > functions && needed[dst as usize] != 0 {
                    return Err("unchecked branch into specialized parameter".into());
                }
                if matches!(other, Some(Entry::Backedge)) {
                    checks.loop_checks += usize::from(external != 0);
                }
            }
        }
        if *row != [src, dst, expected, external] {
            return Err(format!("bad SSA transfer or check phase at edge {i}"));
        }
    }
    if entries.next().is_some() {
        return Err("missing entry transfers".into());
    }
    Ok(checks)
}

#[cfg(test)]
#[test]
fn abstentions_and_exact_thresholds() {
    for (hits, total, form) in [
        (511, 511, 0),
        (512, 512, OBJECT),
        (995, 1000, OBJECT),
        (994, 1000, 0),
        (u32::MAX, u32::MAX, OBJECT),
    ] {
        assert_eq!(choose(&[1, 2, total, 0, 0, 0, hits, 0, 0]), Ok(form));
    }
    assert!(choose(&[1, 2, 512, 512, 0, 0, 1, 0, 0]).is_err());
}
