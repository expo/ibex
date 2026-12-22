//! @ref LLP 0037.000#16 — lazy and eager verification must pause at the same guest entry.
use super::{RunOutcome, Value, Vm, VmConfig, VmError};

fn compare(source: &str, answer: f64, reads: f64) -> u64 {
    let code = ibex_compile::compile_source(source, &Default::default()).unwrap();
    let mut total = None;
    for step in [1, 2, 3, 7, u64::MAX] {
        let run = |preverify| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                ..VmConfig::default()
            })
            .unwrap();
            vm.load_module(code.clone()).unwrap();
            if preverify {
                vm.verify_all_modules().unwrap();
            }
            let mut outcome = vm.run_loaded_module_stepped().unwrap();
            let mut stops = Vec::new();
            while matches!(outcome, RunOutcome::OutOfFuel) {
                let stack = crate::stack_trace::format_stack_trace(&vm, "", "", None);
                stops.push((vm.fuel_spent(), stack));
                assert!(stops.len() < 100);
                outcome = vm.resume_with_fuel(step).unwrap();
            }
            assert!(matches!(outcome, RunOutcome::Completed(_)));
            assert_eq!(vm.get_global("answer").as_f64(), Some(answer));
            assert_eq!(vm.get_global("reads").as_f64(), Some(reads));
            (stops, vm.fuel_spent())
        };
        let lazy = run(false);
        assert_eq!(lazy, run(true), "{source}, grant={step}");
        assert_eq!(lazy.1, *total.get_or_insert(lazy.1));
    }
    total.unwrap()
}

#[test]
fn cold_setter_stops_if_root_growth_exhausts_memory() {
    for receiver in ["o", "Object.create(o)"] {
        let src = r#"
            function write(o, a) { o.item = a; }
            const o = { set item(a) { a[0] = 17; } };
            globalThis.result = [0];
            write(RECEIVER, globalThis.result);
        "#
        .replace("RECEIVER", receiver);
        let code = ibex_compile::compile_source(&src, &Default::default()).unwrap();
        for grant in [1, 1000] {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: 1,
                ..Default::default()
            })
            .unwrap();
            let run = vm.run_module_stepped(code.clone()).unwrap();
            assert!(matches!(run, RunOutcome::OutOfFuel));
            assert!(
                crate::stack_trace::format_stack_trace(&vm, "", "", None).contains("at write ")
            );
            // @ref LLP 0037.000#36 — make rooting the receiver the first
            // allocation after the pause. No setter tick or write may follow.
            let result = vm.get_global("result");
            let saved = vm.push_root(result);
            while vm.roots.handles.len() < vm.roots.handles.capacity() {
                vm.push_root(Value::UNDEFINED);
            }
            vm.sync_heap_from_state();
            vm.sync_atom_aux_bytes().unwrap();
            vm.sync_kernel_aux_bytes().unwrap();
            let padding = vm.heap.max_heap_bytes - vm.heap.charged_bytes() - 32;
            vm.heap.charge_aux(padding).unwrap();
            vm.sync_state_from_heap();
            let roots = vm.roots.handles.len();
            let spent = vm.fuel_spent();
            assert!(!vm.memory_exhausted());
            assert!(matches!(
                vm.resume_with_fuel(grant),
                Err(VmError::OutOfMemory)
            ));
            assert!(vm.memory_exhausted());
            assert_eq!(vm.roots.handles.len(), roots);
            assert_eq!(vm.fuel_spent(), spent);
            let arr = vm.root_at(saved).as_ptr().unwrap();
            assert_eq!(crate::array::array_get(&vm, arr, 0).as_f64(), Some(0.0));
        }
    }
}

#[test]
fn setter_entry_is_independent_of_verification_and_cache_capacity() {
    // @ref LLP 0001#8 — the fifth and sixth shapes exceed a four-way PIC.
    for wide in [false, true] {
        let mut source = String::from(
            r#"
            let reads = 0, answer = 0;
            function write(o, v) { o.item = v; }
            function set(v) { ++reads; if (v === 6) throw v; answer += v; }
        "#,
        );
        for i in 1..=6 {
            source.push_str(&format!(
                "const a{i} = {{x{i}: 1}}; Object.defineProperty(a{i}, 'item', {{set}});\n"
            ));
            if i < 6 {
                source.push_str(&format!("write(a{i}, {i});\n"));
            }
        }
        source.push_str(
            r#"
            try { write(a6, 6); } catch (e) { answer += e; }
            globalThis.reads = reads;
            globalThis.answer = answer;
        "#,
        );
        if wide {
            // Reserve the compact string IDs with more frequent references
            // in a function that never executes. "item" occurs seven times.
            source.push_str("function pad(p) {");
            for i in 0..256 {
                source.push_str(&format!("p.k{i} = 0;").repeat(8));
            }
            source.push('}');
        }
        let bytes = ibex_compile::compile_source(&source, &Default::default()).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let write = view.function_code(&view.function_meta(1).unwrap()).unwrap();
        let op = if wide {
            ibex_bc::Opcode::PutById
        } else {
            ibex_bc::Opcode::PutById8
        };
        assert_eq!(write[0], op as u8);
        // Six writes, six setter entries and one transfer into catch.
        assert_eq!(compare(&source, 21.0, 6.0), 13);
    }
}

#[test]
fn preverification_preserves_forwarded_call_fuel() {
    for call in [
        "Reflect.apply(f, obj, args)",
        "f.apply(obj, args)",
        "obj.target(...args)",
    ] {
        let source = r#"
            function target(node) { return node.value + this.offset; }
            const obj = { offset: 4, get target() { ++reads; return target; } };
            let reads = 0;
            function invoke(f, args) { return CALL; }
            let answer = 0;
            for (let i = 0; i < 4; ++i) answer += invoke(target, [{value:i}, 0]);
            globalThis.answer = answer;
            globalThis.reads = reads;
        "#
        .replace("CALL", call);
        compare(
            &source,
            22.0,
            if call.starts_with("obj.target") {
                4.0
            } else {
                0.0
            },
        );
    }
}

#[test]
fn preverification_preserves_flat_map_filter_fuel() {
    let source = r#"
        let reads = 0;
        function visit(x) { ++reads; return x; }
        [1].push(2);
        globalThis.answer = [0, 1, 2, 3].flatMap(visit).filter(x => !!x).length;
        globalThis.reads = reads;
    "#;
    // The push warms the array guard. Both layouts must reach the three filter backedges.
    assert_eq!(compare(source, 3.0, 4.0), 3);
}

#[test]
fn preverification_preserves_bound_call_fuel() {
    for (bind, args) in [
        ("X.bind(obj, 2)", "1"),
        ("X.call.bind(X, obj, 2)", "1"),
        ("X.apply.bind(X, obj)", "[2, 1]"),
    ] {
        let source = r#"
            let reads = 0;
            function X(k, v) { ++reads; return this.offset + k + v; }
            const obj = {offset: 4}, Y = BIND;
            globalThis.answer = Y(ARGS) + Y(ARGS) + Y(ARGS);
            globalThis.reads = reads;
        "#
        .replace("BIND", bind)
        .replace("ARGS", args);
        assert_eq!(compare(&source, 21.0, 3.0), 3);
    }
}

#[test]
fn preverification_preserves_base_constructor_fuel() {
    for body in [
        "",
        "constructor(v) { super(v); }",
        "constructor(v) { super(...[v]); }",
    ] {
        let source = r#"
            let reads = 0;
            class X { constructor(v) { ++reads; this.v = v; } }
            class Y extends X { BODY }
            globalThis.answer = new Y(1).v + new Y(2).v + new Y(3).v;
            globalThis.reads = reads;
        "#
        .replace("BODY", body);
        // Each construction enters the derived class and its base.
        assert_eq!(compare(&source, 6.0, 3.0), 6);
    }
}

// @ref LLP 0031.017 — every 1,024 elements cost the same on each sort path, and a short grant
// must not restart the traversal.
#[test]
fn sorting_charges_the_same_on_every_path() {
    for (compare, reversed) in [
        ("(a, b) => a - b", false),
        ("(a, b) => { ++reads; return b - a; }", true),
        ("() => { ++reads; throw 0; }", false),
    ] {
        for n in [1023, 1024, 2049] {
            let source = format!(
                "let reads = 0; const a = []; for (let i = 0; i < {n}; i++) a.push(i);
                try {{ a.sort({compare}); }} catch {{}}
                globalThis.ok = a[0] === {} && a.length === {n};",
                if reversed { n - 1 } else { 0 }
            );
            let code = ibex_compile::compile_source(&source, &Default::default()).unwrap();
            let mut total = None;
            for budget in [u64::MAX, 1 << 40, 4096, 31] {
                let mut vm = Vm::new(VmConfig { fuel_budget: budget, ..Default::default() }).unwrap();
                let mut outcome = vm.run_module_stepped(code.clone()).unwrap();
                let mut pauses = 0;
                while matches!(outcome, RunOutcome::OutOfFuel) {
                    pauses += 1;
                    assert!(pauses < 10_000, "{compare} {n} {budget}");
                    outcome = vm.resume_with_fuel(budget).unwrap();
                }
                assert_eq!(vm.get_global("ok"), Value::TRUE, "{compare} {n} {budget}");
                let spent = vm.fuel_spent();
                assert_eq!(spent, *total.get_or_insert(spent), "{compare} {n} {budget}");
            }
        }
    }
}
