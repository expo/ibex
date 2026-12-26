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

// Each of these consumes the iterator inside one native call. Restarting it
// under a short grant would silently drop the items already taken.
#[test]
fn consumed_iterators_keep_every_item() {
    let ibc = compile_js(
        r#"
        const text = "abc".repeat(121);
        const all = () => text.matchAll(/b/g);
        function* index() { for (const m of all()) yield m.index; }
        class A { constructor(...a) { this.n = a.length; } }
        const pushed = [];
        pushed.push(...all());
        const [, ...rest] = all();
        print([...all()].length, [...index()].length, ((...a) => a.length)(...all()),
            new A(...all()).n, pushed.length, rest.length,
            Uint16Array.from(index()).length, new Uint16Array(index()).length,
            index().map(x => x).toArray().length, index().reduce(n => n + 1, 0),
            index().drop(7).toArray().length);
        "#,
    );
    let expected = run_vm(&ibc, false, true);
    assert_eq!(expected.0, "121 121 121 121 121 120 121 121 121 121 114");
    assert_eq!(run_vm(&ibc, true, true), expected);
    for grant in [1, 7, 20, 100, 503, 4096] {
        assert_eq!(run_vm_stepped(&ibc, grant, true), expected, "{grant}");
    }
}

// A matcher that backtracks can use up a grant inside the iterator's own next.
#[test]
fn a_paused_matcher_does_not_restart_its_consumer() {
    let ibc = compile_js(
        r#"
        const slow = () => "abc".repeat(121).matchAll(/b+(c)?/g);
        const [...rest] = slow();
        print([...slow()].length, Array.from(slow()).length, new Set(slow()).size, rest.length,
            slow().toArray().length, Array.from(slow(), m => m[1]).join("").length);
        "#,
    );
    let expected = run_vm(&ibc, false, true);
    assert_eq!(expected.0, "121 121 121 121 121 121");
    for grant in [7, 20, 100, 503] {
        assert_eq!(run_vm_stepped(&ibc, grant, true), expected, "{grant}");
    }
}

#[test]
fn block_charges_keep_every_effect() {
    let ibc = compile_js(
        r#"
        let calls = 0;
        function* count() { for (let i = 0; i < 1500; i++) yield i; }
        const rows = Array.from(count(), i => [i]);
        const like = { size: 1500, has() { return true; }, keys() { calls++; return count(); } };
        print(new Set([1]).union(like).size, new Set([1, 5]).symmetricDifference(like).size, calls);
        print(rows.flatMap(r => { calls++; return r; }).length, calls);
        const [, ...rest] = count();
        print([...count()].length, rest.length);
        const re = /b/g;
        Object.defineProperty(re, "exec", {
            value(s) { calls++; return RegExp.prototype.exec.call(this, s); }
        });
        print("abc".repeat(1500).match(re).length, calls);
        Promise.all(count()).then(a => print("all", a.length, a[0]));
        Promise.allSettled(count()).then(a => print("settled", a.length, a[0].value));
        Promise.any(count()).then(v => print("any", v));
        Promise.race(count()).then(v => print("race", v));
        "#,
    );
    let expected = run_vm(&ibc, false, true);
    assert!(
        expected.0.starts_with("1500 1498 2\n1500 1502\n1500 1499\n1500 3003\n"),
        "{}",
        expected.0
    );
    for line in ["all 1500 0", "settled 1500 0", "any 0", "race 0"] {
        assert!(expected.0.lines().any(|l| l == line), "{line}: {}", expected.0);
    }
    for grant in [7, 503, 1500] {
        assert_eq!(run_vm_stepped(&ibc, grant, true), expected, "{grant}");
    }
}

#[test]
fn large_iterators_are_not_truncated() {
    let ibc = compile_js(
        r#"
        function* count(n) { for (let i = 0; i < n; i++) yield i; }
        const n = 1000100;
        print([...count(n)].length, new Float64Array(count(n)).length, Math.max(...count(20)));
        "#,
    );
    let mut vm = Vm::new(VmConfig { max_heap_bytes: 256 << 20, ..VmConfig::default() }).unwrap();
    // A million collections would take hours, whatever IBEX_GC_STRESS says.
    (vm.heap.gc_stress, vm.state.gc_stress) = (false, 0);
    let out = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let sink = out.clone();
    vm.print_sink = Some(Box::new(move |s| sink.lock().unwrap().push_str(s)));
    vm.run_module(ibc).unwrap();
    assert_eq!(*out.lock().unwrap(), "1000100 1000100 19");

    let endless = compile_js("function* f() { for (;;) yield 1; } [...f()];");
    let mut vm = Vm::new(VmConfig { max_heap_bytes: 4 << 20, ..VmConfig::default() }).unwrap();
    (vm.heap.gc_stress, vm.state.gc_stress) = (false, 0);
    assert!(matches!(vm.run_module(endless), Err(VmError::OutOfMemory)));
}

#[test]
fn collection_subclasses_add_their_own_entries() {
    let ibc = compile_js(
        r#"
        const log = [];
        let closed = 0;
        const seen = [{}, {}];
        const pairs = seen.map((k, i) => [k, i]);
        class M extends Map { set(k, v) { log.push("M" + v); return super.set(k, v + 1); } }
        class S extends Set { constructor(x) { super(x); } add(v) { log.push("S"); return super.add([v]); } }
        class WM extends WeakMap { set(k, v) { log.push("WM"); return super.set(k, v + 5); } }
        class WS extends WeakSet { add(v) { log.push("WS"); return super.add(v); } }
        class Deep extends M {}
        class Bad extends Set { add() { throw "add"; } }
        class Plain extends Map {}
        const src = { [Symbol.iterator]() { return this; },
            next() { return { value: 1, done: false }; }, return() { closed++; return {}; } };
        const m = new M(pairs), d = new Deep(pairs), r = Reflect.construct(Map, [pairs], M);
        print(m.get(seen[1]), m instanceof M, m.size, d.get(seen[0]), d instanceof Deep, r.get(seen[1]), r instanceof M);
        print([...new S(["a"])][0][0], new WM(pairs).get(seen[1]), new WS(seen).has(seen[0]));
        try { new Bad(src); } catch (e) { print(e, closed); }
        try { Reflect.construct(Set, [src], Bad); } catch (e) { print(e, closed); }
        try { new M(5); } catch (e) { print(e.name); }
        print(new M().size, new M(null).size, Reflect.construct(Map, [], M).size, new Plain(pairs).get(seen[1]));
        print(log.join());
        "#,
    );
    let expected = run_vm(&ibc, false, true);
    assert_eq!(
        expected.0,
        "2 true 2 1 true 2 true\na 6 true\nadd 1\nadd 2\nTypeError\n0 0 0 1\nM0,M1,M0,M1,M0,M1,S,WM,WM,WS,WS"
    );
    assert_eq!(run_vm(&ibc, true, true), expected);
    for grant in [1, 7, 503] {
        assert_eq!(run_vm_stepped(&ibc, grant, true), expected, "{grant}");
    }
}

// @ref LLP 0031.017#deleted-entries — one charge per complete block.
// Deletion leaves a hole. No iterator has advanced when the first charge fails.
#[test]
fn deleted_entries_charge_before_yield_and_exhaustion() {
    for n in [63, 64, 65, 127, 128, 129] {
        let src = format!(
            r#"
            const m = new Map(), s = new Set();
            for (let i = 0; i < {n}; ++i) {{ m.set(i,i); s.add(i); }}
            m.set('K', 'V');
            const keys = m.keys(), vals = m.values(), pairs = m.entries();
            const end = s.values(), again = s.entries();
            for (let i = 0; i < {n}; ++i) {{ m.delete(i); s.delete(i); }}
            let k;
            for (const item of keys) {{ k = item; break; }}
            const v = vals.next(), p = pairs.next();
            print(k, v.value, p.value[0], p.value[1], keys.next().done,
                  end.next().done, again.next().done);
            "#
        );
        let bytes = compile_js(&src);
        let expected = ("K V K V true true true".to_owned(), 2 * (n - 1) + 20 * (n / 64));
        assert_eq!(run_vm(&bytes, false, false), expected, "ordinary {n}");
        assert_eq!(run_vm(&bytes, true, false), expected, "stress {n}");
        for grant in [1, 2, 3, 4, 7, 64, 127] {
            assert_eq!(
                run_vm_stepped(&bytes, grant, false),
                expected,
                "deleted {n} grant {grant}"
            );
        }
    }
}

#[test]
fn deleted_entries_after_getter_and_hard_stop() {
    let src = r#"
        const s = new Set();
        for (let i = 0; i < 129; ++i) s.add(i);
        const iter = s.values(), next = iter.next;
        for (let i = 0; i < 128; ++i) s.delete(i);
        let reads = 0;
        Object.defineProperty(iter, "next", {
            get() { if (++reads > 1) throw 12; return next; }
        });
        const value = iter.next().value;
        print(value, reads, next.call(iter).done);
    "#;
    let bytes = compile_js(src);
    let expected = run_vm(&bytes, false, false);
    assert_eq!(expected.0, "128 1 true");
    for grant in [1, 3, 5, 9] {
        assert_eq!(run_vm_stepped(&bytes, grant, false), expected);
    }
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        fuel_budget: expected.1 - 1,
        ..VmConfig::default()
    })
    .unwrap();
    assert!(matches!(vm.run_module(bytes), Err(VmError::BudgetExceeded)));
    assert_eq!(vm.fuel_spent(), expected.1 - 1);
    assert!(vm.resume_with_fuel(8).is_err());
}

// @ref LLP 0031.017#execution-mode — each complete block belongs to the same lookup.
#[test]
fn prototype_walk_repays_each_block_once() {
    let simple = compile_js(
        "let o = {v:42}; for (let i = 0; i < 70; i++) o = Object.create(o); print(o.v);",
    );
    let own = compile_js(
        "let o = {}; for (let i = 0; i < 70; i++) o = Object.create(o); o.v = 42; print(o.v);",
    );
    let expected = run_vm(&simple, false, true);
    assert_eq!(expected.0, "42");
    assert_eq!(expected.1, run_vm(&own, false, true).1 + 64);
    for grant in [1, 63, 64, 65, 127, 128, 129, 135] {
        assert_eq!(run_vm_stepped(&simple, grant, true), expected, "{grant}");
    }
    let ibc = compile_js(
        r#"
        let hits = 0, calls = 0;
        let o = {
            get f() { hits++; return function () { calls++; return this.x; }; },
            get bad() { hits++; throw "caught"; }
        };
        for (let i = 0; i < 135; i++) o = Object.create(o);
        o.x = 9;
        const answer = o.f();
        try { print(o.bad); } catch (e) { print(e, answer, hits, calls, o.absent); }
        "#,
    );
    let truth = run_vm(&ibc, false, true);
    assert_eq!(truth.0, "caught 9 2 1 undefined");
    assert_eq!(run_vm(&ibc, true, true), truth);
    for grant in [1, 7, 63, 64, 127, 128, 129, 503] {
        assert_eq!(run_vm_stepped(&ibc, grant, true), truth, "{grant}");
    }
    // Inherited setter store and Reflect.get/Reflect.set with a separate receiver
    // must also repay each 64-hop block once instead of stalling on short grants.
    let deep_writes = compile_js(
        r#"
        let setHits = 0, got = 0;
        const base = {
            get g() { return this.tag; },
            set s(v) { setHits += v + this.tag; },
        };
        let p = base;
        for (let i = 0; i < 70; i++) p = Object.create(p);
        const m = new Map();
        Object.setPrototypeOf(m, p);
        m.tag = 5;
        m.s = 10;
        const recv = { tag: 7 };
        got = Reflect.get(p, "g", recv);
        const ok = Reflect.set(p, "s", 20, recv);
        print(setHits, got, ok);
        "#,
    );
    let write_truth = run_vm(&deep_writes, false, true);
    assert_eq!(write_truth.0, "42 7 true");
    for grant in [1, 7, 63, 64, 65, 127, 128, 129] {
        assert_eq!(run_vm_stepped(&deep_writes, grant, true), write_truth, "write {grant}");
    }
}

#[test]
fn prototype_walk_respects_hard_limit_and_overdraw_cap() {
    let ibc = compile_js(
        r#"
        let o = {get v() { print("getter"); }};
        for (let i = 0; i < 70; i++) o = Object.create(o);
        try { o.v; } catch (e) { print("caught"); }
        print("done");
        "#,
    );
    for stepped in [false, true] {
        let mut vm = Vm::new(VmConfig {
            fuel_budget: 80,
            nested_overdraw_cap: if stepped { 8 } else { 65536 },
            ..VmConfig::default()
        })
        .unwrap();
        vm.print_sink = Some(Box::new(|s| panic!("ran past the refused charge: {s}")));
        let result = if stepped {
            vm.run_module_stepped(ibc.clone()).map(|_| ())
        } else {
            vm.run_module(ibc.clone()).map(|_| ())
        };
        assert!(matches!(result, Err(VmError::BudgetExceeded)));
        assert_eq!(vm.fuel_spent(), 80);
        assert!(vm.resume_with_fuel(4096).is_err());
    }
}

// Each script changes what `Array.from` may read directly. The answers are Node's.
// @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch
#[test]
fn array_from_notices_changes_during_the_call() {
    let ibc = compile_js(
        r#"
        const steps = Object.getPrototypeOf([].values()), next = steps.next;
        const show = f => { try { return [f()].flat().map(String).join(); } catch (e) { return e.name ?? e; } };
        const like = (add) => { const o = {length: 3}; return Array.from(o, (v, i) => { if (i === 0) add(o); return v; }); };
        print(show(() => like(() => {})), show(() => like(o => { o[2] = "own"; })),
              show(() => like(o => Object.setPrototypeOf(o, {1: "swapped"}))),
              show(() => like(() => { Object.prototype[1] = "late"; })),
              show(() => Array.from({length: 2})), show(() => Array.from({length: 2, 0: "a"})));
        delete Object.prototype[1];
        print(show(() => Array.from({length: 2})), show(() => Object.keys(Array.from({length: 2}))),
              show(() => Array.from(Object.assign(Object.create({1: "b"}), {length: 2}))));
        const boxed = new String("ab");
        boxed[Symbol.iterator] = undefined;
        print(show(() => Array.from(boxed)), show(() => Array.from(boxed, c => c + c)));
        const grown = [1, 2], cut = [1, 2, 3], live = new Set([1, 2]);
        print(show(() => Array.from(grown, x => { if (x < 3) grown.push(x + 2); return x; })),
              show(() => Array.from(cut, x => { cut.length = 2; return x; })),
              show(() => Array.from(live, x => { live.delete(x); if (x < 3) live.add(x + 2); return x; })),
              show(() => Array.from([1, , 3], x => x)), show(() => Array.from("a😀", (c, i) => c + i)));
        let count = 0;
        steps.return = () => { ++count; return {}; };
        print(show(() => Array.from([1, 2], () => { throw "mapper"; })), count);
        delete steps.return;
        print(show(() => Array.from([1, 2, 3], x => { steps.next = () => ({done: true}); return x; })), show(() => Array.from([1], x => x)));
        steps.next = next;
        class Sub extends Array {}
        function Fixed() { return Object.freeze([]); }
        print(Sub.from({length: 2}, (_, i) => i) instanceof Sub, show(() => Sub.from([4, 5])), show(() => Array.from.call(Fixed, [1])),
              show(() => Array.from({length: 2}, function (v, i) { return this.base + i + arguments.length; }, {base: 5})),
              show(() => Array.from({length: 1}, class {})), show(() => Array.from(["1", "2", "3"], parseInt)));
        const self = () => Array.from({length: 1}, self);
        print(show(self), Array.from({length: 3000}, (_, i) => ({i})).reduce((n, o) => n + o.i, 0), Array.from({length: 3000}).length);
        "#,
    );
    let expected = "undefined,undefined,undefined undefined,undefined,own undefined,swapped,undefined undefined,late,undefined undefined,late a,late\n\
                    undefined,undefined 0,1 undefined,b\n\
                    a,b aa,bb\n\
                    1,2,3,4 1,2 1,2,3,4 1,undefined,3 a0,😀1\n\
                    mapper 1\n\
                    1,2,3 \n\
                    true 4,5 TypeError 7,8 TypeError 1,NaN,NaN\n\
                    RangeError 4498500 3000";
    let normal = run_vm(&ibc, false, false);
    assert_eq!(normal.0, expected);
    assert_eq!(run_vm(&ibc, true, false), normal);
    for grant in [1, 7, 503, 8192] {
        assert_eq!(run_vm_stepped(&ibc, grant, false), normal, "{grant}");
    }
}
