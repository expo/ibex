use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn optional_data_reads_recheck_shape_and_prototype_after_cached_misses() {
    let ibc = compile_js(
        r#"
        function field(o) { return o.extra === undefined ? "missing" : o.extra; }
        function truthy(o) { if (o.extra) return 1; return 0; }
        function fn() {}
        function second() {}
        second.label = 5;
        const xs = [{a:1}, {b:2}, {c:3}, {d:4}, {e:5}, {f:6}, {g:7}, {h:8}];
        for (let i=0; i<10; i++) {
            for (const x of xs) { field(x); truthy(x); }
            truthy("a"); truthy(fn); truthy(second);
        }
        print(field(xs[5]), truthy("a"), truthy(fn));
        xs[5].extra = 6;
        fn.extra = true;
        String.prototype.extra = "yes";
        print(field(xs[5]), truthy("a"), truthy(fn));
        let hits = 0;
        Object.defineProperty(Object.prototype, "extra", {
            get() { ++hits; return 11; }, configurable: true
        });
        const pair = [field(xs[6]), truthy(xs[7])];
        delete Object.prototype.extra;
        delete String.prototype.extra;
        print(pair[0], pair[1], hits, field(xs[6]), truthy("a"));
        print(truthy(second));
        Object.setPrototypeOf(second, {extra: "yes"});
        print(truthy(second));
        "#,
    );
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("if (!_hit) _hit = aot_absent_field("));
    let expected = "missing 0 0\n6 1 1\n11 1 3 missing 0\n0\n1";
    assert_selected_fuel_parity(&ibc, &[b"field", b"truthy"], &[(&["--no-lockdown"], expected)]);
}

#[test]
fn young_property_additions_recheck_inherited_setters() {
    let mut source = String::from(r#"
        function record(v, wide) {
            const r = {};
            if (wide) print("#);
    source.push_str(&"v,".repeat(55));
    source.push_str(r#"
            1);
            r.item = v;
            return r;
        }
        for (let i=0; i<10; ++i) record(i, false);
        const a = record({n:5}, false);
        let hits = 0;
        Object.defineProperty(Object.prototype, "item", {
            set(v) { hits += v.n; }, configurable: true
        });
        const b = record({n:7}, false);
        delete Object.prototype.item;
        print(a.item.n, b.item, hits, record("ok", false).item);
    "#);
    let ibc = compile_js(&source);
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains("!aot_young_add(vm,"));
    assert_selected_fuel_parity(&ibc, &[b"record"], &[(&["--no-lockdown"], "5 undefined 7 ok")]);
}

#[test]
fn captured_array_predicate_preserves_proxies_and_user_calls() {
    let ibc = compile_js(r#"
        function choose(predicate) {
            return function isList(x) {
                if (predicate(x)) return "a";
                return "-";
            };
        }
        const test = choose(Array.isArray), custom = choose(x => x === 17);
        const proxy = new Proxy([], {});
        const rev = Proxy.revocable([], {});
        print(test([]), test({}), test(Array.prototype), test(proxy), custom([]), custom(17));
        rev.revoke();
        try { test(rev.proxy); } catch (e) { print(e.name); }
    "#);
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains("== BID_ARRAY_IS_ARRAY &&"));
    assert_selected_fuel_parity(&ibc, &[b"isList"], &[(&[], "a - a a - a\nTypeError")]);
}

#[test]
fn branchy_field_reads_spill_the_live_receiver_across_getters() {
    let mut source = String::new();
    for (name, expr) in [("fields", "o.x + o.y + o.z"), ("sparse", "n + 1")] {
        source.push_str(&format!("function {name}(o,n) {{\n"));
        for i in 0..70 {
            source.push_str(&format!("if (n === {i}) return {expr} + {i};\n"));
        }
        source.push_str("return -1; }\n");
    }
    source.push_str(r#"
        let hits = 0;
        const o = {x: 2, get y() { ++hits; this.z = 8; return 3; }, z: 0};
        print(fields(o, 0), fields(o, 69), fields(o, -1), hits, sparse(o, 10));
        try { fields({x: 1, get y() { throw 7; }}, 34); } catch (e) { print(e); }
    "#);
    let ibc = compile_js(&source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    let report = ibex_aot::analyze_module_report(&ibc).unwrap();
    for (name, promoted) in [("fields", true), ("sparse", false)] {
        let f = report.functions.iter().find(|f| f.name == name).unwrap();
        let signature = format!("_fn_{}_body(VmState", f.fn_id);
        let body = code.split_once(&signature).unwrap().1.split("\n}").next().unwrap();
        assert_eq!(body.contains("uint64_t * const _fr = fp->regs;"), !promoted, "{name}");
    }
    assert_selected_fuel_parity(&ibc, &[b"fields", b"sparse"], &[(&[], "13 82 -1 2 21\n7")]);
}

#[test]
fn fixed_index_replacement_preserves_holes_descriptors_and_negative_zero() {
    let ibc = compile_js(
        r#"
        let captured = null, calls = 0;
        function put(a, x) { a[0] = x; return a[0]; }
        function reset(a) { a[0] = false; captured = 1; return a[0]; }
        function clear() { captured = null; }
        function zero() { captured = -0; }
        let a = [{}], o = {};
        print(put(a, o) === o, reset(a), captured);
        zero(); print(1 / captured, 1 / put(a, -0));
        clear(); print(captured);
        const desc = { get() { return 7; }, set(x) { ++calls; }, configurable: true };
        Object.defineProperty(a, 0, desc);
        print(put(a, o), calls, reset(a), calls);
        let hole = new Array(1);
        Object.defineProperty(Array.prototype, 0, desc);
        let v = put(hole, o);
        delete Array.prototype[0];
        print(v, calls, 0 in hole);
        let frozen = Object.freeze([o]);
        try { reset(frozen); } catch (e) {}
        print(frozen[0] === o);
        "#,
    );
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("!aot_replace_at("));
    let expected = "true false 1\n-Infinity -Infinity\nnull\n7 1 7 2\n7 3 false\ntrue";
    assert_selected_fuel_parity(
        &ibc,
        &[b"put", b"reset", b"clear", b"zero"],
        &[(&["--no-lockdown"], expected)],
    );
}

#[test]
fn apply_methods_keep_the_forwarded_frame_with_finite_grants() {
    let ibc = compile_js(
        r#"
        function leaf(x) { return x + 1; }
        function viaReflect(f, receiver, args) { return Reflect.apply(f, receiver, args); }
        function viaApply(f, receiver, args) { return f.apply(receiver, args); }
        const a = new Proxy(leaf, { apply: viaReflect });
        const b = new Proxy(leaf, { apply: viaApply });
        let sum = 0;
        for (let i = 0; i < 12; ++i) sum += [i].map(a)[0] + [i].map(b)[0];
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"viaReflect", b"viaApply"], &[(&[], "156")]);
}

#[test]
fn spread_method_call_preserves_forwarded_callback_fuel() {
    let ibc = compile_js(
        r#"
        function method(callback, x) { return callback(x) }
        function wrap(receiver, args) { return receiver.call(x => x + 1, ...args) }
        let sum = 0;
        for (let i = 0; i < 7; i++) sum += wrap({call: method}, [i]);
        try { wrap({call() { throw 3 }}, []); } catch (e) { sum += e; }
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"wrap"], &[(&[], "31")]);
}

#[test]
fn bound_method_preserves_receiver_arguments_and_entry_fuel() {
    let ibc = compile_js(
        r#"
        function add(first, second) {
            if (second < 0) throw this.base;
            return this.base + first + second;
        }
        function invoke(box, value) { return box.method(value); }
        const box = { method: add.bind({base: 5}, 3) };
        let sum = 0;
        for (let i = 0; i < 6; i++) sum += invoke(box, i);
        try { invoke(box, -1); } catch (e) { sum += e; }
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"invoke"], &[(&[], "68")]);
}

#[test]
fn named_native_calls_preserve_lookup_coercions_and_fuel() {
    let ibc = compile_js(include_str!("../fixtures/named_native.js"));
    let generated = ibex_aot::emit_c_module(&ibc).unwrap();
    for id in ["BID_STRING_CTOR", "BID_ARRAY_IS_ARRAY", "BID_MATH_MAX", "BID_MATH_MIN", "BID_MATH_SQRT"] {
        assert!(generated.contains(&format!("if (_nbid == {id} &&")));
    }
    assert_selected_fuel_parity(
        &ibc,
        &[b"identityText", b"actualArray", b"maximum", b"longer", b"root", b"shorter"],
        &[
            (&[], "ab|-13|converted|false|false|true|true|true|TypeError|4|Infinity|-5|0|-Infinity|NaN|11|5|ab|5|NaN|-Infinity|7|2|-Infinity"),
            (&["--no-lockdown"], "ab|-13|converted|false|false|true|true|true|TypeError|4|Infinity|-5|0|-Infinity|NaN|11|5|ab|5|NaN|-Infinity|7|2|-Infinity|8|99|60|60|true|false|abab"),
        ],
    );
}

#[test]
fn prototype_method_checks_live_own_fields_holder_and_lookup_order() {
    let source = r#"
        function append(a, produce) { return a.push(produce()); }
        function reTest(re, v) { return re.exec(v) !== null; }
        function lookup(m) { return m.get("x"); }
        function invoke(f, v) { return f.call(v); }
        function one() { return 1; }
        const items = [], re = /a/, m = new Map([["x", 5]]);
        for (let i=0; i<10; ++i) {
            if (append(items, one) !== i + 1 || !reTest(re, "a") ||
                    lookup(m) !== 5 || invoke(one, m) !== 1) throw "warm";
        }
        const saved = Array.prototype.push;
        function replace() { Array.prototype.push = function() { return 92; }; return 5; }
        const first = append(items, replace);
        const second = append(items, one);
        Array.prototype.push = saved;
        print(first, items[10], second);
        let seen = 0;
        Object.defineProperty(items, "push", {get() { ++seen; return () => 99; }});
        re.exec = function() { return null; };
        m.get = function() { return 6; };
        one.call = function() { return 8; };
        print(append(items, one), seen, reTest(re, "a"), lookup(m), invoke(one, m));
        const other = [];
        Object.setPrototypeOf(other, { push() { return 7; } });
        print(append(other, one));
    "#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("if (aot_proto_method("));
    assert!(code.contains("!aot_proto_method("));
    let expected = "11 5 92\n99 1 false 6 8\n7";
    assert_selected_fuel_parity(
        &ibc,
        &[b"append", b"reTest", b"lookup", b"invoke"],
        &[(&["--no-lockdown"], expected)],
    );
}

#[test]
fn native_static_method_observes_replacement_and_argument_order() {
    let source = r#"
        function check(x) { return Array.isArray(x); }
        function names(make) { return Object.keys(make()); }
        function item() { return {x: 4}; }
        for (let i=0; i<10; ++i) {
            if (!check([]) || check({}) || names(item)[0] !== "x") throw "warm";
        }
        const old = Object.keys;
        const first = names(function() { Object.keys = () => ["replaced"]; return {a:1}; });
        const second = names(item);
        Object.keys = old;
        let hits = 0;
        Array.isArray = () => 42;
        print(first[0], second[0], check([]));
        Object.defineProperty(Array, "isArray", {
            get() { ++hits; return function(v) { return this === Array ? v : 0; }; }
        });
        print(check(17), hits);
    "#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("if (aot_native_own("));
    assert!(code.contains("!aot_native_own("));
    assert_selected_fuel_parity(
        &ibc,
        &[b"check", b"names"],
        &[(&["--no-lockdown"], "a replaced 42\n17 1")],
    );
}

// @ref LLP 0001#8 — the very first body is longer than the nested-call allowance.
#[test]
fn cold_construct_enters_the_guest_frame_before_the_first_pause() {
    let ibc = compile_js(
        r#"
        let visits = 0;
        function Item(box, n, mode) {
            if (new.target !== Item) throw "wrong target";
            visits++;
            for (let i = 0; i < n; ++i) box.x = i + 1;
            this.box = box;
            if (mode === 1) return { box: box };
            if (mode === 2) throw box;
        }
        function make(ctor, n, mode) { return new ctor({ x: -1 }, n, mode); }
        const a = make(Item, 67001, 0), b = make(Item, 4, 1);
        let caught;
        try { make(Item, 11, 2); } catch (e) { caught = e.x; }
        print(a.box.x, a instanceof Item, b.box.x, b instanceof Item, visits, caught);
        "#,
    );
    let cases: &[(&[&str], &str)] = &[(&[], "67001 true 4 false 3 11")];
    assert_selected_fuel_parity(&ibc, &[b"make"], cases);
    assert_selected_fuel_parity(&ibc, &[b"make", b"Item"], cases);
}

// @ref LLP 0037.000#231 — the interrupted callback and the next Get
// both unwind to the original forEach, including on an AOT return.
#[test]
fn for_each_resumes_nested_calls_and_throwing_index_reads() {
    let ibc = compile_js(
        r#"
        let visits = 0, total = 0, reads = 0;
        function tick(v) {
            for (let n = 0; n < v; ++n) ++total;
        }
        function visit(v, i, array) {
            ++visits;
            [v].forEach(tick);
            if (i === 0) {
                Object.defineProperty(array, 1, {get() {
                    ++reads;
                    if (v === 2) throw 41;
                    return 3;
                }});
                delete array[2];
                array.push(8);
            }
            if (v === 5) throw 43;
            return {};
        }
        function invoke(n, last) {
            try {
                const result = [n, 99, 4, last].forEach(visit);
                return result === undefined ? 1 : 0;
            } catch (e) { return e; }
        }
        print(invoke(67001, 6), invoke(2, 6), invoke(7, 5), visits, reads, total);
        "#,
    );
    let cases: &[(&[&str], &str)] = &[(&[], "1 41 43 7 3 67027")];
    assert_selected_fuel_parity(&ibc, &[b"invoke"], cases);
    assert_selected_fuel_parity(&ibc, &[b"invoke", b"visit", b"tick"], cases);
}

// @ref LLP 0031.017#execution-mode — compare a mixed callback and an
// empty native table where the block charge follows the first 1,023 maps.
#[test]
fn array_from_preserves_the_mapper_prefix_across_a_grant() {
    let ibc = compile_js(
        r#"
        let reads = 0, calls = 0;
        function map(x, i) {
            if (i !== calls++) throw "replayed mapper";
            return i;
        }
        function make() {
            const a = Array.from({get length() {
                if (++reads !== 1) throw "replayed getter";
                return 1024;
            }}, map);
            print(reads, calls, a.length, a[1023]);
        }
        make();
        "#,
    );
    let cases: &[(&[&str], &str)] = &[(&[], "1 1024 1024 1023")];
    assert_selected_fuel_parity(&ibc, &[b"make", b"map"], cases);
}

#[test]
fn absent_discriminant_checks_live_labels_and_prototypes() {
    let ibc = compile_js(r#"
function visit(fn, x) { return fn(x); }
function main() {
    let target = "a", reads = 0;
    const other = ["b"];
    function match(x) {
        if (x.tag === target) return 1;
        if (x.tag === other[0]) return 2;
    }
    const arr = [];
    for (let i = 0; i < 20; ++i) {
        visit(match, "s");
        visit(match, arr);
    }
    print(visit(match, "s"), visit(match, arr));
    Object.defineProperty(String.prototype, "tag", {
        get() { ++reads; return "a"; }, configurable: true
    });
    Array.prototype.tag = "b";
    print(visit(match, "s"), visit(match, arr), reads);
    delete String.prototype.tag;
    delete Array.prototype.tag;
    reads = 0;
    target = undefined;
    print(visit(match, "s"), visit(match, arr));
    target = "a";
    other[0] = undefined;
    print(visit(match, "s"), visit(match, arr));
    other[0] = "b";
    arr.tag = "b";
    print(visit(match, arr));
    const inherited = [];
    Object.setPrototypeOf(inherited, { tag: "a" });
    print(visit(match, inherited));
    const obj = { get tag() { return ++reads === 1 ? "x" : "b"; } };
    print(visit(match, obj), reads);
    const proxy = new Proxy([], { get() { ++reads; return "a"; } });
    print(visit(match, proxy), reads);
    Object.defineProperty(other, "0", { get() { ++reads; return undefined; }, configurable: true });
    print(visit(match, "s"), visit(match, []), reads);
    Object.defineProperty(other, "0", { get() { throw "stop"; } });
    try { visit(match, []); } catch (e) { print(e); }
}
main();
"#);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(c.matches("/* absent discriminant */").count(), 1);
    let expected = "undefined undefined\n1 2 1\n1 1\n2 2\n2\n1\n2 2\n1 3\n2 2 5\nstop";
    assert_selected_fuel_parity(&ibc, &[b"visit", b"match"], &[(&["--no-lockdown"], expected)]);
}

#[test]
fn absent_discriminant_requires_the_same_field_and_only_unequal_edges() {
    let ibc = compile_js(r#"
        function main() {
            const labels = ["b"];
            function ok(x) { if (x.kind === labels[0]) return 1; }
            function len(x) { if (x.length === labels[0]) return 1; }
            function index(x) { if (x["0"] === labels[0]) return 1; }
            function different(x) {
                if (x.kind === labels[0]) return 1;
                if (x.next === labels[0]) return 2;
            }
            function inverted(x) { if (x.kind !== labels[0]) return 1; }
            function effect(x) { if (x.kind === labels[0]) return 1; print("else"); }
            return [ok, len, index, different, inverted, effect];
        }
        main();
    "#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(code.matches("/* absent discriminant */").count(), 1);
}

// @ref LLP 0031.017#execution-mode — a later source may owe more than
// one grant after the first getter has made an observable change.
#[test]
fn wide_assign_preserves_the_first_source_on_a_short_grant() {
    let fields = (0..96).map(|i| format!("k{i}:{i},")).collect::<String>();
    let ibc = compile_js(
        &r#"
        let calls = 0;
        function copy(wide) {
            const first = {get a() { if (++calls !== 1) throw "replayed"; return 41; }};
            const result = Object.assign({}, first, wide);
            print(calls, result.a, result.k95, {...result}.k90);
        }
        copy({FIELDS});
        "#
        .replace("FIELDS", &fields),
    );
    assert_selected_fuel_parity(&ibc, &[b"copy"], &[(&[], "1 41 95 90")]);
}

// @ref LLP 0003#2 — retaining the unmatched scan cannot replay a
// previous effect or a later successful replacement.
#[test]
fn replacement_scan_preserves_the_next_callback() {
    let ibc = compile_js(
        r#"
        let calls = 0;
        function format(s) {
            ++calls;
            const word = s.replace(/^([+-])?\./, "$10.").replace(/c(\d+)/, "$1");
            return word.replaceAll(/(?=z)z/g, "?").replace(/3/, () => ++calls);
        }
        print(format("123"), format(".3"), format("αβγ"), format("c3z"), calls);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"format"], &[(&[], "122 0.4 αβγ 7? 7")]);
}

// @ref LLP 0031.017#execution-mode — the 1,024th step can follow
// both a constructor entered from compiled code and a guest getter.
#[test]
fn iterable_blocks_preserve_the_inserted_prefix() {
    let ibc = compile_js(
        r#"
        let reads = 0, opens = 0, closes = 0;
        const item = {0: 'x', get 1() {
            if (++reads === 2048) throw 'stop';
            return reads;
        }};
        function source() {
            let n = 0;
            return {
                [Symbol.iterator]() {
                    if (n) throw 'replayed';
                    ++opens;
                    return this;
                },
                next() { return {done: ++n > 1024, value: item}; },
                return() { ++closes; return {}; }
            };
        }
        function collect() {
            const a = Object.fromEntries(source());
            const set = new Set(source());
            try { new Map(source()); }
            catch (error) { print(a.x, set.size, error, reads, opens, closes); }
        }
        collect();
        "#,
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"source", b"collect"],
        &[(&[], "1024 1 stop 2048 3 1")],
    );
}

// @ref LLP 0003#2 — the fused call has already resolved the original
// method. Replaying a lookup after the getter changes the prototype
// would apply the replacement to the wrong callee.
#[test]
fn mutable_regexp_calls_keep_the_resolved_callee() {
    let ibc = compile_js(
        r#"
        let reads = 0, calls = 0;
        const native = String.prototype.replace;
        Object.defineProperty(String.prototype, "replace", {
            get() {
                if (++reads > 1) throw "repeated lookup";
                Object.defineProperty(String.prototype, "replace", {value: () => { throw "wrong method"; }});
                return native;
            },
            configurable: true
        });
        function upper(x) {
            if (++calls > 2) throw "repeated callback";
            return x.toUpperCase();
        }
        function format(text, re, callback) {
            re.lastIndex = 11;
            const result = text.replace(re, callback);
            const matches = text.match(re);
            return [result, matches.join("-"), re.lastIndex, reads, calls].join("/");
        }
        print(format("a first c", /^a|c$/gm, upper));
        "#,
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"format", b"upper"],
        &[(&["--no-lockdown"], "A first C/a-c/0/1/2")],
    );
}

// @ref LLP 0031.017#deleted-entries — publish the witness and cursor
// together, with the cleanup flag armed at an unpaid IterNext.
#[test]
fn deleted_entries_keep_the_first_live_key() {
    let ibc = compile_js(
        r#"
        function first(it) {
            for (let k of it) return k;
        }
        function read() {
            const m = new Map();
            for (let i=0; i<129; ++i) m.set(i,i+1);
            const keys = m.keys(), values = m.values();
            for (let i=0; i<128; ++i) m.delete(i);
            print(first(keys), values.next().value, keys.next().done, first(values));
        }
        read();
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"first", b"read"], &[(&[], "128 129 true undefined")]);
}

// @ref LLP 0024#242-property-access — a cold method site must not reuse another site's paid walk.
#[test]
fn prototype_walk_keeps_the_first_lookup_at_each_site() {
    let ibc = compile_js(
        r#"
        let hits = 0, calls = 0;
        function each(o) { return o.f(3); }
        function fresh(o) { return o.f(4); }
        function visit() {
            for (let i = 0; i < 6; i++) {
                let p = { f(v) { return v; } };
                p["key" + i] = i;
                each(p);
            }
            let o = { f(v) { calls++; return v; }, get boom() { hits++; throw "seen"; } };
            for (let i = 0; i < 135; i++) o = Object.create(o);
            let sum = each(o) + fresh(o);
            try { sum += o.boom; } catch (e) { print(e, sum, hits, calls); }
        }
        visit();
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"each", b"fresh", b"visit"], &[(&[], "seen 7 1 2")]);
}

/// @ref LLP 0024#242-property-access — a full site can use a shared
/// primitive or array lookup. An untouched site still pays for the walk.
#[test]
fn prototype_walk_uses_shared_synthetic_shapes() {
    let ibc = compile_js(
        r#"
        let hits = 0;
        function warm(o) { hits++; return o.x; }
        function repeat(o) { hits++; return o.x; }
        function cold(o) { hits++; return o.x; }
        let root = {x: 42}, chain = root;
        for (let i = 0; i < 135; i++) chain = Object.create(chain);
        Object.setPrototypeOf(String.prototype, chain);
        Object.setPrototypeOf(Array.prototype, chain);
        Object.setPrototypeOf(Function.prototype, chain);
        for (let i = 0; i < 6; i++) {
            let o = {x: i};
            o["key" + i] = i;
            warm(o);
            repeat(o);
        }
        for (const target of ["word", [], function() {}]) {
            print(warm(target), repeat(target), cold(target), repeat(target));
        }
        delete root.x;
        print(warm("s"), repeat("s"), hits);
        "#,
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"warm", b"repeat", b"cold"],
        &[(
            &["--no-lockdown"],
            "42 42 42 42\n42 42 42 42\n42 42 42 42\nundefined undefined 26",
        )],
    );
}

/// @ref LLP 0024#242-property-access — a named call shares fewer
/// synthetic shapes than an ordinary property read at a full site.
#[test]
fn prototype_walk_shares_only_eligible_method_receivers() {
    let ibc = compile_js(
        r#"
        let hits = 0;
        function warm(o) { hits++; return o.x(); }
        function repeat(o) { hits++; return o.x(); }
        function cold(o) { hits++; return o.x(); }
        let root = {x() { return 42; }}, chain = root;
        for (let i = 0; i < 135; i++) chain = Object.create(chain);
        for (const ctor of [String, Array, Number, Boolean, Function, Symbol]) {
            Object.setPrototypeOf(ctor.prototype, chain);
        }
        for (let i = 0; i < 6; i++) {
            let o = {x() { return i; }};
            o["key" + i] = i;
            warm(o);
            repeat(o);
        }
        let sum = 0;
        for (const target of ["word", [], 4, true, function() {}, Symbol("x")]) {
            sum += warm(target) + repeat(target) + cold(target) + repeat(target);
        }
        delete root.x;
        try { repeat("s"); } catch (e) { print(e.name, sum, hits); }
        let errors = 0;
        for (const target of [{}, {x: 39}]) {
            for (let i = 0; i < 2; i++) {
                try { repeat(target); } catch (e) { if (e.name === "TypeError") errors++; }
            }
        }
        print(errors, hits);
        "#,
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"warm", b"repeat", b"cold"],
        &[(&["--no-lockdown"], "TypeError 1008 37\n4 41")],
    );
}

/// @ref LLP 0024#242-property-access — equal element kinds can have
/// different prototype keys, and a cold site must still pay for its walk.
#[test]
fn fixed_view_lookups_keep_the_subclass_and_the_live_receiver() {
    let ibc = compile_js(
        r#"
        class A extends Uint8Array {}
        class B extends Uint8Array {}
        const a = new A([2]), b = new B([3]);
        function read(v) { return v.label; }
        function call(v) { return v.cost(); }
        function cold(v) { return v.cost(); }
        let parent = { label: 5, cost() { return this[0] + 10; } };
        for (let i = 0; i < 135; i++) parent = Object.create(parent);
        Object.setPrototypeOf(A.prototype, parent);
        B.prototype.label = 7;
        B.prototype.cost = function () { return this[0] + 20; };
        for (let i = 0; i < 6; i++) {
            const o = { label: 0, cost() { return 0; } };
            o["k" + i] = i;
            read(o); call(o);
        }
        print(read(a), call(a), read(b), call(b), read(a), cold(a));
        let hits = 0;
        Object.defineProperty(a, "label", {get() { hits++; return 9; }});
        B.prototype.cost = function () { return this[0] + 30; };
        print(read(a), call(b), read(b), call(a), hits);
        "#,
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"read", b"call", b"cold"],
        &[(&["--no-lockdown"], "5 12 7 23 5 12\n9 33 7 12 1")],
    );
}

#[test]
fn uncompiled_class_constructor_throws_typeerror_without_new() {
    let ibc = compile_js(
        r#"
        let ran = 0;
        class Base {
            constructor(x) {
                ran += 1;
                this.x = x;
            }
        }
        class Sub extends Base {
            constructor(x) {
                ran += 10;
                super(x + 1);
            }
        }
        function callDirect(x) { return Base(x); }
        function callDerived(x) { return Sub(x); }
        function callParam(fn, x) { return fn(x); }
        function callMethod(o, x) { return o.ctor(x); }
        const holder = { ctor: Base };
        const results = [];
        for (const attempt of [
            () => callDirect(1),
            () => callDerived(2),
            () => callParam(Base, 3),
            () => callMethod(holder, 4),
        ]) {
            try {
                attempt();
                results.push("ok");
            } catch (e) {
                results.push(e.constructor.name);
            }
        }
        const sub = new Sub(40);
        print(results.join(","), ran, sub.x);
        "#,
    );
    // Compile only the call sites; Base and Sub constructors remain uncompiled and unverified
    // until first called so the AOT call path must verify before testing FUNC_FLAG_CLASS_CTOR.
    assert_selected_fuel_parity(
        &ibc,
        &[b"callDirect", b"callDerived", b"callParam", b"callMethod"],
        &[(&["--no-lockdown"], "TypeError,TypeError,TypeError,TypeError 11 41")],
    );
}
