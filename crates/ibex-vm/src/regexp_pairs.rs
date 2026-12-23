//! @ref LLP 0003#2 — linear scan for a lazy capture between equal ASCII delimiters.

use super::*;
use crate::regexp::FLAG_S;
use crate::regexp_fast::FastMatcher;

// Check the compiled instructions. The body accepts every code unit,
// and tries the closing delimiter before taking another unit.
fn delimiter(re: &CompiledRegExp) -> Option<u8> {
    let [
        Op::Save(0),
        Op::Lit(a),
        Op::Save(2),
        Op::Split(8, 4),
        Op::MarkProgress(0),
        body,
        Op::CheckProgress(0),
        Op::Jump(3),
        Op::Save(3),
        Op::Lit(b),
        Op::Save(1),
        Op::Match,
    ] = &*re.ops
    else {
        return None;
    };
    if a != b
        || *a >= 128
        || re.flags & (FLAG_I | FLAG_Y | FLAG_U) != 0
        || re.num_captures != 2
        || re.literal_prefix != [*a as u8]
        || re.dfa.is_some()
        || !matches!(re.fast_matcher, FastMatcher::RequiredByte(c) if u16::from(c) == *a)
    {
        return None;
    }
    match *body {
        Op::Dot if re.flags & FLAG_S != 0 => {}
        Op::Class(id) => {
            let class = re.classes.get(id as usize)?;
            if !class.negated
                || class.ascii_bits != [0; 2]
                || !class.ranges.is_empty()
                || !class.astral_ranges.is_empty()
                || class.specials != 0
                || !class.unicode_props.is_empty()
            {
                return None;
            }
        }
        _ => return None,
    }
    Some(*a as u8)
}

// Positions and charges count code units. A byte equal to the delimiter
// inside a different UTF-16 unit cannot begin or end a capture.
fn find(input: RegExpInput<'_>, start: usize, byte: u8) -> Option<usize> {
    match input {
        RegExpInput::Latin1(bytes) => {
            crate::simd::find_byte_simd(&bytes[start..], byte).map(|rel| start + rel)
        }
        RegExpInput::Utf16(bytes) => find_ascii_unit_utf16(bytes, start, input.len(), byte),
    }
}

// A failed lazy iteration visits Split, Save, Lit, MarkProgress,
// Class/Dot, CheckProgress and Jump. A successful pair costs the
// search and prefix ticks, three opening and five closing instructions.
fn scan(
    input: RegExpInput<'_>,
    byte: u8,
    global: bool,
    budget: usize,
    mut hit: impl FnMut(usize, usize),
) -> usize {
    let mut at = 0;
    let mut cost = 0;
    while let Some(start) = find(input, at, byte) {
        let Some(close) = find(input, start + 1, byte) else {
            // The last opening delimiter cannot have another candidate
            // after it. The failed class replaces Save(1), Match, then
            // the prefix search runs once more if any input remains.
            let tail = input.len() - start - 1;
            return cost + 10 + 7 * tail + usize::from(tail != 0);
        };
        let end = close + 1;
        cost += 10 + 7 * (close - start - 1);
        if cost > budget {
            return cost;
        }
        hit(start, end);
        if !global {
            return cost;
        }
        at = end;
    }
    // A missing required byte selects the fixed-cost prefilter.
    if at == 0 {
        input.len().max(1)
    } else {
        cost + 1 + usize::from(at < input.len())
    }
}

pub(crate) fn charge(re: &CompiledRegExp, input: RegExpInput<'_>) -> Option<usize> {
    let FastMatcher::RequiredByte(byte) = re.fast_matcher else {
        return None;
    };
    if let Some(byte) = delimiter(re) {
        Some(scan(input, byte, true, usize::MAX, |_, _| {}))
    } else if find(input, 0, byte).is_none() {
        Some(input.len().max(1))
    } else {
        None
    }
}

pub(super) fn collect(
    re: &CompiledRegExp,
    input: RegExpInput<'_>,
    global: bool,
    budget: usize,
) -> Option<(Result<FlatMatches, RegExpError>, usize)> {
    if re.num_captures != 2 {
        return None;
    }
    let byte = delimiter(re)?;
    // A body costs at most seven steps per unit. Keep the bound in
    // usize even on 32-bit targets.
    if input.len() > (usize::MAX - 4) / 7 {
        return None;
    }
    let mut caps = Vec::new();
    let cost = scan(input, byte, global, budget, |start, end| {
        caps.extend_from_slice(&[start, end, start + 1, end - 1]);
    });
    Some(if cost > budget {
        (Err(RegExpError::BudgetExceeded), budget)
    } else {
        (
            Ok(FlatMatches {
                num_captures: 2,
                caps,
            }),
            cost,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regexp::{FLAG_G, compile_regexp};

    fn ordinary(
        re: &CompiledRegExp,
        text: RegExpInput<'_>,
        global: bool,
        budget: usize,
    ) -> (Option<Vec<usize>>, usize) {
        if let Some(flat) =
            re.fast_matcher
                .try_exec_all_latin1(text, global, re.flags, re.num_captures)
        {
            return (Some(flat.caps), text.len().max(1));
        }
        let mut scratch = ExecScratch::default();
        scratch.prepare(4, re.num_progress_slots);
        let mut left = budget;
        let mut at = 0;
        let mut caps = Vec::new();
        while at <= text.len() {
            match re.exec_next_into(text, at, &mut scratch, &mut left) {
                Ok(false) => break,
                Ok(true) => {
                    caps.extend_from_slice(&scratch.caps);
                    if !global {
                        break;
                    }
                    at = scratch.caps[1];
                }
                Err(RegExpError::BudgetExceeded) => return (None, budget - left),
                Err(other) => panic!("{other:?}"),
            }
        }
        (Some(caps), budget - left)
    }

    #[test]
    fn pairs_match_every_position_capture_and_charge() {
        for (pattern, flags) in [("~([^]*?)~", FLAG_G), ("~(.*?)~", FLAG_S)] {
            let re = compile_regexp(pattern, flags).unwrap();
            assert!(delimiter(&re).is_some(), "{pattern} {:?}", re.ops);
            for n in 0..=9 {
                for mask in 0..(1 << n) {
                    let bytes: Vec<_> = (0..n)
                        .map(|i| {
                            if mask & (1 << i) != 0 {
                                b'~'
                            } else if i % 2 == 0 {
                                b'\n'
                            } else {
                                0xfe
                            }
                        })
                        .collect();
                    let wide: Vec<_> = bytes
                        .iter()
                        .enumerate()
                        .flat_map(|(i, &b)| {
                            let unit: u16 = if b == b'~' {
                                b.into()
                            } else {
                                [0x017e, 0x7e00, 0xd83c, 0xdfb5, 0x2028, 0xdc00, 0xd800, 0x0a]
                                    [i % 8]
                            };
                            unit.to_le_bytes()
                        })
                        .collect();
                    for input in [RegExpInput::Latin1(&bytes), RegExpInput::Utf16(&wide)] {
                        let wide_input = matches!(input, RegExpInput::Utf16(_));
                        for global in [false, true] {
                            let (_, full) = ordinary(&re, input, global, MAX_BACKTRACK_STEPS);
                            if global {
                                assert_eq!(charge(&re, input), Some(full));
                            }
                            for budget in [
                                n.max(1),
                                full.saturating_sub(1).max(n.max(1)),
                                full.max(n.max(1)),
                                MAX_BACKTRACK_STEPS,
                            ] {
                                let (result, cost) = collect(&re, input, global, budget).unwrap();
                                assert_eq!(
                                    (result.ok().map(|m| m.caps), cost),
                                    ordinary(&re, input, global, budget),
                                    "{pattern} {bytes:?} wide={wide_input} global={global} budget={budget}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pairs_decline_non_equivalent_programs() {
        for (source, flags) in [
            ("~([^]*?)!", 0),
            ("~([^a]*?)~", 0),
            ("~(.*?)~", 0),
            ("~([^]*)~", 0),
            ("~([^]*?)~", FLAG_Y),
            ("~([^]*?)~", FLAG_I),
            ("~([^]*?)~", FLAG_U),
        ] {
            assert!(
                delimiter(&compile_regexp(source, flags).unwrap()).is_none(),
                "{source} flags {flags}"
            );
        }
    }
}
