//! Pass 13 VM, snapshot, shape, RegExp, and InstanceOfCache soundness regression tests (A1–A4).

use ibex_compile::{CompileOptions, compile_source};
use ibex_heap::{CellHeader, DEFAULT_MAX_HEAP_BYTES};
use ibex_vm::snapshot::snapshot_checksum;
use ibex_vm::{Vm, VmConfig, save_snapshot};
use std::sync::{Arc, Mutex};

const HEADER_LEN: usize = 16;

fn run_js_with_cfg(src: &str, cfg: VmConfig) -> String {
    let ibc = compile_source(
        src,
        &CompileOptions {
            is_typescript: false,
            ..Default::default()
        },
    )
    .expect("compile_source failed");
    let mut vm = Vm::new(cfg).unwrap();
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_cb = Arc::clone(&logs);
    vm.print_sink = Some(Box::new(move |line| {
        logs_cb.lock().unwrap().push(line.to_owned());
    }));
    vm.run_module(ibc).expect("run_module failed");
    logs.lock().unwrap().join("\n")
}

#[test]
fn a1_snapshot_rejects_reclaimed_and_shared_mutable_dict_shapes() {
    // Build a VM with:
    //  - `d1`: a live dictionary-mode object (unique mutable SHAPE_FLAG_DICT shape)
    //  - `o2`: a second live regular object with a unique non-dict shape
    //  - a dead dict object that gets reclaimed on major GC -> produces a SHAPE_FLAG_RECLAIMED slot!
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let ibc = compile_source(
        r#"
        function makeDeadDict() {
            const dead = { k1: 1, k2: 2, k3: 3 };
            delete dead.k1;
            return dead.k2;
        }
        makeDeadDict();
        globalThis.d1 = { alpha: 11, beta: 22 };
        delete globalThis.d1.alpha;
        globalThis.o2 = { uniqPass13Prop: 99 };
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    vm.run_module(ibc).unwrap();
    vm.collect_major().unwrap();

    let snap = save_snapshot(&mut vm).expect("save_snapshot");
    // Sanity: clean snapshot restores fine!
    Vm::from_snapshot(&snap, DEFAULT_MAX_HEAP_BYTES).expect("clean snapshot must restore");

    // Re-read `d1` and `o2` AFTER `save_snapshot` (which compacts the heap) so we match exact
    // post-compaction CellHeader bytes written into `snap`.
    let d1_ptr = vm.get_global("d1").as_ptr().unwrap();
    let o2_ptr = vm.get_global("o2").as_ptr().unwrap();
    let d1_shape = unsafe { (*(vm.heap.ptr_to_raw(d1_ptr) as *const CellHeader)).extra };
    let o2_hdr = unsafe { *(vm.heap.ptr_to_raw(o2_ptr) as *const CellHeader) };
    assert_ne!(d1_shape, o2_hdr.extra);

    let reclaimed_shape = (0..vm.shapes.len() as u32)
        .find(|&id| (vm.shapes.get(id).flags & ibex_vm::shape::SHAPE_FLAG_RECLAIMED) != 0)
        .expect("major GC must leave at least one SHAPE_FLAG_RECLAIMED slot");

    let mut o2_hdr_bytes = [0u8; 8];
    o2_hdr_bytes[0..4].copy_from_slice(&o2_hdr.meta.to_le_bytes());
    o2_hdr_bytes[4..8].copy_from_slice(&o2_hdr.extra.to_le_bytes());
    let pos = snap
        .windows(o2_hdr_bytes.len())
        .rposition(|w| w == o2_hdr_bytes)
        .expect("o2 ObjectCell header present in snapshot heap");

    // Case 1: Mutate `o2`'s shape ID to point at `reclaimed_shape` -> MUST be rejected!
    let mut bad_reclaimed = snap.clone();
    bad_reclaimed[pos + 4..pos + 8].copy_from_slice(&reclaimed_shape.to_le_bytes());
    let sum1 = snapshot_checksum(&bad_reclaimed[HEADER_LEN..]);
    bad_reclaimed[8..16].copy_from_slice(&sum1.to_le_bytes());
    assert!(
        Vm::from_snapshot(&bad_reclaimed, DEFAULT_MAX_HEAP_BYTES).is_err(),
        "live Object referencing SHAPE_FLAG_RECLAIMED must be rejected on restore"
    );

    // Case 2: Mutate `o2`'s shape ID to duplicate `d1`'s mutable dict shape -> MUST be rejected!
    let mut bad_dup_dict = snap.clone();
    bad_dup_dict[pos + 4..pos + 8].copy_from_slice(&d1_shape.to_le_bytes());
    let sum2 = snapshot_checksum(&bad_dup_dict[HEADER_LEN..]);
    bad_dup_dict[8..16].copy_from_slice(&sum2.to_le_bytes());
    assert!(
        Vm::from_snapshot(&bad_dup_dict, DEFAULT_MAX_HEAP_BYTES).is_err(),
        "two live Objects sharing one mutable SHAPE_FLAG_DICT shape must be rejected on restore"
    );
}

#[test]
fn a2_object_assign_from_dict_respects_proto_setter_and_internal_atoms() {
    let out = run_js_with_cfg(
        r#"
        // 1. Enumerable own `"__proto__"` on a dict-mode source must invoke Object.prototype.__proto__
        //    setter on `{}` rather than silently creating an own data property without updating [[Prototype]].
        const customProto = { polluted: 123 };
        const dictProto = { a: 1, b: 2 };
        delete dictProto.a;
        Object.defineProperty(dictProto, "__proto__", {
            value: customProto,
            enumerable: true,
            configurable: true,
            writable: true,
        });
        const assignedProto = Object.assign({}, dictProto);
        print("proto_ok=" + (Object.getPrototypeOf(assignedProto) === customProto && assignedProto.polluted === 123));

        // 2. Boxed primitive converted to dict-mode must NOT copy internal [[PrimitiveValue]] slot
        //    onto target via Object.assign({}, boxed)!
        const boxed = new Number(42);
        boxed.x = 1;
        boxed.y = 2;
        delete boxed.x;
        const cloned = Object.assign({}, boxed);
        let unboxedThrew = false;
        try {
            Number.prototype.valueOf.call(cloned);
        } catch (e) {
            unboxedThrew = e instanceof TypeError;
        }
        print("boxed_ok=" + (unboxedThrew && cloned.y === 2));
        "#,
        VmConfig::default(),
    );
    assert_eq!(out, "proto_ok=true\nboxed_ok=true");
}

#[test]
fn a3_instanceof_cache_respects_has_instance_and_prototype_accessors_and_proxies() {
    let out = run_js_with_cfg(
        r#"
        function Foo() {}
        const x = new Foo();
        function check(a, b) { return a instanceof b; }

        // 1. Warm InstanceOfCache on plain Foo, then test Proxy LHS (must invoke getPrototypeOf trap!).
        const w1 = check(x, Foo);
        const w2 = check(x, Foo);
        let proxyTraps = 0;
        const px = new Proxy(x, {
            getPrototypeOf(t) { proxyTraps++; return Reflect.getPrototypeOf(t); },
        });
        const p1 = check(px, Foo);

        // 2. Own Symbol.hasInstance getter returning Function.prototype[Symbol.hasInstance]
        //    must NEVER be bypassed by InstanceOfCache!
        function Bar() {}
        const y = new Bar();
        let hiCalls = 0;
        Object.defineProperty(Bar, Symbol.hasInstance, {
            configurable: true,
            get() {
                hiCalls++;
                return Function.prototype[Symbol.hasInstance];
            },
        });
        const b1 = check(y, Bar);
        const b2 = check(y, Bar);

        // 3. Own prototype getter on an arrow function must NEVER be bypassed by InstanceOfCache!
        const Baz = () => {};
        const bazProto = {};
        const z = Object.create(bazProto);
        let protoCalls = 0;
        Object.defineProperty(Baz, "prototype", {
            configurable: true,
            get() { protoCalls++; return bazProto; },
        });
        const z1 = check(z, Baz);
        const z2 = check(z, Baz);

        // 4. Bound function RHS must still walk target prototype via OrdinaryHasInstance!
        const BoundFoo = Foo.bind(null);
        const bf = check(x, BoundFoo);

        print([w1, w2, p1, proxyTraps, b1, b2, hiCalls, z1, z2, protoCalls, bf].join(","));
        "#,
        VmConfig {
            lockdown: false,
            ..VmConfig::default()
        },
    );
    assert_eq!(out, "true,true,true,1,true,true,2,true,true,2,true");

    // 5. Direct host-level verification: if Function.prototype[Symbol.hasInstance] is replaced with
    //    an accessor returning Function.prototype[Symbol.hasInstance], record_instanceof_cache must
    //    NOT populate instanceof_cache!
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .unwrap();
    let fp = vm.roots.intrinsics.function_proto;
    let a_hi = vm.roots.atoms.intern_symbol(ibex_vm::collections::SYM_HAS_INSTANCE);
    let ibc_setup = compile_source(
        r#"
        globalThis.__hi_calls = 0;
        globalThis.__orig_hi = Function.prototype[Symbol.hasInstance];
        globalThis.__getter = function() {
            globalThis.__hi_calls++;
            return globalThis.__orig_hi;
        };
        globalThis.Q = function Q() {};
        globalThis.q = new Q();
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    vm.run_module(ibc_setup).unwrap();
    let getter = vm.get_global("__getter");
    let pair = ibex_vm::descriptor::alloc_accessor_pair(&mut vm, getter, ibex_value::Value::UNDEFINED)
        .unwrap();
    ibex_vm::object::put_own_prop_with_attrs(
        &mut vm,
        fp,
        a_hi,
        pair,
        ibex_vm::shape::PROP_ACCESSOR | ibex_vm::shape::PROP_CONFIGURABLE,
    )
    .unwrap();
    vm.shapes.bump_proto_epoch();
    let ibc_run = compile_source(
        r#"
        function testQ(a, b) { return a instanceof b; }
        const r1 = testQ(globalThis.q, globalThis.Q);
        const r2 = testQ(globalThis.q, globalThis.Q);
        const r3 = testQ(globalThis.q, globalThis.Q);
        if (!r1 || !r2 || !r3 || globalThis.__hi_calls !== 3) {
            throw new Error("accessor bypassed: calls=" + globalThis.__hi_calls);
        }
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    vm.run_module(ibc_run).expect("Function.prototype[Symbol.hasInstance] accessor must not be cached");
}

/// @ref LLP 0004#inline-direct-instanceof-probe-2026-12-14 — deep chains and classes that
/// share a shape use the cache, and still see each later change to the chain.
#[test]
fn cached_instanceof_follows_changes_anywhere_in_a_deep_class_chain() {
    let out = run_js_with_cfg(
        r#"
        const make = () => {
            class A {} class B extends A {} class C extends B {}
            class D extends C {} class E extends D {} class F extends E {}
            return { A, B, C, D, E, F };
        };
        const out = [];
        const count = (v, C) => { let n = 0; for (let i = 0; i < 4; i++) n += v instanceof C; return n; };
        {
            const { A, B, C, D, E, F } = make(), all = [A, B, C, D, E, F], made = all.map(K => new K);
            // The classes share a shape. Alternate them, so entries keep replacing each other.
            let rows = "";
            for (let i = 0; i < 3; i++) rows = made.map(v => all.map(K => +(v instanceof K)).join("")).join();
            out.push(rows);
            Object.defineProperty(C, Symbol.hasInstance, { value: () => true, configurable: true });
            out.push(count(made[0], F), count(1, F), count(made[0], B));
            delete C[Symbol.hasInstance];
            out.push(count(made[0], F), count(1, F), count(made[5], F));
        }
        {
            const { B, D, F } = make(), f = new F;
            out.push(count(f, F));
            Object.setPrototypeOf(D, { __proto__: Function.prototype, [Symbol.hasInstance]() { return false; } });
            out.push(count(f, F));
            Object.setPrototypeOf(D, null);
            out.push(count(f, F));
            Object.setPrototypeOf(D, B);
            out.push(count(f, F));
        }
        {
            const { E, F } = make(), f = new F;
            out.push(count(f, F));
            let reads = 0;
            Object.defineProperty(E, Symbol.hasInstance, { get() { reads++; }, configurable: true });
            out.push(count(f, F), count({}, F), reads);
        }
        {
            const { F } = make();
            function G() {}
            Object.setPrototypeOf(G, F);
            const g = new G;
            out.push(count(g, G));
            G.prototype = {};
            out.push(count(g, G));
            G.prototype = 3;
            try { count(g, G); } catch (e) { out.push(e.name); }
            out.push(count(1, G));
        }
        print(out.join(";"));
        "#,
        VmConfig { lockdown: false, ..VmConfig::default() },
    );
    assert_eq!(
        out,
        "100000,110000,111000,111100,111110,111111;4;4;0;0;0;4;4;0;4;4;4;4;0;8;4;0;TypeError;0"
    );
}

#[test]
fn regexp_split_observes_species_after_warmup_and_converts_numeric_limits() {
    let out = run_js_with_cfg(
        r#"
        function split() { return "a b".split(/\s+/).join("|"); }
        split();
        let hits = 0;
        Object.defineProperty(RegExp, Symbol.species, {
            configurable: true, get() { hits++; return RegExp; }
        });
        print([split(), split(), hits].join(";"));
        "#,
        VmConfig { lockdown: false, ..VmConfig::default() },
    );
    assert_eq!(out, "a|b;a|b;2");
    let out = run_js_with_cfg(
        r#"
        const re = /(b)/;
        print(["abc".split(re, -1), "abc".split(re, 4294967297), "abc".split(/b/y)].map(x => x.join("|")).join(";"));
        "#,
        VmConfig::default(),
    );
    assert_eq!(out, "a|b|c;a;a|c");
}

#[test]
fn a4_regexp_split_respects_deleted_species_and_reparented_regexp_ctor() {
    let out = run_js_with_cfg(
        r#"
        let speciesCalls = 0;
        class CustomRE extends RegExp {
            constructor(source, flags) {
                super(source, flags);
                speciesCalls++;
            }
        }
        // Delete own RegExp[Symbol.species] and inherit Symbol.species from custom prototype!
        delete RegExp[Symbol.species];
        const fakeParent = Object.create(Function.prototype);
        Object.defineProperty(fakeParent, Symbol.species, {
            get() { return CustomRE; },
            configurable: true,
        });
        Object.setPrototypeOf(RegExp, fakeParent);
        const parts = "a,b,c".split(/,/);
        print(parts.join("|") + ":" + speciesCalls);
        "#,
        VmConfig {
            lockdown: false,
            ..VmConfig::default()
        },
    );
    assert_eq!(out, "a|b|c:1");
}

#[test]
fn a4_regexp_split_guards_do_not_invoke_getters_or_bypass_overrides() {
    let out = run_js_with_cfg(
        r#"
        const re = /[,;]+/;
        "a,b".split(re);
        const split = RegExp.prototype[Symbol.split];
        RegExp.prototype[Symbol.split] = () => "custom";
        print("a,b".split(re));
        RegExp.prototype[Symbol.split] = split;
        let calls = 0;
        Object.defineProperty(RegExp, Symbol.species, {
            get() { calls++; return RegExp; },
        });
        print("a,b".split(re).join("|"));
        print(calls);
        "#,
        VmConfig {
            lockdown: false,
            ..VmConfig::default()
        },
    );
    assert_eq!(out, "custom\na|b\n1");
}

#[test]
fn dict_global_ic_invalidation_on_delete_and_readonly() {
    let mut src = String::new();
    // Push globalThis past DICT_PROPERTY_THRESHOLD (256) into dictionary shape.
    for i in 0..300 {
        src.push_str(&format!("globalThis.g_{i} = {i};\n"));
    }
    src.push_str(
        r#"
        function readHot() { return g_280; }
        function writeHot(v) { g_280 = v; }
        let acc = 0;
        for (let i = 0; i < 20; i++) {
            writeHot(i);
            acc += readHot();
        }
        Object.defineProperty(globalThis, "g_280", { writable: false, configurable: true });
        let roThrew = 0;
        try { writeHot(999); } catch (e) { roThrew = 1; }
        const afterRo = readHot();
        delete globalThis.g_280;
        let delThrew = 0;
        try { readHot(); } catch (e) { delThrew = 1; }
        print([acc, roThrew, afterRo, delThrew].join("|"));
        "#,
    );
    let out = run_js_with_cfg(
        &src,
        VmConfig {
            lockdown: false,
            ..VmConfig::default()
        },
    );
    assert_eq!(out, "190|1|19|1");
}

#[test]
fn regexp_utf16_required_byte_and_zero_len_replace_parity() {
    let out = run_js_with_cfg(
        r#"
        const sNoMatch = "prefix \u2030 suffix with no backslash";
        const sMatch = "prefix \u2030 \"\\/Date(12345)\\/\" suffix";
        const re = /(^|[^\\])\"\\\/Date\((-?[0-9]+)\)\\\/\"/g;
        const r1 = sNoMatch.replace(re, "");
        const r2 = sMatch.replace(re, "$1[$2]");
        const e1 = re.exec(sNoMatch);
        re.lastIndex = 0;
        const e2 = re.exec(sMatch);
        // Zero-length empty replacement returns identical string and resets lastIndex.
        const trimRe = /^\s*|\s*$/g;
        trimRe.lastIndex = 5;
        const t1 = "clean".replace(trimRe, "");
        const liAfter = trimRe.lastIndex;
        const t2 = "  padded  ".replace(trimRe, "");
        // 0-arg new Array() / Array() fast path
        const a0 = new Array();
        a0.push(1, 2, 3);
        const a1 = Array();
        a1[0] = 42;
        print([
            r1 === sNoMatch,
            r2,
            e1 === null,
            e2 ? e2[2] : "none",
            t1,
            liAfter,
            t2,
            a0.join(","),
            a1.length + ":" + a1[0],
        ].join("|"));
        "#,
        VmConfig::default(),
    );
    assert_eq!(out, "true|prefix \u{2030} [12345] suffix|true|12345|clean|0|padded|1,2,3|1:42");
}

#[test]
fn deep_prototype_chains_beyond_64_preserve_setters_readonly_reflect_and_proxy_unwrapping() {
    let out = run_js_with_cfg(
        r#"
        const results = [];
        for (const make of [() => new Map(), () => new Set(), () => [], () => function () {}]) {
            let hit = 0;
            let o = { set x(v) { hit += v; } };
            for (let i = 0; i < 70; i++) o = Object.setPrototypeOf(make(), o);
            o.x = 3;

            let ro = Object.defineProperty({}, "y", { value: 11, writable: false });
            for (let i = 0; i < 70; i++) ro = Object.setPrototypeOf(make(), ro);
            let threw = false;
            try { ro.y = 22; } catch (e) { threw = e instanceof TypeError; }
            const rg = Reflect.get(ro, "y", {});
            const rs = Reflect.set(ro, "y", 33, ro);
            results.push([hit, Object.hasOwn(o, "x"), ro.y, threw, rg, rs].join(","));
        }

        // Deep bound revoked proxy (> 64 hops) in GetFunctionRealm (`new f()`).
        const rev = Proxy.revocable(function () {}, {});
        let boundRev = rev.proxy;
        for (let i = 0; i < 70; i++) boundRev = boundRev.bind();
        rev.revoke();
        let revThrew = false;
        try { new boundRev(); } catch (e) { revThrew = e instanceof TypeError; }

        // Deep nested proxy (> 64 hops) in `Array.isArray` and `typeof` / `is_callable`.
        let arrProxy = [];
        let fnProxy = function () { return 9; };
        for (let i = 0; i < 70; i++) {
            arrProxy = new Proxy(arrProxy, {});
            fnProxy = new Proxy(fnProxy, {});
        }
        const isArr = Array.isArray(arrProxy);
        const fnCall = fnProxy();

        // Deep bound constructor (> 64 hops) in `instanceof`.
        function Base() {}
        const inst = new Base();
        let boundBase = Base;
        for (let i = 0; i < 70; i++) boundBase = boundBase.bind();
        const isInst = inst instanceof boundBase;

        print(results.join("|") + "|" + [revThrew, isArr, fnCall, isInst].join(","));
        "#,
        VmConfig {
            lockdown: false,
            ..VmConfig::default()
        },
    );
    assert_eq!(
        out,
        "3,false,11,true,11,false|3,false,11,true,11,false|3,false,11,true,11,false|3,false,11,true,11,false|true,true,9,true"
    );
}

#[test]
fn custom_promise_capability_throw_routes_to_failure_handler_without_looping() {
    let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_cb = Arc::clone(&logs);
    vm.print_sink = Some(Box::new(move |line| {
        logs_cb.lock().unwrap().push(line.to_owned());
    }));

    let setup_bc = compile_source(
        r#"
        globalThis.__onFail = (e) => {
            print("caught:" + e.message);
            if (e.message === "fatal") throw e;
        };
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    vm.run_module(setup_bc).unwrap();
    let handler = vm.get_global("__onFail");
    ibex_vm::promise::set_failure_handler(&mut vm, handler).unwrap();

    let cap_bc = compile_source(
        r#"
        const as = (p, C) => { p.constructor = { [Symbol.species]: C }; return p; };
        const C = class {
            constructor(ex) {
                ex(
                    () => { throw new Error("resolve"); },
                    () => { throw new Error("reject"); }
                );
            }
        };
        const BoundC = class {
            constructor(ex) {
                const fn = () => { throw new Error("bound"); };
                ex(fn.bind(null), () => {});
            }
        };
        as(Promise.resolve(1), C).then(x => x);
        as(Promise.reject(1), C).then(x => x);
        as(Promise.resolve(1), BoundC).then(x => x);
        Promise.resolve().then(() => print("after"));
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    vm.run_module(cap_bc).unwrap();
    assert_eq!(
        logs.lock().unwrap().join(","),
        "caught:resolve,caught:reject,caught:bound,after"
    );

    // When the failure handler itself re-throws, the drain stops instead of recursing.
    let fatal_bc = compile_source(
        r#"
        const as = (p, C) => { p.constructor = { [Symbol.species]: C }; return p; };
        const FatalC = class {
            constructor(ex) { ex(() => { throw new Error("fatal"); }, () => {}); }
        };
        as(Promise.resolve(1), FatalC).then(x => x);
        "#,
        &CompileOptions::default(),
    )
    .unwrap();
    let err = vm.run_module(fatal_bc).unwrap_err();
    assert!(matches!(err, ibex_vm::VmError::Thrown(_)), "got: {err}");
    let report = vm.inspect_pending_exception();
    assert_eq!(
        report.message.as_deref(),
        Some("fatal"),
        "expected fatal throw from failure handler, got: {report:?}"
    );
}
