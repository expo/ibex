use super::*;
use crate::{RunOutcome, Vm, VmConfig};

const WALK: &str = include_str!("walk.js");

fn fixture(source: &str) -> (Vec<u8>, Option<AotEditRow>) {
    let bytes = ibex_compile::compile_source(source, &Default::default()).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let row = (0..view.header.num_functions)
        .find_map(|id| AotEditRow::map_prefix_candidate(&view, id).map(|(r, _)| r));
    (bytes, row)
}

#[test]
fn reject_changed_path_or_metadata() {
    for (original, changed) in [
        ("++offset", "offset += 2"),
        ("node.get(part)", "node.get(key)"),
        ("key[pos + offset]", "key[offset]"),
        ("pos += offset", "pos += 1"),
        ("const child =", "globalThis.saved = part; const child ="),
    ] {
        assert!(
            fixture(&WALK.replace(original, changed)).1.is_none(),
            "{changed}"
        );
    }
    let (bytes, row) = fixture(WALK);
    let row = row.unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.load_module(bytes).unwrap();
    vm.bind_edit_rows(&[row]).unwrap();
    // @ref LLP 0037.000#117 — pre-chain artifacts keep their single step.
    assert!(row.is_map_chain());
    let legacy = AotEditRow {
        reserved: [row.reserved[0], 2],
        ..row
    };
    vm.bind_edit_rows(&[legacy]).unwrap();
    let saved = vm.state.aot_edit_rows;
    for bad in [
        AotEditRow {
            pc: row.pc + 1,
            ..row
        },
        AotEditRow {
            matrix: row.column,
            ..row
        },
        AotEditRow {
            query: row.method_ic,
            ..row
        },
        AotEditRow {
            reserved: [row.reserved[0] - 1, 2],
            ..row
        },
    ] {
        assert!(vm.bind_edit_rows(&[bad]).is_err());
        assert_eq!(vm.state.aot_edit_rows, saved);
    }
}

#[test]
fn a_different_outer_test_cannot_extend_the_prefix() {
    let (bytes, row) = fixture(&WALK.replace("pos < length", "pos + 1 < length"));
    let row = row.unwrap();
    assert!(row.is_map_prefix() && !row.is_map_chain());
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.load_module(bytes).unwrap();
    vm.bind_edit_rows(&[row]).unwrap();
    let saved = vm.state.aot_edit_rows;
    let mut wrong = row;
    wrong.reserved[1] = 5;
    assert!(vm.bind_edit_rows(&[wrong]).is_err());
    assert_eq!(saved, vm.state.aot_edit_rows);
}

#[test]
fn virtual_keys_preserve_rebinding_cleanup_and_pauses() {
    let input = WALK.replace(
        "let score = 0;",
        r#"
        const middle=new Map(), bottom=new Map();
        leaf.set("a", middle);
        middle.set("b", bottom);
        for(let i=0;i<8;++i) {
            if(walk("prefixab","",root)!==bottom) throw "chain";
            if(walk("prefixax","",root)!==null) throw "late miss";
        }
        const deleted=new Map();
        for (let i=0;i<64;++i) deleted.set("no"+i,leaf);
        deleted.set("a",middle);
        for (let i=0;i<64;++i) deleted.delete("no"+i);
        for (let i=0;i<4;++i) {
            if (walk("ab","",deleted)!==bottom) throw "deleted prefix";
        }
        let events=0;
        Object.defineProperty(middle, "keys", {get(){
            ++events; throw "observe";
        }});
        try { walk("prefixab","",root); } catch(e) {if(e!=="observe")throw e;}
        if(events!==1) throw "replay";
        let score=0;
    "#,
    );
    let (bytes, row) = fixture(&input);
    let row = row.unwrap();
    assert!(row.is_map_chain());
    let run = |step, enable, stress| {
        let mut vm = Vm::new(VmConfig {
            fuel_budget: step,
            lockdown: false,
            ..VmConfig::default()
        })
        .unwrap();
        vm.load_module(bytes.clone()).unwrap();
        if enable {
            vm.bind_edit_rows(&[row]).unwrap();
        }
        vm.heap.gc_stress = stress;
        vm.state.gc_stress = u32::from(stress);
        let mut result = vm.run_loaded_module_stepped().unwrap();
        let mut pauses = Vec::new();
        while matches!(result, RunOutcome::OutOfFuel) {
            pauses.push(vm.fuel_spent());
            assert!(pauses.len() < 2000);
            result = vm.resume_with_fuel(step).unwrap();
        }
        let answer = vm.get_global("answer");
        assert_eq!(vm.format_value(answer), "67");
        #[cfg(feature = "aot-census")]
        if step == u64::MAX || step == 1 {
            let mut log = Vec::new();
            vm.write_aot_census(&mut log).unwrap();
            let log = String::from_utf8(log).unwrap();
            // A first one-byte key consumes no inner backedge. A grant
            // of one can still commit that edge and leave the next to the VM.
            assert_eq!(
                log.contains("IBEX_AOT_MAP_PREFIX"),
                enable && !stress,
                "{log}"
            );
        }
        (vm.fuel_spent(), pauses)
    };
    for step in [1, 2, 3, 7, 8, 9, 10, 11, 29, u64::MAX] {
        assert_eq!(run(step, false, false), run(step, true, false));
    }
    assert_eq!(run(u64::MAX, false, false), run(u64::MAX, true, true));
}
