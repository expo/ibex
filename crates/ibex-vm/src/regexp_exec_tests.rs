//! Unit tests for the backtracking executor and its trial-cost cache.

use super::*;

#[test]
fn nested_counter_writes_restore_the_first_value_and_charge_each_retry() {
    let re = crate::regexp::compile_regexp("x", 0).unwrap();
    for slots in [1, 2, 3, 12] {
        let last = (slots - 1) as u16;
        // The outer branch changes one counter twice. The inner branch
        // changes the first and last counters, then both branches fail.
        let ops = [
            Op::Split(1, 10),
            Op::SetCounter(last, 77),
            Op::DecCounter(last),
            Op::Split(4, 8),
            Op::SetCounter(0, 9),
            Op::SetCounter(last, 0),
            Op::SetCounter(0, 3),
            Op::Lit(b'x' as u16),
            Op::JZero(last, 10),
            Op::Lit(b'y' as u16),
            Op::Match,
        ];
        let original = (1..=slots).collect::<Vec<_>>();
        let mut state = ExecScratch::new(2, slots);
        for grant in 0..=11 {
            state.reset();
            state.prog.copy_from_slice(&original);
            let mut left = grant;
            let result = re.exec_ops(
                &ops,
                RegExpInput::Latin1(b"z"),
                0,
                false,
                &mut state,
                &mut left,
            );
            assert_eq!(left, 0);
            match grant {
                3 => assert_eq!(state.bt_prog.len(), slots.min(2)),
                7 => assert_eq!(state.bt_prog.len(), slots.min(2) + slots),
                8 => {
                    assert_eq!(state.prog[slots - 1], 76);
                    assert_eq!(state.bt_prog.len(), slots.min(2));
                }
                _ => {}
            }
            if grant < 11 {
                assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
            } else {
                assert!(result.unwrap());
                assert_eq!(state.prog, original);
                assert!(state.bt_prog.is_empty());
            }
        }
    }
}

#[test]
fn nested_retries_restore_shared_capture_and_progress_checkpoints() {
    let re = crate::regexp::compile_regexp("(a)", 0).unwrap();
    // The outer alternative and the greedy run start with the same state.
    // Each length overwrites both arrays, as does the inner alternative.
    let ops = [
        Op::Split(1, 9),
        Op::GreedyDigit(false, 0),
        Op::Save(2),
        Op::MarkProgress(0),
        Op::Split(5, 8),
        Op::SetCounter(0, 77),
        Op::Save(3),
        Op::Lit(b'x' as u16),
        Op::Lit(b'y' as u16),
        Op::Match,
    ];
    let mut state = ExecScratch::new(4, 1);
    let cost = 1 + 1 + 3 + 4 * 7 + 1;
    for budget in 0..=cost {
        state.reset();
        let mut left = budget;
        let result = re.exec_ops(
            &ops,
            RegExpInput::Latin1(b"123"),
            0,
            false,
            &mut state,
            &mut left,
        );
        assert_eq!(left, 0);
        if budget < cost {
            assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
        } else {
            assert!(result.unwrap());
            assert_eq!(state.caps, [UNSET; 4]);
            assert_eq!(state.prog, [UNSET]);
        }
    }
}

#[test]
fn backtracking_undoes_captures_published_by_lookahead() {
    let re = crate::regexp::compile_regexp("(?=(ab))ac|ab", 0).unwrap();
    let mut state = ExecScratch::new(4, re.num_progress_slots);
    let mut left = 100;
    assert!(
        re.exec_ops(
            &re.ops,
            RegExpInput::Latin1(b"ab"),
            0,
            false,
            &mut state,
            &mut left
        )
        .unwrap()
    );
    assert_eq!(state.caps, [0, 2, UNSET, UNSET]);
}

#[test]
fn rejected_alternative_restores_captures_and_charges_the_first_atom() {
    let re = crate::regexp::compile_regexp("(a)?b", FLAG_I).unwrap();
    // Only the failing arm clears the previously saved capture and progress.
    let ops = [
        Op::Save(0),
        Op::Split(2, 7),
        Op::MarkProgress(0),
        Op::ClearCaptures(1, 1),
        Op::Save(2),
        Op::Lit(b'a' as u16),
        Op::Save(3),
        Op::Lit(b'b' as u16),
        Op::Save(1),
        Op::Match,
    ];
    for (bytes, cost, saved) in [(b"b".as_slice(), 9, 1), (b"Ab".as_slice(), 10, 0)] {
        for budget in 0..=cost + 1 {
            let mut state = ExecScratch::new(4, 1);
            state.caps[2..].copy_from_slice(&[1, 1]);
            state.prog[0] = 1;
            let mut left = budget;
            let hit = re.exec_ops(
                &ops,
                RegExpInput::Latin1(bytes),
                0,
                false,
                &mut state,
                &mut left,
            );
            if budget < cost {
                assert!(matches!(hit, Err(RegExpError::BudgetExceeded)));
                assert_eq!(left, 0);
            } else {
                assert!(hit.unwrap());
                assert_eq!(left, budget - cost);
                assert_eq!(state.caps, [0, bytes.len(), saved, 1]);
                assert_eq!(state.prog[0], saved);
            }
        }
    }
}

#[test]
fn class_probe_preserves_original_position_for_a_retry() {
    let re = crate::regexp::compile_regexp("[ab]", FLAG_I).unwrap();
    let ops = [
        Op::Split(1, 4),
        Op::Class(0),
        Op::Dot,
        Op::AnchorEnd,
        Op::Save(0),
        Op::Match,
    ];
    for (text, cost, pos) in [(b"Ab".as_slice(), 6, 2), (b"A", 5, 0), (b"c", 4, 0)] {
        let mut state = ExecScratch::new(2, 0);
        let mut left = cost;
        let input = RegExpInput::Latin1(text);
        assert!(
            re.exec_ops(&ops, input, 0, false, &mut state, &mut left)
                .unwrap()
        );
        assert_eq!(state.caps[0], pos);
        assert_eq!(left, 0);
    }
}

// @ref LLP 0003#2 — only the failed alternatives can skip subprogram entry.
#[test]
fn failed_lookahead_branches_keep_their_step_cost() {
    let mut re = crate::regexp::compile_regexp("(?=[ab])(?=a)", FLAG_I).unwrap();
    re.sub_progs[0].ops = vec![
        Op::Split(1, 3),
        Op::Class(0),
        Op::Jump(7),
        Op::Split(4, 6),
        Op::Lit(99),
        Op::Jump(7),
        Op::Lookaround(1, true, true),
        Op::Match,
    ];
    for (text, hit, cost) in [
        (b"de", false, 8),
        (b"Ae", true, 10),
        (b"dC", true, 8),
        (b"da", true, 6),
    ] {
        let ops = [Op::Lookaround(0, hit, false), Op::Match];
        for budget in 0..=cost + 1 {
            let mut scratch = ExecScratch::new(2, 0);
            let mut left = budget;
            let input = RegExpInput::Latin1(text);
            let result = re.exec_ops(&ops, input, 1, false, &mut scratch, &mut left);
            if budget < cost {
                assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
            } else {
                assert!(matches!(result, Ok(true)));
            }
            assert_eq!(left, budget.saturating_sub(cost));
        }
    }
}

#[test]
fn adjacent_unit_assertions_charge_the_original_subprogram() {
    let mut re = crate::regexp::compile_regexp("(?=[ab])", FLAG_I).unwrap();
    for (sub, cost) in [
        (vec![Op::Class(0), Op::Match], 1),
        (
            vec![
                Op::Split(1, 3),
                Op::Class(0),
                Op::Jump(4),
                Op::Lit(99),
                Op::Match,
            ],
            3,
        ),
    ] {
        re.sub_progs[0].ops = sub;
        for behind in [false, true] {
            for text in [b"A".as_slice(), b"c", b"d", b""] {
                let hit = text == b"A" || (cost == 3 && text == b"c");
                let ops = [Op::Lookaround(0, hit, behind), Op::Match];
                let expected = 2 + cost + usize::from(hit && (behind || cost == 3));
                for budget in 0..=expected + 1 {
                    let mut state = ExecScratch::new(2, 0);
                    let mut left = budget;
                    let pos = if behind { text.len() } else { 0 };
                    let input = RegExpInput::Latin1(text);
                    let result = re.exec_ops(&ops, input, pos, false, &mut state, &mut left);
                    if budget < expected {
                        assert!(matches!(result, Err(RegExpError::BudgetExceeded)));
                    } else {
                        assert!(result.unwrap());
                    }
                    assert_eq!(left, budget.saturating_sub(expected));
                }
            }
        }
    }
}

#[test]
fn shorthand_alternatives_preserve_retries_and_charges() {
    // All three initial tests fail on an astral non-word character. The
    // negations fail on a matching ASCII character and at end of input.
    for (atom, byte) in [('s', ' '), ('d', '5'), ('w', 'x')] {
        for (c, text) in [(atom, "😀".to_owned()), (atom.to_ascii_uppercase(), byte.to_string())] {
            let source = format!(r"(\{c})?(.?)");
            let re = crate::regexp::compile_regexp(&source, FLAG_U).unwrap();
            let bytes: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let input = RegExpInput::Utf16(&bytes);
            for start in [0, input.len()] {
                let mut s = ExecScratch::new(6, re.num_progress_slots);
                let mut steps = 100;
                assert!(re.exec_ops(&re.ops, input, start, false, &mut s, &mut steps).unwrap());
                assert_eq!(&s.caps[2..], &[UNSET, UNSET, start, input.len()]);
                let mut short = 99 - steps;
                s.reset();
                assert!(matches!(
                    re.exec_ops(&re.ops, input, start, false, &mut s, &mut short),
                    Err(RegExpError::BudgetExceeded)
                ));
                assert_eq!(short, 0);
            }
        }
    }
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn unread_trials_use_an_alternate_bucket_after_warmup() {
    use crate::{Vm, VmConfig};
    use ibex_value::Value;
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.heap.gc_stress = false;
    vm.state.gc_stress = 0;
    let ptr = vm.alloc_str("subject").unwrap();
    let root = vm.push_root(Value::from_string(ptr));
    vm.collect_minor().unwrap();
    let ptr = vm.root_at(root).as_ptr().unwrap();
    let mut scratch = ExecScratch::default();
    let trial = |scratch: &mut ExecScratch, id, result| {
        scratch.trial_cost(&vm.heap, id, ptr, Trial::Exec, |_| result)
    };
    for _ in 0..80 {
        assert_eq!(trial(&mut scratch, 0, Some(1)), Some(1));
    }
    assert!(scratch.costs.entries.is_empty());
    let mut small = TrialCosts::default();
    small.allocate();
    let buckets = |id: u32| small.buckets((u64::from(id) << 32) | u64::from(ptr.raw()));
    let first = buckets(0).0;
    let mut others = (1..=u32::from(u16::MAX)).filter(|&id| {
        let (a, b) = buckets(id);
        a == first && b != first
    });
    let second = others.next().unwrap();
    let third = others.next().unwrap();
    for _ in 0..80 {
        assert_eq!(trial(&mut scratch, 0, Some(80)), Some(80));
    }
    assert_eq!(trial(&mut scratch, second, Some(24)), Some(24));
    assert_eq!(trial(&mut scratch, third, Some(2)), Some(2));
    if std::env::var_os("IBEX_JIT_NO_TRIAL_COSTS").is_none()
        && std::env::var_os("IBEX_JIT_NO_TRIAL_ALTERNATE").is_none()
    {
        for (id, cost) in [(0, 80), (second, 24), (third, 2)] {
            assert_eq!(trial(&mut scratch, id, None), Some(cost));
        }
    }
    vm.pop_roots(root);
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn indexed_trials_encode_only_exact_ends_and_charges() {
    use crate::regexp_es2024::TRIAL_STEPS;
    for cost in [0, 7, 8, 511, 512, TRIAL_STEPS] {
        assert_eq!(ExecScratch::pack_indexed(0, cost), Some(cost));
        assert_eq!(ExecScratch::unpack_indexed(cost), (0, cost));
        for end in [1, 63, 64, TRIAL_STEPS] {
            let entry = ExecScratch::pack_indexed(end, cost);
            if end < 64 && cost < 512 && std::env::var_os("IBEX_JIT_NO_TRIAL_END").is_none() {
                assert_eq!(ExecScratch::unpack_indexed(entry.unwrap()), (end, cost));
            } else {
                assert!(entry.is_none());
            }
        }
    }
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn trial_replay_switch_leaves_normal_lookup_intact() {
    use crate::{Vm, VmConfig};
    use ibex_value::Value;
    if std::env::var_os("IBEX_JIT_NO_TRIAL_COSTS").is_some() {
        return;
    }
    let mut vm = Vm::new(VmConfig {
        max_heap_bytes: TRIAL_MIN_HEAP,
        ..VmConfig::default()
    })
    .unwrap();
    let ptr = vm.alloc_str("subject").unwrap();
    let root = vm.push_root(Value::from_string(ptr));
    vm.collect_minor().unwrap();
    let ptr = vm.root_at(root).as_ptr().unwrap();
    let mut s = ExecScratch::default();
    for _ in 0..64 {
        s.trial_cost(&vm.heap, 0, ptr, Trial::Exec, |_| Some(8));
    }
    let replay = std::env::var_os("IBEX_JIT_NO_TRIAL_REPLAY").is_none();
    let check = |s: &mut ExecScratch| {
        assert_eq!(s.cached_cost(&vm.heap, 0, ptr, Trial::Exec), replay.then_some(8));
        assert_eq!(s.cached_cost(&vm.heap, 0, ptr, Trial::Replace), None);
        assert_eq!(s.trial_cost(&vm.heap, 0, ptr, Trial::Exec, |_| None), Some(8));
    };
    check(&mut s);
    s.costs.grow();
    check(&mut s);
    vm.pop_roots(root);
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn unread_trial_growth_keeps_exact_keys_until_major_gc() {
    use crate::{Vm, VmConfig};
    use ibex_value::Value;
    if [
        "IBEX_JIT_NO_TRIAL_COSTS",
        "IBEX_JIT_NO_TRIAL_ALTERNATE",
        "IBEX_JIT_NO_TRIAL_GROW",
        "IBEX_JIT_NO_TRIAL_REPLAY",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some())
    {
        return;
    }
    let mut vm = Vm::new(VmConfig {
        max_heap_bytes: 2 * TRIAL_MIN_HEAP,
        ..VmConfig::default()
    })
    .unwrap();
    vm.heap.gc_stress = false;
    vm.state.gc_stress = 0;
    let ptr = vm.alloc_str("subject").unwrap();
    let root = vm.push_root(Value::from_string(ptr));
    vm.collect_minor().unwrap();
    let ptr = vm.root_at(root).as_ptr().unwrap();
    let mut s = ExecScratch::default();
    let hi = u32::from(u16::MAX);
    for _ in 0..64 {
        s.trial_cost(&vm.heap, hi, ptr, Trial::Exec, |_| Some(200));
    }
    assert_eq!(s.costs.entries.len(), TrialCosts::BUCKETS);
    for id in 0..(2 * TrialCosts::BUCKETS + usize::from(TrialCosts::GROW_AFTER)) as u32 {
        s.trial_cost(&vm.heap, id, ptr, Trial::Exec, |_| Some(8));
    }
    assert_eq!(s.costs.entries.len(), 2 * TrialCosts::BUCKETS);
    assert_eq!(s.cached_cost(&vm.heap, hi, ptr, Trial::Exec), Some(200));
    assert_eq!(s.cached_cost(&vm.heap, hi, ptr, Trial::Replace), None);
    assert_eq!(s.cached_cost(&vm.heap, hi + 1, ptr, Trial::Exec), None);
    vm.collect_major().unwrap();
    assert_eq!(s.cached_cost(&vm.heap, hi, ptr, Trial::Exec), None);
    let live = vm.root_at(root).as_ptr().unwrap();
    assert_eq!(
        s.trial_cost(&vm.heap, hi, live, Trial::Exec, |_| Some(17)),
        Some(17)
    );
    assert_eq!(s.cached_cost(&vm.heap, hi, live, Trial::Exec), Some(17));
    vm.pop_roots(root);
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn trial_growth_hashes_the_subject_without_the_occupancy_bit() {
    if std::env::var_os("IBEX_JIT_NO_TRIAL_GROW").is_some() {
        return;
    }
    let mut table = TrialCosts {
        entries: vec![[0, 0]; TrialCosts::BUCKETS].into_boxed_slice(),
        scattered: true,
        ..Default::default()
    };
    let subject = ibex_value::HeapPtr32::new(0x10000);
    let key = TrialCosts::key(0, subject, Trial::Exec);
    let before = table.buckets(key).0;
    TrialCosts::insert(&mut table.entries[before], key);
    table.grow();
    assert_eq!(table.entries.len(), 2 * TrialCosts::BUCKETS);
    assert_eq!(table.lookup(table.buckets(key).0, key), Some(0));
}

#[cfg(all(test, feature = "jit"))]
#[test]
fn trial_buckets_match_only_full_keys_across_local_ranges() {
    use ibex_value::HeapPtr32;

    for count in [TrialCosts::BUCKETS, TrialCosts::BUCKETS * 2] {
        let mut table = TrialCosts {
            entries: vec![[0, 0]; count].into_boxed_slice(),
            ..Default::default()
        };
        let subject = HeapPtr32::new(0x10000);
        let zero_cost = TrialCosts::key(0, subject, Trial::Exec);
        let bucket = table.buckets(zero_cost).0;
        assert_eq!(table.lookup(bucket, 0), None);
        assert_eq!(table.lookup(bucket, zero_cost), None);
        TrialCosts::insert(&mut table.entries[bucket], zero_cost);
        assert_eq!(table.lookup(bucket, zero_cost), Some(0));
        assert_eq!(table.lookup(bucket, 0), None);
        let key = TrialCosts::key(11, subject, Trial::Exec);
        let neighbor = TrialCosts::key(11, HeapPtr32::new(subject.raw() + 8), Trial::Exec);
        let wrapped = TrialCosts::key(
            11, HeapPtr32::new(subject.raw() + 32 * count as u32), Trial::Exec,
        );
        let other = TrialCosts::key(11, subject, Trial::Replace);
        let index = table.buckets(key).0;
        assert_eq!(table.buckets(neighbor).0, index);
        assert_eq!(table.buckets(wrapped).0, index);
        assert_ne!(table.buckets(other).0, index);
        TrialCosts::insert(&mut table.entries[index], key | (1 << 48));
        TrialCosts::insert(&mut table.entries[index], neighbor | (9 << 48));
        assert_eq!(table.lookup(index, key), Some(1));
        assert_eq!(table.lookup(index, neighbor), Some(9));
        assert_eq!(table.lookup(index, wrapped), None);
        assert_eq!(table.lookup(index, other), None);
    }
}

// @ref LLP 0037.000#122 — dense and sparse matches must cost the same across step sizes.
#[test]
fn split_scan_cost_is_independent_of_match_density_and_grants() {
    use crate::{RunOutcome, Vm, VmConfig, VmError};

    for (src, cost, expected) in [
        (r#"globalThis.answer = "cat,dog.cow,bat fox bar pig rat dog wolf".split(/[\n\r\p{Z}\p{P}]+/u).length"#, 5u64, 10.0),
        (r#"globalThis.answer = "a b c d e f g h i j k l m n o p q r s t u v w x y z".split(/[ \n]/g).length"#, 6, 26.0),
        (r#"globalThis.answer = "A".repeat(2048).split(/[ ]+/g).length"#, 256, 1.0),
        (r#"globalThis.answer = /[ ,]+/g[Symbol.split]("a b, c d e f,g h i j k l m n o p q r s t u v w x y z").length"#, 6, 26.0),
        // @ref LLP 0037.000#227 — one-pass DFA splits must keep the same price.
        (r#"globalThis.answer = "note @blue now #45 then @gold ok".split(/(@[a-z]+|#\d+)/g).length"#, 4, 7.0),
        (r#"globalThis.answer = "ab--cd--ef--gh--ij--kl--mn--op--qr".split(/--/).length"#, 4, 9.0),
        (r#"globalThis.answer = "ab--cd-ef--gh--ij--kl--mn--op--qr".split(/(--)/g, 4).length"#, 4, 4.0),
        (r#"globalThis.answer = "plain text with no marker present".split(/(@[a-z]+|#\d+)/g).length"#, 4, 1.0),
    ] {
        let bytes =
            ibex_compile::compile_source(src, &ibex_compile::CompileOptions::classic_script()).unwrap();
        let create = |fuel_budget| Vm::new(VmConfig { fuel_budget, ..VmConfig::default() }).unwrap();
        for stress in [false, true] {
            for step in [1, 2, 5, 7, cost, u64::MAX] {
                let mut vm = create(step);
                vm.heap.gc_stress = stress;
                vm.state.gc_stress = u32::from(stress);
                let mut outcome = vm.run_module_stepped(bytes.clone()).unwrap();
                for _ in 0..=cost {
                    if !matches!(outcome, RunOutcome::OutOfFuel) {
                        break;
                    }
                    outcome = vm.resume_with_fuel(step).unwrap();
                }
                assert!(matches!(outcome, RunOutcome::Completed(_)), "{src} {step}");
                assert_eq!(vm.get_global("answer").as_f64(), Some(expected));
                assert_eq!(vm.fuel_spent(), cost);
            }
        }
        let mut strict = create(cost - 1);
        assert!(matches!(strict.run_module(bytes.clone()), Err(VmError::BudgetExceeded)));
        assert!(strict.get_global("answer").is_undefined());
        // Leave one tick to execute the assignment after the paid split.
        let mut strict = create(cost + 1);
        strict.run_module(bytes).unwrap();
        assert_eq!(strict.fuel_spent(), cost);
        assert_eq!(strict.get_global("answer").as_f64(), Some(expected));
    }
}

// @ref LLP 0037.000#221 — re-entering the native call would repeat the getter.
#[test]
fn split_species_keeps_the_first_constructor_across_small_grants() {
    let source = r#"
        globalThis.reads = 0;
        const x = /[ ]+/;
        Object.defineProperty(x, "constructor", {
            get() {
                if (++globalThis.reads !== 1) throw Error("constructor repeated");
                return RegExp;
            }
        });
        globalThis.answer = "a b c d e f g h i j k".split(x).length;
    "#;
    assert_eq!(check_resumable_matcher(source), 23);
}

// @ref LLP 0003#2 — a global replacement may need several calls to exec.
// The symbol lookup is observable exactly once, even on a one-tick grant.
#[test]
fn replace_all_preserves_the_symbol_getter_before_matching() {
    check_resumable_matcher(r#"
        globalThis.reads = 0;
        const x = /(?=z.?)z/g;
        Object.defineProperty(x, Symbol.replace, {
            get() {
                if (++globalThis.reads !== 1) throw Error("repeated lookup");
                return RegExp.prototype[Symbol.replace];
            }
        });
        const result = "3z4z5z6z7z8".replaceAll(x, () => "!");
        if (result !== "3!4!5!6!7!8") throw Error("result");
        globalThis.answer = result.length;
    "#);
}

fn check_resumable_matcher(source: &str) -> u64 {
    use crate::{RunOutcome, Vm, VmConfig, VmError};
    let bytes = ibex_compile::compile_source(source, &ibex_compile::CompileOptions::classic_script()).unwrap();
    let create = |fuel_budget| Vm::new(VmConfig { lockdown: false, fuel_budget, ..VmConfig::default() }).unwrap();
    let mut reference = create(u64::MAX);
    reference.run_module(bytes.clone()).unwrap();
    let cost = reference.fuel_spent();
    assert!(cost > 7);
    for stress in [false, true] {
        for grant in [1, 2, 5, 7, cost - 1, cost, cost + 1, u64::MAX] {
            let mut vm = create(grant);
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let mut result = vm.run_module_stepped(bytes.clone()).unwrap();
            let mut paused = 0;
            while matches!(result, RunOutcome::OutOfFuel) {
                paused += 1;
                assert!(paused <= cost, "grant {grant}");
                result = vm.resume_with_fuel(grant).unwrap();
            }
            assert!(matches!(result, RunOutcome::Completed(_)));
            assert_eq!(vm.fuel_spent(), cost, "grant {grant}");
            assert_eq!(vm.get_global("reads").as_f64(), Some(1.0));
            assert_eq!(vm.get_global("answer").as_f64(), Some(11.0));
        }
    }
    let mut strict = create(5);
    assert!(matches!(strict.run_module(bytes.clone()), Err(VmError::BudgetExceeded)));
    assert!(strict.get_global("answer").is_undefined());
    let mut bounded = create(5);
    bounded.nested_overdraw_cap = 2;
    assert!(matches!(bounded.run_module_stepped(bytes), Err(VmError::BudgetExceeded)));
    assert_eq!(bounded.get_global("reads").as_f64(), Some(1.0));
    assert!(bounded.get_global("answer").is_undefined());
    cost
}

#[test]
fn skipped_retries_charge_each_failed_attempt() {
    // A run backs off to the unit the next literal needs, or to its minimum before `$`. A split
    // rejects a first arm that starts with a class, a dot or a lookaround of one unit. The steps
    // and captures are those of the engine that tried every position.
    for (source, text, cost, caps) in [
        (r"(\w*)cb", "acbx", 17, &[0, 3, 0, 1][..]),
        (r"a\s*$|a", "a  b", 12, &[0, 1]),
        (r"[ab]x|c", "c", 6, &[0, 1]),
        (r".x|\n", "\n", 6, &[0, 1]),
        (r"(?<=a)b|c", "c", 7, &[0, 1]),
        (r"(?=a)a|(b)", "b", 9, &[0, 1, 0, 1]),
    ] {
        let re = crate::regexp::compile_regexp(source, 0).unwrap();
        for budget in 0..=cost + 1 {
            let mut state = ExecScratch::new(2 * re.num_captures, re.num_progress_slots);
            let mut left = budget;
            let hit = re.exec_ops(&re.ops, RegExpInput::Latin1(text.as_bytes()), 0, false, &mut state, &mut left);
            if budget < cost {
                assert!(matches!(hit, Err(RegExpError::BudgetExceeded)), "{source}");
                assert_eq!(left, 0);
            } else {
                assert!(hit.unwrap(), "{source}");
                assert_eq!(left, budget - cost, "{source}");
                assert_eq!(state.caps, caps, "{source}");
            }
        }
    }
}

// @ref LLP 0003#2 — a charged scan can pause before any replacement is visible.
#[test]
fn stepped_regexp_replacement_keeps_the_original_operands_and_each_effect() {
    use crate::{RunOutcome, Vm, VmConfig, VmError};
    for (source, expected) in [
        (
            r#"
            let calls = 0;
            const re = /~([^]*?)~/g;
            const text = "a~b~ c~~ d~ef~!";
            const s = text.replace(re, (whole, part, start) => {
                calls++;
                if (calls > 3) throw Error("duplicated replacement");
                return start + part;
            });
            globalThis.answer = [s, calls, re.lastIndex].join("/");
        "#,
            "a1b c6 d10ef!/3/0",
        ),
        (
            r#"
            let calls = 0;
            const re = /~([^]*?)~/gm;
            const text = "中~" + "台🎵".repeat(201) + "~文~é~";
            const s = text.replace(re, (whole, part, start) => {
                calls++;
                return start + ":" + part.length;
            });
            globalThis.answer = [s, calls, re.lastIndex].join("/");
        "#,
            "中1:603文607:1/2/0",
        ),
        (
            r#"
            let reads = 0;
            const obj = { get text() { reads++; return "abc".repeat(1024); } };
            const r = /\r\n?/g;
            r.lastIndex = 9;
            globalThis.answer = [obj.text.replace(r, "!").length, reads, r.lastIndex].join("/");
        "#,
            "3072/1/0",
        ),
        (
            r#"
            let calls = 0, observed = "";
            try {
                const input = "a|x| b|y|";
                input.replace(/\|([^]*?)\|/g, (all, item) => {
                    calls++;
                    if (item === "y") throw "late";
                    observed += item;
                    return item;
                });
            } catch(e) { observed += e; }
            globalThis.answer = [calls, observed].join("/");
        "#,
            "2/xlate",
        ),
        (
            r#"
            const re = /([a-z]+)([0-9]+)/g;
            const text = "one12 two34 three";
            const a = re.exec(text), b = re.exec(text), c = re.exec(text);
            globalThis.answer = [a[1], b[2], c, re.lastIndex].join("/");
        "#,
            "one/34//0",
        ),
        (
            r#"
            const re = /[^\x20-\x7f]/;
            const text = "a".repeat(200);
            let reads = 0;
            const o = { get text() { reads++; return text; } };
            globalThis.answer = [re.test(o.text), reads, re.lastIndex].join("/");
        "#,
            "false/1/0",
        ),
        (
            r#"
            const text = "pqqr12 pqqr34";
            const re = /(pq+r)(\d+)/g;
            let reads = 0;
            const get = { get value() { reads++; return text; } };
            const a = re.test(get.value), i = re.lastIndex;
            const b = re.test(get.value), j = re.lastIndex;
            const c = re.test(get.value);
            globalThis.answer = [a,i,b,j,c,re.lastIndex,reads].join("/");
        "#,
            "true/6/true/13/false/0/3",
        ),
        (
            r#"
            const text = "pqqr12 pqqr34";
            const all = text.match(/(pq+r)(\d+)/g);
            const first = text.match(/(pq+r)(\d+)/);
            const tested = /(pq+r)(\d+)/.test(text);
            globalThis.answer = [all[1],first[2],tested].join("/");
        "#,
            "pqqr34/12/true",
        ),
        (
            r#"
            const text = "pqqr12 pqqr34";
            let calls = 0;
            const input = { get s() { calls++; return text; } };
            const result = input.s.replace(/(pq+r)(\d+)/g, (m, _, digits) => {
                calls++;
                return digits;
            });
            globalThis.answer = [result,calls].join("/");
        "#,
            "12 34/3",
        ),
        (
            r#"
            const re = /([a-z]+)(\d+)/g;
            const text = "red12 blue34";
            let lengths = 0, reads = 0;
            const list = { get length() { ++lengths; return 1; },
                           get 0() { ++reads; return text; } };
            const a = re.exec.apply(re, [text]);
            const b = Reflect.apply(re.exec, re, list);
            const c = re.exec.apply(re, list);
            globalThis.answer = [a[1],b[2],c,re.lastIndex,lengths,reads].join("/");
        "#,
            "red/34//0/2/2",
        ),
        (
            r#"
            let reads = 0, calls = 0;
            const args = { get length() { ++reads; return 2; }, 0: /(\d+)/g,
                           1: () => { ++calls; throw "done"; } };
            try { String.prototype.replace.apply("a12", args) }
            catch (e) { globalThis.answer = [e,reads,calls].join("/"); }
        "#,
            "done/1/1",
        ),
        (
            r#"
            let calls = 0;
            const text = "Ω & x < y";
            const html = text.replace(/[&<>]/g, () => { ++calls; return "."; });
            globalThis.answer = [html,calls].join("/");
        "#,
            "Ω . x . y/2",
        ),
    ] {
        let bytes =
            ibex_compile::compile_source(source, &ibex_compile::CompileOptions::classic_script())
                .unwrap();
        let create = |fuel_budget| {
            Vm::new(VmConfig {
                fuel_budget,
                ..VmConfig::default()
            })
            .unwrap()
        };
        let answer = |vm: &mut Vm| {
            let v = vm.get_global("answer");
            vm.format_value(v)
        };
        let mut reference = create(1_000_000);
        reference.run_module(bytes.clone()).unwrap();
        let cost = reference.fuel_spent();
        assert_eq!(answer(&mut reference), expected);
        assert!(cost > 3);
        let mut strict = create(1);
        assert!(matches!(
            strict.run_module(bytes.clone()),
            Err(VmError::BudgetExceeded)
        ));
        assert!(
            strict.get_global("answer").is_undefined(),
            "hard grant for {expected} produced {} after {} ticks",
            answer(&mut strict),
            strict.fuel_spent()
        );
        for stress in [false, true] {
            for grant in [1, 3, 17, 503, cost - 1, cost, cost + 1, u64::MAX] {
                let mut vm = create(grant);
                vm.heap.gc_stress = stress;
                vm.state.gc_stress = u32::from(stress);
                let mut after = vm.run_module_stepped(bytes.clone()).unwrap();
                let mut pauses = 0;
                while matches!(after, RunOutcome::OutOfFuel) {
                    pauses += 1;
                    assert!(
                        pauses <= cost / grant + 1,
                        "{expected}, grant={grant}, cost={cost}"
                    );
                    after = vm.resume_with_fuel(grant).unwrap();
                }
                assert!(matches!(after, RunOutcome::Completed(_)));
                assert_eq!(answer(&mut vm), expected);
                assert_eq!(
                    vm.fuel_spent(),
                    cost,
                    "{expected}, grant={grant}, stress={stress}"
                );
                assert_eq!(pauses, cost / grant, "{expected}, grant={grant}");
            }
        }
    }
}

// @ref LLP 0003#2 — charge only a committed class hit or miss in C.
#[test]
fn regexp_native_search_and_test_pay_the_same_as_the_matcher() {
    use crate::{Vm, VmConfig};
    for n in [0, 1, 30, 31, 32, 63, 64, 65, 95, 96, 255] {
        let source = format!(
            r#"
            const s = "{}";
            const hit = s + " ", cls = /\s/g, digit = /[0-9]/;
            const one = hit.search(cls);
            const two = cls.test(hit);
            const index = cls.lastIndex;
            const three = cls.test(hit);
            const four = s.search(cls);
            const five = digit.test(hit);
            const six = digit.test(s + "7");
            cls.lastIndex = 9999;
            const seven = cls.test(hit);
            const complex = /^\s*-?([0-9]+)([.][0-9]+)?\s*$/;
            globalThis.answer = [one,two,index,three,cls.lastIndex,four,five,six,
                complex.test("12.034"),complex.test("bad"),seven].join("/");
        "#,
            "x".repeat(n)
        );
        let bytes =
            ibex_compile::compile_source(&source, &ibex_compile::CompileOptions::classic_script())
                .unwrap();
        let run = |fuel_budget| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget,
                ..Default::default()
            })
            .unwrap();
            vm.run_module(bytes.clone()).unwrap();
            let v = vm.get_global("answer");
            (vm.format_value(v), vm.fuel_spent())
        };
        let reference = run(1_000_000);
        assert_eq!(
            reference.0,
            format!("{n}/true/{}/false/0/-1/false/true/true/false/false", n + 1)
        );
        assert_eq!(run(u64::MAX), reference, "length {n}");
    }
}

// @ref LLP 0003#2 — include the first literal lookup, cache hits, and
// match misses that a class or required-byte prefilter can recognize.
#[test]
fn regexp_literal_cache_and_match_misses_preserve_scan_costs() {
    use crate::{RunOutcome, Vm, VmConfig};
    for n in [0, 1, 30, 31, 32, 62, 63, 64, 65, 127, 256] {
        let source = format!(
            r#"
            const s = "x".repeat({n}), hit = s + "z";
            const whole = /^[a-z]+$/, token = /z/g, empty = /^[a-z]*$/;
            let count = 0;
            for (let i = 0; i < 4; i++) {{
                if (/z/.test(hit) && !/z/.test(s)) count++;
                if (/[yz]/.test(hit) && !/[yz]/.test(s)) count++;
                if (/^[a-z]*$/.test(s) && !/^[a-z]+$/.test(s+"1")) count++;
                if (/^\s+$/.test("\u00a0") && !/[0-9]/.test("é")) count++;
                if (s.match(/z/) === null && s.match(/ab(y)?/) === null) count++;
                if (s.match(/^\s+$/) === null && s.match(/(Z|Y)/) === null) count++;
                if (hit.search(whole)===0 && "".search(empty)===0) count++;
                token.lastIndex = {n};
                if (token.test(hit) && token.lastIndex === hit.length && !token.test(hit)) count++;
                if (s.search(token) === -1 && token.lastIndex === 0) count++;
                if (hit.match(/[yz]/)[0] === "z" && hit.match(/z/g)[0] === "z") count++;
            }}
            globalThis.answer = count;
            "#
        );
        let code =
            ibex_compile::compile_source(&source, &ibex_compile::CompileOptions::classic_script())
                .unwrap();
        let run = |grant, stress| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: grant,
                ..Default::default()
            })
            .unwrap();
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let mut status = vm.run_module_stepped(code.clone()).unwrap();
            let mut pauses = 0;
            while matches!(status, RunOutcome::OutOfFuel) {
                pauses += 1;
                assert!(pauses < 100, "grant={grant}, n={n}");
                status = vm.resume_with_fuel(grant).unwrap();
            }
            assert!(matches!(status, RunOutcome::Completed(_)));
            assert_eq!(vm.get_global("answer").as_f64(), Some(40.0), "n={n}");
            vm.fuel_spent()
        };
        let expected = run(1_000_000, false);
        for stress in [false, true] {
            for grant in [503, u64::MAX] {
                assert_eq!(
                    run(grant, stress),
                    expected,
                    "grant={grant}, n={n}, stress={stress}"
                );
            }
        }
    }
}

// @ref LLP 0003#2 — distinguish a saved callee from a fused lookup that
// can already have called a getter before entering the native method.
#[test]
fn stepped_mutable_regexp_calls_keep_the_original_method() {
    use crate::{RunOutcome, Vm, VmConfig, VmError};
    for (source, expected, opcode) in [
        (
            r#"
            let reads = 0, calls = 0;
            const native = String.prototype.replace;
            Object.defineProperty(String.prototype, "replace", {
                get() { ++reads; return native; }, configurable: true
            });
            const text = "aab,abc ,x1 22-33 bcd";
            const changed = text.replace(/^a|c$/gm, x => { calls++; return "z"; });
            const hits = text.match(/^a|c$/gm);
            globalThis.answer = [changed, hits[0], reads, calls].join("/");
            "#,
            "zab,abc ,x1 22-33 bcd/a/1/1",
            "CallThis2",
        ),
        (
            r#"
            let reads = 0, calls = 0;
            const native = String.prototype.replace;
            Object.defineProperty(String.prototype, "replace", {
                get() {
                    ++reads;
                    Object.defineProperty(String.prototype, "replace", {value: native});
                    return native;
                }, configurable: true
            });
            const text = "a first c";
            const re = /^a|c$/gm;
            const callback = x => { ++calls; return x.toUpperCase(); };
            const changed = text.replace(re, callback);
            const hits = text.match(re);
            globalThis.answer = [changed, hits.join("-"), re.lastIndex, reads, calls].join("/");
            "#,
            "A first C/a-c/0/1/2",
            "CallProp2",
        ),
    ] {
        let bytes =
            ibex_compile::compile_source(source, &ibex_compile::CompileOptions::default()).unwrap();
        let disassembly =
            ibex_bc::disassemble_module(&ibex_bc::verify_module_header(&bytes).unwrap());
        assert!(disassembly.contains(opcode), "{disassembly}");
        let create = |fuel_budget| {
            Vm::new(VmConfig {
                lockdown: false,
                fuel_budget,
                ..VmConfig::default()
            })
            .unwrap()
        };
        let mut reference = create(u64::MAX);
        reference.run_module(bytes.clone()).unwrap();
        let cost = reference.fuel_spent();
        let answer = |vm: &mut Vm| {
            let value = vm.get_global("answer");
            vm.format_value(value)
        };
        assert_eq!(answer(&mut reference), expected);
        let mut hard = create(1);
        assert!(matches!(
            hard.run_module(bytes.clone()),
            Err(VmError::BudgetExceeded)
        ));
        assert!(hard.get_global("answer").is_undefined());
        for grant in [1, 3, 7, 25, cost - 1, cost, cost + 1] {
            let mut vm = create(grant);
            let mut status = vm.run_module_stepped(bytes.clone()).unwrap();
            let mut pauses = 0;
            while matches!(status, RunOutcome::OutOfFuel) {
                pauses += 1;
                assert!(pauses <= cost / grant + 1, "grant={grant}");
                status = vm.resume_with_fuel(grant).unwrap();
            }
            assert!(matches!(status, RunOutcome::Completed(_)));
            assert_eq!(answer(&mut vm), expected);
            assert_eq!(vm.fuel_spent(), cost);
            assert_eq!(pauses, cost / grant);
        }
    }
}

// @ref LLP 0003#2 — a possibly observable lookup does not lift the
// host's ceiling on synchronous work.
#[test]
fn mutable_fused_replace_obeys_the_overdraw_cap() {
    use crate::{Vm, VmConfig, VmError};
    let bytes = ibex_compile::compile_source(
        r#"const s = "aab,abc ,x1 22-33 bcd", r = /^a|c$/gm, z = "z";
           globalThis.answer = s.replace(r, z);"#,
        &ibex_compile::CompileOptions::default(),
    )
    .unwrap();
    let disassembly = ibex_bc::disassemble_module(&ibex_bc::verify_module_header(&bytes).unwrap());
    assert!(disassembly.contains("CallProp2"), "{disassembly}");
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        fuel_budget: 3,
        nested_overdraw_cap: 2,
        ..VmConfig::default()
    })
    .unwrap();
    let status = vm.run_module_stepped(bytes);
    assert!(
        matches!(status, Err(VmError::BudgetExceeded)),
        "{status:?} {disassembly}"
    );
    assert!(vm.get_global("answer").is_undefined());
    assert!(vm.resume_with_fuel(128).is_err());
}

#[test]
fn unicode_property_single_class_fast_paths_match_fuel_and_non_ascii_fallback() {
    use crate::{RunOutcome, Vm, VmConfig};
    let source = r#"
        const out = [];
        const p = /\p{P}/u;
        const pg = /\p{P}/gu;
        const z = /\p{Z}/u;
        const na = /\P{ASCII}/u;
        const mix = /[\n\r\p{Z}\p{P}]/u;
        const neg = /[^\p{L}]/u;

        // Pure ASCII hits and misses across test, exec, search, match, replace, and RegExpLitTest.
        out.push(
            p.test("plainASCII123"),
            p.test("hello,world"),
            /\p{P}/u.test("noPunctHere"),
            /\p{P}/u.test("yes-punct"),
            p.exec("plainASCII123") === null,
            p.exec("ab!cd")[0],
            "plainASCII123".search(p),
            "ab:cd".search(p),
            "plainASCII123".match(p) === null,
            "plainASCII123".replace(p, "_"),
            "plainASCII123".replace(pg, "_"),
            "a,b.c".replace(pg, "_"),
            z.test("nospace\t\n"),
            z.test("one space"),
            na.test("pureASCII0123"),
            mix.test("cleanToken42"),
            mix.test("two\nlines"),
            neg.test("onlyLetters"),
            neg.test("letter1"),
        );

        // Global lastIndex progression on ASCII input.
        const g = /\p{P}/gu;
        const idxs = [];
        while (g.test("a,b.c")) idxs.push(g.lastIndex);
        out.push(idxs.join("-"), g.lastIndex);

        // Latin-1 non-ASCII bytes (>= 0x80) must bail out of the ASCII mask to the Unicode matcher.
        out.push(
            p.test("caf\u00e9"),
            p.test("hola\u00a1"),
            "caf\u00e9".replace(p, "_"),
            "hola\u00a1".replace(p, "_"),
            z.test("a\u00a0b"),
            na.test("caf\u00e9"),
            neg.test("caf\u00e9"),
            neg.test("caf\u00e9!"),
        );

        // UTF-16 strings must also match identically.
        out.push(
            p.test("hello\u2014world"),
            p.test("\u65e5\u672c\u8a9e"),
            na.test("\u65e5\u672c\u8a9e"),
        );

        globalThis.answer = out.join("|");
    "#;
    let expected = "false|true|false|true|true|!|-1|2|true|plainASCII123|plainASCII123|a_b_c|false|true|false|false|true|false|true|2-4|0|false|true|caf\u{00e9}|hola_|true|true|false|true|true|false|true";
    let bytes =
        ibex_compile::compile_source(source, &ibex_compile::CompileOptions::default()).unwrap();
    let create = |fuel_budget, gc_stress| {
        let mut vm = Vm::new(VmConfig {
            fuel_budget,
            ..VmConfig::default()
        })
        .unwrap();
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm
    };
    let mut reference = create(u64::MAX, false);
    reference.run_module(bytes.clone()).unwrap();
    let cost = reference.fuel_spent();
    let val = reference.get_global("answer");
    assert_eq!(reference.format_value(val), expected);

    // Finite-fuel and GC-stress runs must match both output and exact fuel_spent.
    for stress in [false, true] {
        for grant in [cost, 97, 17, u64::MAX] {
            let mut vm = create(grant, stress);
            let mut status = vm.run_module_stepped(bytes.clone()).unwrap();
            while matches!(status, RunOutcome::OutOfFuel) {
                status = vm.resume_with_fuel(grant).unwrap();
            }
            assert!(matches!(status, RunOutcome::Completed(_)));
            let out = vm.get_global("answer");
            assert_eq!(vm.format_value(out), expected, "stress={stress} grant={grant}");
            assert_eq!(vm.fuel_spent(), cost, "stress={stress} grant={grant}");
        }
    }
}
