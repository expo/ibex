use super::*;

#[test]
fn suffix_scan_preserves_every_backtracking_tick_and_capture() {
    use crate::regexp::compile_regexp;
    let wide: Vec<u8> = "q𐐀\u{3000}1a\n2\t"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let inputs = [
        RegExpInput::Latin1(b"a  b421_   "),
        RegExpInput::Latin1(b"0a_!!55"),
        RegExpInput::Utf16(&wide),
    ];
    for pattern in [
        r"^\s*|\s*$",
        r"^(q)|\D*$",
        r"\w*$",
        r"\W*$",
        r"\d*$",
        r"\S*$",
    ] {
        let re = compile_regexp(pattern, 0).unwrap();
        let mut state = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
        for input in inputs {
            for start in 1..=input.len() {
                let mut left = 1000;
                let matched = (start..=input.len())
                    .any(|p| re.try_at(input, p, &mut state, &mut left).unwrap());
                assert!(matched);
                let captures = state.caps.clone();
                let cost = 1000 - left;
                for budget in 0..=cost + 1 {
                    let mut remaining = budget;
                    let result = re
                        .try_suffix(input, start, &mut state, &mut remaining)
                        .unwrap();
                    if budget < cost {
                        assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
                        assert_eq!(remaining, 0);
                    } else {
                        assert!(result.unwrap());
                        assert_eq!(remaining, budget - cost);
                        assert_eq!(state.caps, captures);
                    }
                }
            }
        }
    }
}

#[test]
fn forward_trials_match_backtracking_captures_and_budget_boundaries() {
    use crate::regexp::compile_regexp;
    for (source, text, fast) in [
        (r"(\w+):([^;]*)(;(\d+))?", "a:key;42", true),
        (r"(\w+):([^;]*)(;(\d+))?", "a:key", true),
        (r"(a|b)(c)(d)", "bcd", true),
        (r"(a+)(a)(b)", "aaab", false),
        (r"((a)?b)+(c)", "babc", false),
        (r#"^(\S+) - \[([^\]]+)\] "(\w+)" (\d+)$"#, "::1 - [2026-12-25] \"GET\" 200", true),
        (r"^(\D+)(\d)(\W+)(.*)$", "ab7--rest", true),
        (r"^(\w)(\s)([a-f])(\D)$", "x\tc!", true),
        (r"^(\s*)(\S)(\s+)$", "\u{b}q \n", true),
    ] {
        let c = compile_regexp(source, 0).unwrap();
        let mut s = ExecScratch::new(2 * c.num_captures, c.num_progress_slots);
        let b = text.as_bytes();
        let input = RegExpInput::Latin1(b);
        let mut remain = 1024;
        assert!(c.exec_ops(&c.ops, input, 0, false, &mut s, &mut remain).unwrap());
        let expected = s.caps.clone();
        let cost = 1024 - remain;
        s.reset();
        assert_eq!(c.first_path(b, &mut s), fast.then_some(cost), "{source}");
        for budget in 0..=cost + 128 {
            let mut left = budget;
            let res = c.try_at(input, 0, &mut s, &mut left);
            if budget < cost {
                assert!(matches!(res, Err(RegExpError::BudgetExceeded)));
                assert_eq!(left, 0);
            } else {
                assert!(res.unwrap());
                assert_eq!(left, budget - cost);
                assert_eq!(s.caps, expected);
            }
        }
    }
}

#[test]
fn forward_trials_agree_with_the_backtracker_on_random_text() {
    use crate::regexp::{FLAG_M, FLAG_S, FLAG_U, compile_regexp};
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    let mut found = 0;
    for source in [
        r"^(\S+)(\s)(\w*)(\W?)$", r"(\D*)(\d+)(\s*)$", r"^(\w)([^ ]+) (\S)", r"(\W+)(\w+)(\D)",
        r"^(\s*)(a|\d)(.*)$", r"(\S)(\s+)(\S*)(\n)?", r"^(\d*)$|(\w)([a\xe9])",
    ] {
        for flags in [0, FLAG_M, FLAG_S, FLAG_U] {
            let re = compile_regexp(source, flags).unwrap();
            let mut trial = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
            let mut plain = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
            for _ in 0..4_000 {
                let text: Vec<u8> = (0..next(24)).map(|_| b"aab_019  \t\n\r-\xa0\xe9\xff"[next(16)]).collect();
                trial.reset();
                let Some(cost) = re.first_path(&text, &mut trial) else { continue };
                let mut left = 100_000;
                let input = RegExpInput::Latin1(&text);
                plain.reset();
                assert!(re.exec_ops(&re.ops, input, 0, false, &mut plain, &mut left).unwrap());
                assert_eq!((cost, &trial.caps), (100_000 - left, &plain.caps), "{source} {flags} {text:?}");
                found += 1;
            }
        }
    }
    assert!(found > 5_000, "{found}");
}

#[test]
fn failing_forward_trials_pause_and_never_change_a_result() {
    let re = crate::regexp::compile_regexp(r"^(\w+) (\d+) (\S+)$", 0).unwrap();
    let mut state = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
    let mut run = |text: &str| {
        let mut left = 1000;
        let hit = re.try_at(RegExpInput::Latin1(text.as_bytes()), 0, &mut state, &mut left).unwrap();
        let mut fresh = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
        let mut other = 1000;
        assert_eq!(re.exec_ops(&re.ops, RegExpInput::Latin1(text.as_bytes()), 0, false, &mut fresh, &mut other).unwrap(), hit);
        assert_eq!(left, other);
        if hit {
            assert_eq!(state.caps, fresh.caps);
        }
        (hit, *state.short.failures.iter().max().unwrap())
    };
    for i in 1..=4 {
        assert_eq!(run("ab 12 c d").1, i);
    }
    // Fifteen calls go straight to the backtracker, whether they match or not.
    for i in 0..15 {
        let (hit, count) = run(if i % 2 == 0 { "ab 12 c" } else { "ab 12 c d" });
        assert_eq!((hit, count), (i % 2 == 0, 5 + i));
    }
    // The next one tries again, and a success ends the pause.
    assert_eq!(run("ab 12 c").1, 0);
}

#[test]
fn global_word_runs_match_individual_searches_including_the_final_miss() {
    for source in [r"\b\w+\b", r"\w+\b", r"\b\w+"] {
        check_runs(source, |c, bytes, grant| c.exec_all_flat_budgeted(RegExpInput::Latin1(bytes), true, grant));
    }
}

#[test]
fn ordered_runs_preserve_overlaps_misses_and_budget() {
    for source in [r"[a-z]+|\d+|\s+|.", r"\d|\w+|\s", r"\S+|[\n\r]", r"\w+|\D+", r"\d+|[a-z]|[\x80-\xff]+"] {
        check_runs(source, |c, bytes, grant| c.ordered_runs(bytes, grant).unwrap());
    }
    for source in [r"\w*|\d+", r"(\w+)|\s", r"a|[a-z]+b", r"(?=x)|[xy]"] {
        let c = crate::regexp::compile_regexp(source, crate::regexp::FLAG_G).unwrap();
        assert!(c.ordered_runs(b"xy", 10).is_none());
    }
}

#[cfg(test)]
fn check_runs(
    source: &str,
    scan: impl Fn(&CompiledRegExp, &[u8], usize) -> (Result<FlatMatches, RegExpError>, usize),
) {
    let c = crate::regexp::compile_regexp(source, crate::regexp::FLAG_G).unwrap();
    for bytes in [b"".as_slice(), b"a", b"\xe9abc 42_!z", b"7...alpha beta.", b"___a0", b"\xa0_\t\r\n9Zz9+\xff"] {
        let input = RegExpInput::Latin1(bytes);
        let mut s = ExecScratch::new(2, 0);
        let mut pos = 0;
        let mut left = 1024;
        let mut caps = Vec::new();
        while c.exec_next_into(input, pos, &mut s, &mut left).unwrap() {
            caps.extend_from_slice(&s.caps);
            pos = s.caps[1];
        }
        let cost = 1024 - left;
        for budget in 0..=cost + 1 {
            let (res, used) = scan(&c, bytes, budget);
            assert_eq!(used, cost.min(budget), "{source} {bytes:?}");
            if budget < cost {
                assert!(matches!(res, Err(RegExpError::BudgetExceeded)));
            } else {
                assert_eq!(res.unwrap().caps, caps);
            }
        }
    }
}

#[test]
fn delimited_literals_match_scalar_failures_and_restore_the_group() {
    let wide: Vec<u8> = "abc😀xx#abcX12345678,abc42"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for source in [r"(^|[^#])abc(\d+)", r"(?:^|[,;])a", r"(^|[^,])x(y)?"] {
        let c = crate::regexp::compile_regexp(source, 0).unwrap();
        let mut s = ExecScratch::new(2 * c.num_captures, c.num_progress_slots);
        for input in [
            RegExpInput::Latin1(b"abc42.....#abc4..#abc..,abc5"),
            RegExpInput::Latin1(b"no matches in this sentence"),
            RegExpInput::Utf16(&wide),
        ] {
            for start in [0, 1, 3] {
                let mut left = 1024;
                let found = (start..=input.len()).any(|pos| {
                    if c.has_first_ascii_mask && (pos == input.len() || {
                        let u = input.unit(pos);
                        u < 128 && !c.first_ascii_allows(u as u8)
                    }) {
                        return false;
                    }
                    c.try_at(input, pos, &mut s, &mut left).unwrap()
                });
                let expected = s.caps.clone();
                let cost = 1024 - left + 1;
                for budget in 0..=cost + 1 {
                    let mut remain = budget;
                    let result = c.exec_next_into(input, start, &mut s, &mut remain);
                    assert_eq!(remain, budget.saturating_sub(cost));
                    if budget < cost {
                        assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
                    } else {
                        assert_eq!(result.unwrap(), found);
                        if found {
                            assert_eq!(s.caps, expected);
                        }
                    }
                }
            }
        }
    }
}
#[test]
fn short_matches_keep_every_capture_and_step_and_never_alias() {
    use crate::regexp::compile_regexp;
    use crate::regexp_es2024::TRIAL_STEPS;
    let re = Arc::new(compile_regexp(r"abcd(x)?(y)?(e(fgh))", 0).unwrap());
    let alt = Arc::new(compile_regexp(r"^(abc)(d)zefgh$", 0).unwrap());
    let many = Arc::new(compile_regexp(r"()()()()()()()()()()()()()", 0).unwrap());
    let mut scratch = ExecScratch::new(0, 0);
    let mut reference = ExecScratch::new(0, 0);
    let latin = RegExpInput::Latin1(b"abcdxefgh");
    for _ in 0..35 {
        let _ = re.short_exec(latin, 0, MAX_BACKTRACK_STEPS, &mut scratch);
    }
    assert_eq!(Arc::weak_count(&re), 1);
    // Equal length with the same head and tail deliberately maps to one slot.
    let wide: Vec<_> = "abcdyefgh".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for p in [&re, &alt, &many] {
        for input in [
            latin, RegExpInput::Latin1(b"abcdyefgh"), RegExpInput::Latin1(b"abcdzefgh"),
            latin, RegExpInput::Latin1(b""), RegExpInput::Latin1(&[b'a'; 33]),
            RegExpInput::Utf16(&wide),
        ] {
            for start in 0..=1 {
                for grant in [MAX_BACKTRACK_STEPS, 0, 1, 4, TRIAL_STEPS, MAX_BACKTRACK_STEPS] {
                    let expected = p.exec_at_budgeted(input, start, grant);
                    for _ in 0..2 {
                        let got = p.short_exec(input, start, grant, &mut scratch);
                        assert_eq!(format!("{got:?}"), format!("{expected:?}"));
                    }
                    let expected = p.test_at_budgeted_with_scratch(input, start, grant, &mut reference);
                    for _ in 0..2 {
                        let got = p.short_test(input, start, grant, &mut scratch);
                        assert_eq!(format!("{got:?}"), format!("{expected:?}"));
                    }
                }
            }
        }
    }
    scratch.reset_for_reuse();
    assert_eq!(Arc::weak_count(&re) + Arc::weak_count(&alt) + Arc::weak_count(&many), 0);
}

#[test]
fn outer_runs_agree_with_the_general_engine() {
    use crate::regexp::{FLAG_G, FLAG_M, FLAG_S, FLAG_U, FLAG_Y, compile_regexp};
    use crate::regexp_fast::FastMatcher;
    for (source, flags, leading) in [
        (r"\/+$", 0, false),
        (r"\s+$", FLAG_U, false),
        (r"[^b]+$", FLAG_G, false),
        (r".+$", 0, false),
        (r".+$", FLAG_S, false),
        (r"^\s+|\s+$", FLAG_G, true),
        (r"^[/ ]+|[ /]+$", 0, true),
        (r"^\W+|\W+$", FLAG_G, true),
    ] {
        let fast = compile_regexp(source, flags).unwrap();
        assert!(
            matches!(fast.fast_matcher, FastMatcher::TrailingRun { leading: l, .. } if l == leading),
            "{source}"
        );
        let mut plain = compile_regexp(source, flags).unwrap();
        plain.fast_matcher = FastMatcher::None;
        plain.dfa = None;
        // Every text of up to five of these characters.
        let set = b" /b\n\xa0";
        for n in 0..=5u32 {
            for mut code in 0..set.len().pow(n) {
                let text: Vec<u8> = (0..n)
                    .map(|_| {
                        let c = set[code % set.len()];
                        code /= set.len();
                        c
                    })
                    .collect();
                let input = RegExpInput::Latin1(&text);
                for start in 0..=text.len() + 1 {
                    let span = |r: &CompiledRegExp| r.exec_at(input, start).unwrap().map(|m| (m.start, m.end));
                    assert_eq!(span(&fast), span(&plain), "{source} {text:?} {start}");
                }
                for global in [true, false] {
                    let caps = |r: &CompiledRegExp| r.exec_all_flat_budgeted(input, global, 100_000).0.unwrap().caps;
                    assert_eq!(caps(&fast), caps(&plain), "{source} {text:?}");
                }
            }
        }
    }
    // These need more than the two scans.
    for (source, flags) in [
        (r"\s+$", FLAG_M),
        (r"\s+$", FLAG_Y),
        (r"\s*$", 0),
        (r"\s+?$", 0),
        (r"(\s+)$", 0),
        (r"^\s+|\d+$", 0),
        (r"\s+$|^\s+", 0),
    ] {
        let re = compile_regexp(source, flags).unwrap();
        assert!(!matches!(re.fast_matcher, FastMatcher::TrailingRun { .. }), "{source}");
    }
}
