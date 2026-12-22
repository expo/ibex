//! @ref LLP 0031.017#execution-mode — an entry already inserted or observed cannot be replayed.
use super::{compile_js, run_vm, run_vm_stepped};
use ibex_vm::{Vm, VmConfig, VmError};

#[test]
fn block_charge_never_restarts_the_iterator() {
    for (op, read, key, result) in [
        ("Object.fromEntries(src)", "out.x", "'x'", "1024 1024"),
        ("new Map(src)", "out.get('x')", "'x'", "1024 1024"),
        ("new Set(src)", "out.has(item)", "'x'", "0 true"),
        ("new WeakMap(src)", "out.get(key)", "{}", "1024 1024"),
        ("new WeakSet(src)", "out.has(item)", "'x'", "0 true"),
    ] {
        let script = format!(
            r#"
            let opened = 0, steps = 0, reads = 0;
            const key = {key};
            const item = {{0: key, get 1() {{ return ++reads; }} }};
            const src = {{
                [Symbol.iterator]() {{
                    if (++opened !== 1) throw 'restarted';
                    return this;
                }},
                next() {{ return {{done: ++steps > 1024, value: item}}; }}
            }};
            const out = {op};
            print(opened, steps, reads, {read});
            "#
        );
        let ibc = compile_js(&script);
        let expected = run_vm(&ibc, false, true);
        assert_eq!(expected.0, format!("1 1025 {result}"), "{op}");
        assert!(expected.1 >= 1024);
        for grant in [1, 7, 503, 1500, 8192] {
            assert_eq!(run_vm_stepped(&ibc, grant, true), expected, "{op} {grant}");
        }
        assert_eq!(run_vm(&ibc, true, true), expected, "{op}");
    }
}

#[test]
fn entry_error_closes_the_iterator_once() {
    for (op, setup) in [
        ("Object.fromEntries(src)", ""),
        ("new Map(src)", ""),
        ("new WeakMap(src)", ""),
        ("new Set(src)", "Set.prototype.add = read;"),
        ("new WeakSet(src)", "WeakSet.prototype.add = read;"),
    ] {
        let ibc = compile_js(&format!(
            r#"
            let steps = 0, closes = 0, reads = 0;
            function read() {{
                if (++reads === 1024) throw 'value';
                return reads;
            }}
            {setup}
            const item = {{0: {{}}, get 1() {{ return read(); }} }};
            const src = {{
                [Symbol.iterator]() {{
                    if (steps) throw 'restarted';
                    return this;
                }},
                next() {{ ++steps; return {{value: item, done: false}}; }},
                return() {{ ++closes; return {{}}; }}
            }};
            try {{ {op}; }} catch (e) {{ print(e, steps, reads, closes); }}
            "#
        ));
        let expected = run_vm(&ibc, false, false);
        assert_eq!(expected.0, "value 1024 1024 1");
        assert_eq!(run_vm(&ibc, true, false), expected);
        for grant in [1, 31, 1023, 4096] {
            assert_eq!(run_vm_stepped(&ibc, grant, false), expected, "{op} {grant}");
        }
    }
}

#[test]
fn entry_charge_obeys_hard_and_nested_limits() {
    // A call to fill would have its own block charge before the operation under test.
    let items = "pair,".repeat(1024);
    for op in [
        "Object.fromEntries(src)",
        "new Map(src)",
        "new Set(src)",
        "new WeakMap(src)",
        "new WeakSet(src)",
    ] {
        let ibc = compile_js(&format!("const pair = [{{}},1], src = [{items}]; {op};"));
        assert_eq!(run_vm(&ibc, false, true).1, 1024, "{op}");
        for stepped in [false, true] {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: 31,
                nested_overdraw_cap: 8,
                ..VmConfig::default()
            })
            .unwrap();
            if stepped {
                assert!(matches!(
                    vm.run_module_stepped(ibc.clone()),
                    Err(VmError::BudgetExceeded)
                ));
            } else {
                assert!(matches!(
                    vm.run_module(ibc.clone()),
                    Err(VmError::BudgetExceeded)
                ));
                assert_eq!(vm.fuel_spent(), 31);
            }
            assert!(vm.resume_with_fuel(4096).is_err());
        }
    }
}
