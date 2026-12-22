//! @ref LLP 0037.000#94 — the row is atomic only with a complete proof.
use super::*;
use crate::{RunOutcome, Vm, VmConfig};
const TEST: &str = include_str!("walk.js");

fn fixture(src: &str) -> (Vec<u8>, Option<AotEditRow>) {
    let bytes = ibex_compile::compile_source(src, &Default::default()).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let band = (0..view.header.num_functions).find_map(|fn_id| {
        let plan = ibex_bc::edit_distance::find(&view, fn_id)?;
        AotEditRow {
            fn_id,
            pc: plan.pc,
            column: plan.column,
            limit: plan.limit,
            minimum: plan.minimum,
            matrix: plan.matrix,
            previous: plan.previous,
            current: plan.current,
            query: plan.query,
            letter: plan.letter,
            global_ic: plan.global_ic,
            method_ic: plan.method_ic,
            reserved: [0; 2],
        }
        .edit_band(&view)
        .map(|(r, _)| r)
    });
    (bytes, band)
}

#[test]
fn malformed_band_keeps_the_old_binding() {
    for (old, new) in [
        ("key[p]", "query[row]"),
        ("row - limit - 1", "row - limit - 2"),
        ("width - 1", "width - 2"),
        ("best > limit", "best > width"),
        ("matrix[here]", "matrix[above]"),
    ] {
        assert!(fixture(&TEST.replace(old, new)).1.is_none(), "{new}");
    }
    let (bytes, band) = fixture(TEST);
    let row = band.unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.load_module(bytes).unwrap();
    vm.bind_edit_rows(&[row]).unwrap();
    let live = vm.state.aot_edit_rows;
    for changed in [
        AotEditRow {
            pc: row.pc + 1,
            ..row
        },
        AotEditRow {
            reserved: [row.reserved[0] - 1, 3],
            ..row
        },
        AotEditRow {
            global_ic: row.method_ic,
            ..row
        },
        AotEditRow {
            letter: row.query,
            ..row
        },
        AotEditRow {
            minimum: row.column,
            ..row
        },
    ] {
        assert!(vm.bind_edit_rows(&[changed]).is_err());
        assert_eq!(vm.state.aot_edit_rows, live);
    }
}

#[test]
fn edit_band_preserves_bytes_guards_and_exact_grants() {
    let (bytes, plan) = fixture(TEST);
    let row = plan.unwrap();
    let run = |step, stress, enable| {
        let mut vm = Vm::new(VmConfig {
            fuel_budget: step,
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        vm.load_module(bytes.clone()).unwrap();
        if enable {
            vm.bind_edit_rows(&[row]).unwrap();
        }
        vm.heap.gc_stress = stress;
        vm.state.gc_stress = u32::from(stress);
        let mut outcome = vm.run_loaded_module_stepped().unwrap();
        let mut pauses = Vec::new();
        while matches!(outcome, RunOutcome::OutOfFuel) {
            pauses.push(vm.fuel_spent());
            assert!(pauses.len() < 2000);
            outcome = vm.resume_with_fuel(step).unwrap();
        }
        let answer = vm.get_global("answer");
        assert_eq!(
            vm.format_value(answer),
            "3,255,0,1,2,255,3,255,0,1,2,255,3,255,0,1,2,255,3,255,0,1,2,255,4,0:0:0:0:0:0:0:1:1:1:0:1:0:1:2:0:1:1:1:1:0:0:0:0:0:0:0:0:0:0,2,2,2,1,2,0,42,4,2,5"
        );
        (vm.fuel_spent(), pauses)
    };
    for step in [1, 2, 3, 4, 5, 8, 13, 37, u64::MAX] {
        assert_eq!(
            run(step, false, false),
            run(step, false, true),
            "grant {step}"
        );
    }
    assert_eq!(run(u64::MAX, false, false), run(u64::MAX, true, true));
}

// @ref LLP 0037.000#96 — no method, iterator step or charge may be replayed.
const SCAN: &str = include_str!("scan.js");

#[test]
fn scan_needs_the_exact_rejection_backedge() {
    for (old, changed) in [
        ("continue outer;", "break;"),
        ("++row)", "row += 2)"),
        ("key === sentinel", "key !== sentinel"),
        ("row = start", "row = 1"),
    ] {
        let (bytes, plan) = fixture(&SCAN.replace(old, changed));
        let mut band = plan.unwrap();
        assert!(band.is_edit_band() && !band.is_edit_scan(), "{changed}");
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.load_module(bytes).unwrap();
        vm.bind_edit_rows(&[band]).unwrap();
        let live = vm.state.aot_edit_rows;
        band.reserved[1] = 4;
        assert!(vm.bind_edit_rows(&[band]).is_err());
        assert_eq!(vm.state.aot_edit_rows, live);
    }
}

#[test]
fn sibling_scan_preserves_iteration_and_refills() {
    let (bytes, plan) = fixture(SCAN);
    let scan = plan.unwrap();
    assert!(scan.is_edit_scan());
    let mut band = scan;
    band.reserved[1] = 3;
    let run = |step, stress, table: &[AotEditRow]| {
        let mut vm = Vm::new(VmConfig {
            fuel_budget: step,
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        vm.load_module(bytes.clone()).unwrap();
        vm.bind_edit_rows(table).unwrap();
        vm.heap.gc_stress = stress;
        vm.state.gc_stress = u32::from(stress);
        let mut outcome = vm.run_loaded_module_stepped().unwrap();
        let mut pauses = Vec::new();
        while matches!(outcome, RunOutcome::OutOfFuel) {
            pauses.push(vm.fuel_spent());
            assert!(pauses.len() < 3000);
            outcome = vm.resume_with_fuel(step).unwrap();
        }
        let answer = vm.get_global("answer");
        assert_eq!(
            vm.format_value(answer),
            concat!(
                "empty=1,a=2,ab=3,abcd=5,0:1:2:3:4:1:1:8:8:8:2:8:0:8:8:3:8:8:0:8:4:8:8:8:0,",
                "a=2,getter,42,later,getter,close,42,3,empty=1,ab=3,empty=1,a=2,true"
            )
        );
        (vm.fuel_spent(), pauses)
    };
    for step in [1, 2, 3, 4, 5, 6, 8, 13, 19, 127, u64::MAX] {
        let expected = run(step, false, &[]);
        assert_eq!(expected, run(step, false, &[band]), "band grant {step}");
        assert_eq!(expected, run(step, false, &[scan]), "scan grant {step}");
    }
    assert_eq!(run(u64::MAX, false, &[]), run(u64::MAX, true, &[scan]));
}
