//! Targeted zero-bloat ES2024 Test262 regression tests:
//! - Cyclic synchronous static ES modules, namespace `Symbol.toStringTag`, UTF-16 export sort,
//!   default export `"default"` name inference, anonymous default function hoisting, exported TDZ,
//!   and direct cycle-free star re-exports.
//! - `DataView` detached/out-of-bounds `byteLength`/`byteOffset` returning 0, `ToIndex`/`ToNumber`
//!   before detached checks, and `Reflect.construct(DataView, ..., newTarget)` post-proto checks.
//! - `TypedArray` `set`/`includes`/`with`/`join`/`slice`/`subarray` + `ArrayBuffer` `resizable`
//!   after detach / `resize.length` + `ArrayIteratorPrototype.next` detached `TypedArray` throw.
//! - `Object.prototype.{__defineGetter__,__defineSetter__,__lookupGetter__,__lookupSetter__}`.
//! - `AsyncFunction`, `GeneratorFunction`, and `AsyncGeneratorFunction` prototype chain.

use ibex_compile::{
    CompileOptions, ModuleFormat, ModuleResolver, ResolveError, ResolveRequest, ResolvedModule,
    compile_source, compile_with_resolver,
};
use ibex_vm::string::heap_string_to_rust;
use ibex_vm::{Vm, VmConfig};
use std::collections::HashMap;

fn eval_str(src: &str) -> String {
    let wrapped = format!("globalThis.__out = String((function() {{\n{src}\n}})());");
    let bc = compile_source(&wrapped, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    vm.run_module(bc).expect("run");
    let v = vm.get_global("__out");
    assert!(v.is_string(), "expected string, got {v:?}");
    unsafe { heap_string_to_rust(&vm.heap, v.as_ptr().unwrap()) }
}

#[test]
fn string_trim_aliases_share_the_canonical_functions() {
    let result = eval_str(
        r#"
        const p = String.prototype;
        return p.trimLeft === p.trimStart && p.trimRight === p.trimEnd
            && p.trimLeft.name === "trimStart" && p.trimRight.name === "trimEnd"
            && !Object.getOwnPropertyDescriptor(p, "trimLeft").enumerable
            && !Object.getOwnPropertyDescriptor(p, "trimRight").enumerable
            && "  item\n".trimLeft() === "item\n"
            && "  item\n".trimRight() === "  item";
        "#,
    );
    assert_eq!(result, "true");
}

#[test]
fn array_join_preserves_code_units_in_elements_and_separators() {
    let result = eval_str(r#"
        const hi = "\ud800", lo = "\udfff";
        const sep = {toString() { return lo; }};
        const array = [hi, null, {toString() { return lo; }}];
        const locale = [{toLocaleString() { return hi; }}, lo].toLocaleString();
        return [array.join(sep) === hi + lo + lo + lo, locale === hi + "," + lo,
                Array.prototype.join.call({0: hi, 2: lo, length: 3}, lo) === hi + lo + lo + lo].join("|");
    "#);
    assert_eq!(result, "true|true|true");
}

#[test]
fn regexp_replace_uses_code_unit_offsets_and_preserves_replacer_strings() {
    let result = eval_str(r#"
        const src = "\ud800😀\udfff";
        const seen = [];
        const out = src.replace(/(.)/g, (whole, capture, i, original) => {
            if (whole !== capture || original !== src) throw Error("callback arguments");
            seen.push(i);
            return { toString() { return capture; } };
        });
        const named = src.replace(/(?<c>.)/g, (_, c, i, original, groups) => groups.c);
        const template = src.replace(/(.)/g, "\udfff$1é");
        let expected = "";
        for (let i = 0; i < src.length; i++) expected += "\udfff" + src[i] + "é";
        return [out === src, named === src, template === expected, seen.join(",")].join("|");
    "#);
    assert_eq!(result, "true|true|true|0,1,2,3");
}

#[test]
fn string_case_mapping_preserves_isolated_surrogates_and_context() {
    let result = eval_str(
        r#"
        const hi = String.fromCharCode(0xd800), lo = String.fromCharCode(0xdc00);
        const src = lo + "𐐀ΟΣ" + hi + "ß" + hi;
        let calls = 0;
        const boxed = { [Symbol.toPrimitive](hint) {
            if (hint !== "string") throw Error(hint);
            calls++;
            return src;
        } };
        return String.prototype.toLowerCase.call(boxed) === lo + "𐐨ος" + hi + "ß" + hi
            && src.toUpperCase() === lo + "𐐀ΟΣ" + hi + "SS" + hi
            && calls === 1;
        "#,
    );
    assert_eq!(result, "true");
}

#[test]
fn truthiness_of_immediates_and_neighboring_tags() {
    let result = eval_str(
        r#"
        const values = [undefined, null, false, true, Symbol(), 0, -0, NaN,
                        -Infinity, Infinity, -1, 5e-324, "", "0", 0n, -1n, {}];
        let branches = "", negations = "";
        for (const value of values) {
            if (value) branches += "1";
            else branches += "0";
            negations += +!value;
        }
        return branches + "/" + negations;
        "#,
    );
    assert_eq!(result, "00011000111101011/11100111000010100");
}

struct MemResolver(HashMap<String, String>);

impl ModuleResolver for MemResolver {
    fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
        let key = req.specifier.trim_start_matches("./").to_string();
        let src = self
            .0
            .get(&key)
            .ok_or_else(|| ResolveError::new(format!("missing {key}")))?
            .clone();
        Ok(ResolvedModule {
            id: key,
            source: src,
            format: ModuleFormat::Esm,
            package_id: String::new(),
            side_effects: true,
            inject_globals: Vec::new(),
        })
    }
}

fn eval_esm(files: &[(&str, &str)], entry: &str) -> String {
    let map: HashMap<String, String> = files
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    let mut resolver = MemResolver(map);
    let bc = compile_with_resolver(entry, &mut resolver, &CompileOptions::default())
        .expect("compile_with_resolver");
    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    vm.run_module(bc).expect("run_module");
    let v = vm.get_global("__out");
    assert!(v.is_string(), "expected string, got {v:?}");
    unsafe { heap_string_to_rust(&vm.heap, v.as_ptr().unwrap()) }
}

#[test]
fn dataview_detached_and_oob_ordering() {
    let out = eval_str(
        r#"
        const ab = new ArrayBuffer(8);
        const dv = new DataView(ab, 2, 4);
        ab.transferToFixedLength(0);
        const errs = [];
        try { dv.getInt32(Infinity); } catch (e) { errs.push(e.name); }
        try { dv.setInt32(Infinity, 1); } catch (e) { errs.push(e.name); }
        try { dv.setInt32(0, { valueOf() { throw new SyntaxError("val"); } }); } catch (e) { errs.push(e.name); }
        try { dv.getInt32(0); } catch (e) { errs.push(e.name); }

        const rab = new ArrayBuffer(4, { maxByteLength: 8 });
        const dv2 = new DataView(rab, 1, 2);
        rab.resize(2);
        const shrunk = [dv2.byteLength, dv2.byteOffset];
        rab.resize(4);
        const grown = [dv2.byteLength, dv2.byteOffset];

        const ab3 = new ArrayBuffer(8);
        const nt = Object.defineProperty(function () {}.bind(null), "prototype", {
            get() { ab3.transferToFixedLength(0); return DataView.prototype; }
        });
        let ctorErr = "none";
        try { Reflect.construct(DataView, [ab3, 0], nt); } catch (e) { ctorErr = e.name; }

        return [dv.byteLength, dv.byteOffset, ...errs, ...shrunk, ...grown, ctorErr].join(",");
        "#,
    );
    assert_eq!(out, "0,0,RangeError,RangeError,SyntaxError,TypeError,0,0,2,1,TypeError");
}

#[test]
fn built_in_methods_are_not_enumerable() {
    // As in Node, the methods of a web class are enumerable. Builds with web APIs have these.
    let out = eval_str(
        r#"
        const web = ["Headers", "TextDecoder", "TextEncoder", "URL", "URLSearchParams"];
        const hidden = key => typeof key === "symbol" || ["constructor", "prototype"].includes(key);
        const found = [];
        for (const name of Object.getOwnPropertyNames(globalThis)) {
            const C = globalThis[name];
            if (typeof C !== "function") continue;
            for (const o of [C, C.prototype]) if (o) for (const key of Reflect.ownKeys(o)) {
                if (web.includes(name) && !hidden(key)) continue;
                if (Object.getOwnPropertyDescriptor(o, key).enumerable) found.push(name + "." + String(key));
            }
        }
        for (const key in new DataView(new ArrayBuffer(8))) found.push(key);
        return found.join();
        "#,
    );
    assert_eq!(out, "");
}

#[test]
fn typed_array_index_searches_survive_a_shrinking_from_index() {
    let out = eval_str(
        r#"
        const search = (Kind, method, value, from, bytes, length) => {
            const rab = new ArrayBuffer(32, { maxByteLength: 64 });
            const view = new Kind(rab, 0, length).fill(value);
            return view[method](value, { valueOf() { rab.resize(bytes); return from; } });
        };
        const out = [];
        for (const [Kind, value] of [[BigInt64Array, 7n], [BigUint64Array, 7n], [Float64Array, 7]]) {
            out.push([
                search(Kind, "indexOf", value, 1, 16),
                search(Kind, "indexOf", value, 2, 16),
                search(Kind, "indexOf", value, 0, 0),
                search(Kind, "indexOf", value, 0, 16, 4),
                search(Kind, "lastIndexOf", value, 3, 16),
                search(Kind, "lastIndexOf", value, -4, 16),
                search(Kind, "lastIndexOf", value, 3, 0),
                search(Kind, "lastIndexOf", value, 3, 16, 4),
            ].join());
        }
        return out.join(";");
        "#,
    );
    assert_eq!(out, ["1,-1,-1,-1,1,0,-1,-1"; 3].join(";"));
}

#[test]
fn typed_array_array_buffer_and_iterator_es2024_edge_cases() {
    let out = eval_str(
        r#"
        const rab = new ArrayBuffer(16, { maxByteLength: 32 });
        const i32 = new Int32Array(rab);
        i32.set([10, 20, 30, 40]);
        const withRes = i32.with(3, { valueOf() { rab.resize(24); return 99; } });

        const rab2 = new ArrayBuffer(16, { maxByteLength: 32 });
        const f64 = new Float64Array(rab2);
        f64.set([1, 2]);
        const incShrunk = f64.includes(undefined, { valueOf() { rab2.resize(8); return 0; } });

        const rab3 = new ArrayBuffer(8, { maxByteLength: 16 });
        const u8 = new Uint8Array(rab3);
        u8.set([1, 2, 3, 4, 5, 6, 7, 8]);
        const joined = u8.join({ toString() { rab3.resize(2); return "-"; } });

        const rab4 = new ArrayBuffer(8, { maxByteLength: 16 });
        const ta4 = new Uint8Array(rab4);
        rab4.transferToFixedLength(0);
        let setErr = "none";
        try { ta4.set([1], 0); } catch (e) { setErr = e.name; }

        const ab5 = new ArrayBuffer(8);
        const ta5 = new Uint8Array(ab5);
        let iterErr = "none";
        let steps = 0;
        try {
            for (const k of ta5.keys()) {
                ab5.transferToFixedLength(0);
                steps++;
            }
        } catch (e) { iterErr = e.name; }

        return [
            ArrayBuffer.prototype.resize.length,
            rab4.resizable,
            withRes.length,
            withRes[3],
            incShrunk,
            joined,
            setErr,
            iterErr,
            steps,
        ].join(",");
        "#,
    );
    assert_eq!(out, "1,true,4,99,true,1-2------,TypeError,TypeError,1");
}

#[test]
fn enumerable_queries_read_the_live_descriptor_after_key_coercion() {
    let out = eval_str(r#"
        const enumerable = (o, k) => Object.prototype.propertyIsEnumerable.call(o, k);
        const o = Object.create({inherited: 1});
        const sym = Symbol();
        o[sym] = 1;
        let gets = 0;
        Object.defineProperty(o, "x", {
            get() { ++gets; return 42; }, configurable: true, enumerable: true
        });
        if (!enumerable(o, "x") || !enumerable(o, sym) || enumerable(o, "inherited"))
            throw "own";
        const key = { [Symbol.toPrimitive](hint) {
            if (hint !== "string") throw "hint";
            Object.defineProperty(o, "x", {enumerable: false});
            return "x";
        }};
        if (enumerable(o, key) || gets !== 0) throw "coercion";
        delete o.x;
        if (enumerable(o, "x")) throw "deleted";
        o.x = 3;
        Object.freeze(o);
        if (!enumerable(o, "x") || !enumerable(o, sym)) throw "frozen";
        const d = {};
        for (let i = 0; i < 272; ++i) d["k" + i] = i;
        if (!enumerable(d, "k200")) throw "dictionary";
        delete d.k200;
        if (enumerable(d, "k200")) throw "deleted dictionary entry";
        Object.defineProperty(d, "k200", {value: 7});
        if (enumerable(d, "k200")) throw "added dictionary entry";
        return "ok";
    "#);
    assert_eq!(out, "ok");
}

#[test]
fn enumerable_queries_preserve_exotic_keys_traps_and_throw_order() {
    let out = eval_str(r#"
        const enumerable = (o, k) => Object.prototype.propertyIsEnumerable.call(o, k);
        const boxed = new String("abc");
        if (!enumerable(boxed, 2) || enumerable(boxed, "length") || enumerable(boxed, "3"))
            throw "boxed";
        if (!enumerable([1], 0) || enumerable([], "length")) throw "array";
        let calls = 0;
        const proxy = new Proxy({}, { getOwnPropertyDescriptor(target, key) {
            ++calls;
            if (key === "x") return {configurable: true, enumerable: true, value: 5};
        }});
        if (!enumerable(proxy, "x") || enumerable(proxy, "z") || calls !== 2) throw "proxy";
        const badKey = { toString() { throw 17; } };
        try { enumerable(null, badKey); throw "accepted"; }
        catch (e) { if (e !== 17) throw e; }
        return "ok";
    "#);
    assert_eq!(out, "ok");
}

#[test]
fn object_proto_legacy_accessors_and_function_subclasses() {
    let out = eval_str(
        r#"
        const o = {};
        let backed = 5;
        o.__defineGetter__("x", () => backed);
        o.__defineSetter__("x", v => { backed = v * 2; });
        o.x = 7;
        const g = o.__lookupGetter__("x");
        const s = o.__lookupSetter__("x");
        const AF = Object.getPrototypeOf(async function () {}).constructor;
        const GF = Object.getPrototypeOf(function* () {}).constructor;
        const AGF = Object.getPrototypeOf(async function* () {}).constructor;
        return [
            o.x,
            typeof g,
            typeof s,
            Object.prototype.__defineGetter__.length,
            Object.prototype.__lookupGetter__.length,
            Object.getPrototypeOf(AF) === Function,
            Object.getPrototypeOf(GF) === Function,
            Object.getPrototypeOf(AGF) === Function,
        ].join(",");
        "#,
    );
    assert_eq!(out, "14,function,function,2,1,true,true,true");
}

#[test]
fn cyclic_static_esm_namespace_tdz_and_default_name() {
    let out = eval_esm(
        &[
            (
                "entry.js",
                r#"
                import * as selfNs from './entry.js';
                import { probe, starVal } from './b.js';
                export const z = 1;
                export let a = 2;
                export default function() { return 42; }
                const tag = selfNs[Symbol.toStringTag];
                const keys = Object.keys(selfNs).join("|");
                globalThis.__out = [tag, keys, selfNs.default.name, probe, starVal].join(",");
                "#,
            ),
            (
                "b.js",
                r#"
                import * as e from './entry.js';
                export * from './entry.js';
                let tdzErr = "none";
                try { void e.a; } catch (err) { tdzErr = err.name; }
                export const probe = tdzErr + ":" + e.default();
                export const starVal = 99;
                "#,
            ),
        ],
        "entry.js",
    );
    assert_eq!(out, "Module,a|default|z,default,ReferenceError:42,99");
}

#[test]
fn array_index_destructuring_does_not_poison_synth_pic() {
    // 1. Default lockdown: empty -> non-empty, holes, delete, length changes, own getter, megamorphic, ordinary reads.
    let out = eval_str(
        r#"
        function get0Empty(a) { const { "0": v } = a; return v; }
        function get2Short(a) { const { "2": v } = a; return v; }
        function get0Hole(a) { const { "0": v } = a; return v; }
        function get0Del(a) { const { "0": v } = a; return v; }
        function get0Len(a) { const { "0": v } = a; return v; }
        function get0Getter(a) { const { "0": v } = a; return v; }
        function get0Mega(a) { const { "0": v } = a; return v; }

        const emptyThenFull = [get0Empty([]), get0Empty([42]), get2Short([1]), get2Short([1, 2, 77])];

        const sparse = [, 2];
        const holeCase = [get0Hole(sparse), get0Hole([99]), get0Hole(new Array(3)), get0Hole([88])];

        const mut = [10, 20];
        const beforeDel = get0Del(mut);
        delete mut[0];
        const afterDel = get0Del(mut);
        mut[0] = 30;
        const afterReassign = get0Del(mut);

        const lenArr = [11];
        const l1 = get0Len(lenArr);
        lenArr.length = 0;
        const l2 = get0Len(lenArr);
        lenArr.push(42);
        const l3 = get0Len(lenArr);
        lenArr.pop();
        const l4 = get0Len(lenArr);
        lenArr.push(99);
        const l5 = get0Len(lenArr);

        let ownGetterHits = 0;
        const withGetter = [];
        Object.defineProperty(withGetter, "0", {
            get() { ownGetterHits++; return 500 + ownGetterHits; },
            configurable: true,
        });
        const ownG = [get0Getter(withGetter), get0Getter([55]), get0Getter(withGetter), ownGetterHits];

        // Overflow 4-entry PIC into mega_get, then read [] followed by [42].
        const megaObjs = [{ "0": 1 }, { a: 1, "0": 2 }, { a: 1, b: 2, "0": 3 }, { a: 1, b: 2, c: 3, "0": 4 }];
        let megaSum = 0;
        for (let i = 0; i < megaObjs.length; i++) megaSum += get0Mega(megaObjs[i]);
        const megaCase = [megaSum, get0Mega([]), get0Mega([42])];

        const ord = [7, 8];
        const ordReads = [ord[0], ord["0"], ord.length, ord.slice(0).join(":")];

        const fmt = (xs) => xs.map(String).join(":");
        return [
            fmt(emptyThenFull),
            fmt(holeCase),
            fmt([beforeDel, afterDel, afterReassign]),
            fmt([l1, l2, l3, l4, l5]),
            fmt(ownG),
            fmt(megaCase),
            fmt(ordReads),
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "undefined:42:undefined:77|undefined:99:undefined:88|10:undefined:30|11:undefined:42:undefined:99|501:55:502:2|10:undefined:42|7:7:2:7:8"
    );

    // 2. Mutable prototype (--no-lockdown): inherited Array.prototype[0] data, getter, and write-only accessor (incl. mega_get).
    let proto_src = r#"
        globalThis.__out = String((function() {
            function get0Data(a) { const { "0": v } = a; return v; }
            function get0Get(a) { const { "0": v } = a; return v; }
            function get0Wo(a) { const { "0": v } = a; return v; }
            const fmt = (xs) => xs.map(String).join(":");

            Array.prototype[0] = "proto";
            const d = [get0Data([]), get0Data([42]), get0Data([, 1])];
            delete Array.prototype[0];

            let hits = 0;
            Object.defineProperty(Array.prototype, "0", {
                get() { hits++; return "g" + this.length; },
                configurable: true,
            });
            const g = [get0Get([]), get0Get([42]), get0Get([, 1]), hits];
            delete Array.prototype[0];

            Object.defineProperty(Array.prototype, "0", {
                set() {},
                configurable: true,
            });
            // Fill PIC to exercise mega_get path too.
            get0Wo({ "0": 1 }); get0Wo({ a: 1, "0": 2 }); get0Wo({ a: 1, b: 2, "0": 3 }); get0Wo({ a: 1, b: 2, c: 3, "0": 4 });
            const wo = [get0Wo([]), get0Wo([42])];
            delete Array.prototype[0];

            return [fmt(d), fmt(g), fmt(wo)].join("|");
        })());
    "#;
    let bc = compile_source(proto_src, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).expect("vm");
    vm.run_module(bc).expect("run");
    let v = vm.get_global("__out");
    let proto_out = unsafe { heap_string_to_rust(&vm.heap, v.as_ptr().unwrap()) };
    assert_eq!(proto_out, "proto:42:proto|g0:42:g2:2|undefined:42");

    // 3. Cache preservation: non-index Array property reads still hit SYNTH_SHAPE_ARRAY PIC.
    let cache_src = r#"
        function readNonIdx(a) {
            return (a.push === Array.prototype.push ? 1 : 0) + (a.nonExistent === undefined ? 1 : 0);
        }
        let s = 0;
        for (let i = 0; i < 100; i++) s += readNonIdx([i]);
        globalThis.__out = String(s);
    "#;
    let bc_cache = compile_source(cache_src, &CompileOptions::default()).expect("compile");
    let mut vm_cache = Vm::new(VmConfig::default()).expect("vm");
    vm_cache.run_module(bc_cache).expect("run");
    let vc = vm_cache.get_global("__out");
    assert_eq!(unsafe { heap_string_to_rust(&vm_cache.heap, vc.as_ptr().unwrap()) }, "200");
    assert!(
        vm_cache.slow_get_by_id_cnt <= 10,
        "non-index Array reads must remain PIC-cached on SYNTH_SHAPE_ARRAY, got {} slow_get_by_id",
        vm_cache.slow_get_by_id_cnt
    );
}

#[test]
fn string_split_preserves_long_fields_and_empty_suffixes() {
    let result = eval_str(
        r#"
        function check(text, sep, expected) {
            const parts = text.split(sep);
            if (parts.length !== expected || parts.join(sep) !== text) throw 1;
            for (const part of parts) if (part.includes(sep)) throw 2;
        }
        for (const sep of ["|", "\x00", "\xff"]) {
            for (const n of [7, 8, 9, 31, 32, 33, 1023, 1024, 1025]) {
                const field = "a".repeat(n);
                check(field, sep, 1);
                check(field + sep, sep, 2);
                check(field + sep + sep + "b" + sep + field, sep, 4);
            }
            const chunk = "abcdefgh" + sep;
            for (const n of [62, 63, 64]) check(chunk.repeat(n) + "z".repeat(32), sep, n + 1);
            if (chunk.repeat(8).split(sep, 2).length !== 2) throw 3;
        }
        return "ok";
        "#,
    );
    assert_eq!(result, "ok");
}

#[test]
fn string_split_ignores_a_primitive_separators_prototype_method() {
    let src = r#"
        const small = "a|b";
        const large = small.repeat(512);
        const sizes = [small.split("|").length, large.split("|").length];
        Object.defineProperty(String.prototype, Symbol.split, {
            configurable: true,
            get() { return (text) => text.length; }
        });
        sizes.push(small.split("|").length, large.split("|").length);
        delete String.prototype[Symbol.split];
        sizes.push(small.split("|").length, large.split("|").length);
        globalThis.__out = sizes.join(",");
    "#;
    let bc = compile_source(src, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).expect("vm");
    vm.run_module(bc).expect("run");
    let out = vm.get_global("__out");
    assert_eq!(unsafe { heap_string_to_rust(&vm.heap, out.as_ptr().unwrap()) }, "2,513,2,513,2,513");
}

#[test]
fn numeric_strings_trim_ecmascript_whitespace() {
    let src = r#"
        const invalid = String.fromCharCode(0x85);
        const bom = String.fromCharCode(0xFEFF);
        let rejected = 0;
        for (const text of [invalid, invalid + "12", "12" + invalid]) {
            if (!Number.isNaN(Number(text)) || !Number.isNaN(+text)) throw "number";
            try { BigInt(text); } catch (e) { if (e instanceof SyntaxError) rejected++; }
            if (0n == text || 12n == text) throw "equality";
        }
        if (rejected !== 3 || Number(bom + "12" + bom) !== 12 ||
            BigInt(bom + "12" + bom) !== 12n || !(12n == bom + "12" + bom)) throw "trim";
        return "ok";
    "#;
    assert_eq!(eval_str(src), "ok");
}

#[test]
fn string_numeric_operands_preserve_rounding_signs_and_ecmascript_grammar() {
    let out = eval_str(r#"
        function subtract(a, b) { return a - b; }
        const cases = [
            ["-0", -0], ["-000", -0], ["+000", 0], ["", 0], [" \t\n", 0],
            ["+42", 42], ["999999999999999", 999999999999999],
            ["-999999999999999", -999999999999999],
            ["9007199254740993", 9007199254740992],
            ["9007199254740995", 9007199254740996],
            ["-1e-999", -0], ["0.125", 0.125], [".25e1", 2.5],
            ["0x2a", 42], ["0b101", 5], ["0o10", 8], ["-0x1", NaN],
            ["+Infinity", Infinity], ["-Infinity", -Infinity],
            ["+", NaN], ["-", NaN], ["1,23", NaN], ["1_000", NaN],
            ["\u00a0+17\u00a0", 17], ["\ufeff-4\u2028", -4], ["\u0085", NaN],
            ["\ud800", NaN], ["\u0661", NaN], ["\u00c2\u00a01", NaN],
            [("prefix".repeat(200) + "-023").slice(-4), -23]
        ];
        for (const [s, expected] of cases) {
            if (!Object.is(subtract(s, 0), expected)) throw "left " + s;
            if (!Object.is(subtract(3, s), 3 - expected)) throw "right " + s;
        }
        if (subtract("8", "2") !== 6 || "6" * "7" !== 42 || ("7" << "2") !== 28)
            throw "numeric pair";
        if ("6" + 7 !== "67" || 6 + "7" !== "67" || "6" + "7" !== "67")
            throw "concatenation";
        return "ok";
    "#);
    assert_eq!(out, "ok");
}

#[test]
fn numeric_operand_coercion_still_observes_objects_symbols_and_bigints() {
    let out = eval_str(r#"
        function subtract(a, b) { return a - b; }
        let seen = "";
        const left = { [Symbol.toPrimitive](hint) { seen += hint; return "20"; } };
        const right = { valueOf() { seen += "!"; return "3"; } };
        if (subtract(left, right) !== 17 || seen !== "number!") throw "order";
        if (subtract("8", right) !== 5 || seen !== "number!!") throw "mixed";
        const bad = { valueOf() { throw 42; } };
        try { subtract(bad, right); throw "accepted"; } catch (e) { if (e !== 42) throw e; }
        if (seen !== "number!!") throw "right operand observed after throw";
        for (const x of [Symbol("n"), 1n]) {
            try { subtract("5", x); throw "accepted"; }
            catch (e) { if (!(e instanceof TypeError)) throw e; }
        }
        if (subtract(5n, 2n) !== 3n) throw "bigint";
        return "ok";
    "#);
    assert_eq!(out, "ok");
}

#[test]
fn float64_array_canonicalizes_nan_from_packed_doubles() {
    use ibex_heap::ElementsKind;
    use ibex_value::Value;
    use ibex_vm::array::{alloc_array, array_push};

    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let array = alloc_array(&mut vm, 1, ElementsKind::PackedDouble).unwrap();
    // Seed the sign explicitly because the sign of 0 / 0 depends on the CPU.
    let negative_nan = Value(Value::NAN.raw() | (1 << 63));
    array_push(&mut vm, array, negative_nan).unwrap();
    vm.set_global("numbers", Value::from_object(array)).unwrap();
    let source = "globalThis.bits = new BigUint64Array(new Float64Array(numbers).buffer)[0];";
    let bytes = compile_source(source, &CompileOptions::default()).unwrap();
    vm.run_module(bytes).unwrap();
    let bits = vm.get_global("bits");
    assert_eq!(vm.format_value(bits), Value::NAN.raw().to_string());
}

#[test]
fn nan_payloads_stay_numbers_in_arithmetic_and_comparisons() {
    let result = eval_str(r#"
        const bytes = new ArrayBuffer(8);
        const view = new DataView(bytes);
        const words = new Float64Array(bytes);
        function check(x, y) {
            let n = x;
            const values = [x, x + y, x - y, x * y, x / y, n++, n, ++n, x + 1];
            for (const v of values) {
                if (typeof v !== "number" || !Number.isNaN(v) || v || v === 0 ||
                    v === -1 || v < y || v >= y || y <= v || y > v) throw "NaN";
            }
        }
        // Quieting these signaling payloads sets the high bits used by value tags.
        for (const hi of [0xfff10000, 0xfff60000, 0xfff70000, 0xfff98000, 0xfffe0000]) {
            view.setUint32(0, 8, true);
            view.setUint32(4, hi, true);
            check(view.getFloat64(0, true), 3);
            check(words[0], -1);
        }
        function negative(x) {
            if (x || x !== 0 || !Object.is(x + x, -0) || !Object.is(x - 0, -0) ||
                !Object.is(x * 1, -0) || !Object.is(x / 3, -0)) throw "zero";
        }
        negative(-0);
        return "ok";
    "#);
    assert_eq!(result, "ok");
}

#[test]
fn unordered_arithmetic_preserves_coercion_and_branch_effects() {
    let result = eval_str(r#"
        let hits = 0;
        const value = {valueOf() { hits++; return 2; }};
        const fail = {valueOf() { hits++; throw 42; }};
        function run(x) {
            if (x < value || value >= x || x <= value || value > x) throw "compare";
            if (!Number.isNaN(x - value) || !Number.isNaN(x / value)) throw "math";
            if (x + "!" !== "NaN!") throw "concat";
            try { x * fail; throw "miss"; } catch (e) { if (e !== 42) throw e; }
            try { x + 1n; throw "miss"; } catch (e) { if (!(e instanceof TypeError)) throw e; }
            try { x + Symbol(); throw "miss"; } catch (e) { if (!(e instanceof TypeError)) throw e; }
        }
        run(0 / 0);
        function flag(x) { if (x) return 1; return 0; }
        return [hits, flag(0n), flag(-1n), flag(""), flag("x"), flag({}),
                flag(Symbol()), flag(false), flag(true), flag(undefined), flag(null)].join("");
    "#);
    assert_eq!(result, "70101110100");
}

// @ref LLP 0001#3.1 — mixed capture groups, a mutable cell and both signed zeroes.
#[test]
fn dispatch_mixed_captures_keep_all_value_kinds() {
    let result = eval_str(
        r#"
        "use strict";
        function collect(a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r) {
            let cell = q, other = r;
            return function(step) {
                const copy = [a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,cell,other];
                cell = step;
                other = copy[0].key + 1;
                return copy;
            };
        }
        const root = {key:37};
        const sym = Symbol("key");
        const mixed = collect(root, "alpha", {key:2}, 1234567890123456n, root, [], sym, -0, 0/0,
            268435455, -268435456, true, false, null, undefined, "omega", 0, Infinity);
        const numbers = [0, -0, 17, -34, 268435455, -268435456, 268435456, -268435457, 0/0,
            Infinity, -Infinity, 1.125, null, undefined, sym, root, 999n, "", "한글", 0];
        let prev = 0;
        let ok = 0;
        for (let n = 0; n < numbers.length; n++) {
            const values = mixed(numbers[n]);
            if (values[0] !== root || values[1] !== "alpha" || values[2].key !== 2 ||
                values[3] !== 1234567890123456n || values[4] !== root || !Array.isArray(values[5]) ||
                values[6] !== sym || !Object.is(values[7], -0) || !Number.isNaN(values[8]) ||
                values[9] !== 268435455 || values[10] !== -268435456 || values[11] !== true ||
                values[12] !== false || values[13] !== null || values[14] !== undefined ||
                values[15] !== "omega" || !Object.is(values[16], prev) ||
                values[17] !== (n === 0 ? Infinity : 38)) throw "wrong capture " + n;
            prev = numbers[n];
            ok++;
        }
        return ok;
    "#,
    );
    assert_eq!(result, "20");
}

#[test]
fn dispatch_integer_conversion_checks_range_and_coercion_order() {
    let result = eval_str(
        r#"
        "use strict";
        let hash = 17, casts = 0;
        function mix(x, n) {
            hash = Math.imul(16777619, hash ^ (x >>> n) ^ (x >> n) ^ (x << n));
            hash = Math.imul(16777619, hash ^ (x & 65521) ^ (~x) ^ (x | n) ^ (x & n));
        }
        for (const value of [-0, -31.75, 7.5, 4294967295, -4294967297,
                            2**63-1024, -(2**63), 2**64, Infinity, -Infinity, NaN, "27",
                            { valueOf() { casts++; return 37; } }]) {
            for (const amount of [-1,0,1,31,32,33,65]) mix(value,amount);
        }
        return [hash, casts].join(",");
    "#,
    );
    assert_eq!(result, "-1023474033,49");
}

// @ref LLP 0032.002#2.2 — exact argument copies and frame publication at each tick.
#[test]
fn dispatch_calls_preserve_arguments_lookup_and_resume_fuel() {
    let source = r#"
        "use strict";
        function inspect(a,b,c,d,e,f,g,h,i,j) {
            const original = [a,b,c,d,e,f,g,h,i,j];
            const count = arguments.length;
            for (let k=0;k<10;k++) {
                if (k < count && original[k] !== arguments[k]) throw "copy";
                if (k >= count && original[k] !== undefined) throw "fill";
            }
            a = 99;
            return count*1000+(arguments[0] || 0)*100+(arguments[count-1] || 0);
        }
        function dispatch(target) {
            return [target(), target(1), target(1,2), target(1,2,3), target(1,2,3,4),
              target(1,2,3,4,5), target(1,2,3,4,5,6), target(1,2,3,4,5,6,7),
              target(1,2,3,4,5,6,7,8), target(1,2,3,4,5,6,7,8,9), target(1,2,3,4,5,6,7,8,9,10,11)].join(",");
        }
        class NeedsNew { constructor(x) { this.x=x; } }
        function recurse(a, b, depth) {
            if (depth === 0) return a.x+b.x;
            const out = recurse(b, {x:a.x+depth}, depth-1);
            return out + a.x - b.x;
        }
        function small() { return arguments.length; }
        function sum(o) { return o.f() + o.f(4) + o.f(3,6); }
        function read(o) { return o.value; }
        const base = { f(a,b){return this.n+(a||0)+(b||0);}, value: 7 };
        const o = Object.create(base); o.n=8;
        let result=0, failures=0;
        for(let n=0;n<18;n++) {
            result+=sum(o)+read(o)+recurse({x:2},{x:n},18);
            if(n===3) base.f = function(a,b){return this.n*(a||2)-(b||0);};
            if(n===7) {
                Object.defineProperty(base,'value',{get(){return this.n+2;}});
                o.f=function(a,b){return (a||0)+3*(b||0);};
            }
            if(n===12) delete o.f;
            try { NeedsNew(n); } catch (e) { if(e instanceof TypeError)failures++; }
            result+=small(2,3,4,5,6,7,8,9)+small(1,2,3);
        }
        if (dispatch(inspect) !== "0,1101,2102,3103,4104,5105,6106,7107,8108,9109,11111" ||
            failures !== 18 || new NeedsNew(7).x !== 7) throw "frame";
        globalThis.answer = result;
    "#;
    check_stepped_call(source, 2868.0);
}

// @ref LLP 0001#8 — live getters, argument projections and failed probes must charge once.
#[test]
fn dispatch_projection_preserves_getters_and_exceptions() {
    let source = r#"
        "use strict";
        function lengthOf(a) { return a.length; }
        function elementAt(a, i) { return a[i]; }
        function ownField(a) { return a.value; }
        function truth(a) { return true; }
        function ordinary(a) { return a.value + 1; }
        function run(length, element, read, constant) {
            let total = 0, effects = 0, catches = 0;
            const plain = [2, 4, 6];
            const holes = [8,,12];
            const record = {value: 1};
            const getter = {
                get value() { ++effects; return 7; },
                get length() { ++effects; return 5; }
            };
            Object.defineProperty(holes, 1, {get() { ++effects; return 10; }});
            for (let i = 0; i < 28; ++i) {
                const a = (i & 1) ? plain : holes;
                const o = (i & 2) ? record : getter;
                record.value = i;
                total += length(a) + length(getter) + element(a, i % 3);
                total += read(o) + constant(a);
                if (i === 8) read = ordinary;
                if (i === 16) read = ownField;
                if (i === 21) {
                    delete record.value;
                    Object.defineProperty(record, "value", {
                        get() { ++effects; return 12; },
                        set(n) { effects += n & 1; }
                    });
                }
                try { read(null); } catch (err) { if (err instanceof TypeError) ++catches; }
            }
            return total * 10000 + effects * 100 + catches;
        }
        const score = run(lengthOf, elementAt, ownField, truth);
        globalThis.answer = score;
    "#;
    check_stepped_call(source, 7055328.0);
}

// @ref LLP 0001#8 — cached misses must still see prototype changes before a default.
#[test]
fn dispatch_absence_rechecks_prototype_and_getters() {
    let source = r#"
        "use strict";
        const parent = {};
        const objects = [Object.create(parent), Object.create(parent)];
        objects[1].other = true;
        let effects = 0, total = 0;
        function read(o, otherwise) { return o.label ?? otherwise; }
        function choose() { ++effects; return 21; }
        function lookup(o) { return o.label ?? choose(); }
        for (let i = 0; i < 48; ++i) {
            if (i === 8) parent.label = 3;
            if (i === 15) delete parent.label;
            if (i === 19) Object.defineProperty(parent, "label", {
                configurable: true, get() { ++effects; return null; }
            });
            if (i === 22) Object.defineProperty(objects[1], "label", {
                configurable: true, value: 13
            });
            if (i === 29) delete parent.label;
            if (i === 32) delete objects[1].label;
            if (i === 37) objects[0].label = 0;
            if (i === 40) Object.setPrototypeOf(objects[1], {label: 9});
            const o = objects[i & 1];
            total += read(o, i) + lookup(o);
        }
        const score = total * 1000 + effects;
        globalThis.answer = score;
    "#;
    check_stepped_call(source, 1341041.0);
}

fn check_stepped_call(source: &str, answer: f64) {
    use ibex_vm::RunOutcome;
    let code = compile_source(source, &CompileOptions::classic_script()).unwrap();
    let mut total = None;
    for stress in [false, true] {
        for step in [1, 2, 7, 61, u64::MAX] {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                lockdown: false,
                ..VmConfig::default()
            })
            .unwrap();
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let mut outcome = vm.run_module_stepped(code.clone()).unwrap();
            let mut resumes = 0;
            while matches!(outcome, RunOutcome::OutOfFuel) {
                resumes += 1;
                assert!(resumes <= 4096, "call did not advance at budget {step}");
                outcome = vm.resume_with_fuel(step).unwrap();
            }
            assert!(matches!(outcome, RunOutcome::Completed(_)));
            assert_eq!(vm.get_global("answer").as_f64(), Some(answer));
            assert_eq!(vm.fuel_spent(), *total.get_or_insert(vm.fuel_spent()));
        }
    }
}

#[test]
fn array_search_handles_holes_inherited_elements_and_accessors() {
    let result = eval_str(
        r#"
        const o = {}, a = [o, , "x", NaN, , o];
        const r = [a.indexOf(undefined), a.includes(undefined), a.indexOf(o, 1), a.includes(NaN), a.indexOf(NaN)];
        const p = []; p[1] = "p"; Object.setPrototypeOf(a, p);
        r.push(a.indexOf("p"), Array.prototype.includes.call(a, "p"));
        const g = [o, o, "y"];
        Object.defineProperty(g, 0, { get() { g.length = 1; return 7; } });
        r.push(g.indexOf("y"), g.includes(undefined));
        return r.join(",");
        "#,
    );
    assert_eq!(result, "-1,true,5,true,-1,1,true,-1,false");
}

#[test]
fn promise_finally_keeps_job_order_and_visible_helpers() {
    let src = r#"
        const log = [];
        const P = Promise;
        const tick = (n, f) => { let p = P.resolve(); for (let i = 0; i < n; i++) p = p.then(() => {}); return p.then(f); };
        async function main() {
          log.push(await P.resolve(1).finally(() => 9));
          log.push(await P.reject(2).finally(() => 9).catch(e => "r" + e));
          log.push(await P.resolve(3).finally(() => { throw 4; }).catch(e => "t" + e));
          log.push(await P.resolve(5).finally(() => P.reject(6)).catch(e => "p" + e));
          log.push(await P.resolve(7).finally(undefined));
          const order = [];
          P.resolve().finally(() => {}).then(() => order.push("f"));
          for (let i = 1; i < 8; i++) tick(i - 1, () => order.push(i));
          await tick(12, () => {});
          log.push(order.join(""));
          const own = P.resolve(8);
          own.then = function (a, b) { log.push(a.length, b.length, typeof a); return P.prototype.then.call(this, a, b); };
          log.push(await own.finally(() => {}));
          class Sub extends P {}
          const s = Sub.resolve(11).finally(() => {});
          log.push(s instanceof Sub, await s);
        }
        main().then(() => { globalThis.__out = log.join(","); });
    "#;
    let bc = compile_source(src, &CompileOptions::default()).expect("compile");
    for gc_stress in [false, true] {
        let mut vm = Vm::new(VmConfig::default()).expect("vm");
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm.run_module(bc.clone()).expect("run");
        let out = vm.get_global("__out");
        assert_eq!(unsafe { heap_string_to_rust(&vm.heap, out.as_ptr().unwrap()) }, "1,r2,t4,p6,7,123f4567,1,1,function,8,true,11");
    }
}

#[test]
fn mixed_addition_preserves_original_code_units_and_conversion_order() {
    let result = eval_str(
        r#"
        const hi = String.fromCharCode(0xd803), lo = String.fromCharCode(0xdf02);
        const small = hi + "ü" + lo, big = small.repeat(6000);
        const slice = big.slice(3, 45);
        for (const text of [small, big, slice, "é"]) {
            for (const value of [0, -0, 31, 1.25, 1e-9, Infinity, NaN, true,
                                 false, null, undefined, 1234567890123456789n]) {
                const expected = String(value);
                if (text + value !== text + expected || value + text !== expected + text)
                    return "mismatch";
            }
        }
        let calls = "";
        const x = { [Symbol.toPrimitive](hint) { calls += "x" + hint; return small; } };
        const y = { valueOf() { calls += "y"; return 7; } };
        if (x + y !== small + "7" || y + x !== "7" + small) return "lost";
        try { x + Symbol("err"); } catch (e) { if (e instanceof TypeError) return calls; }
        return "no throw";
        "#,
    );
    assert_eq!(result, "xdefaultyyxdefaultxdefault");
}

// ArraySetLength deletes from the end and stops at the first element it cannot
// delete. A plain assignment takes a separate path from Object.defineProperty.
#[test]
fn length_assignment_keeps_nonconfigurable_elements() {
    let result = eval_str(
        r#"
        const out = [];
        const locked = {
            sealed: a => Object.seal(a),
            one: a => Object.defineProperty(a, 1, { configurable: false }),
            getter: a => Object.defineProperty(a, 1, { get() { return 5; }, configurable: false }),
            open: a => { a.tag = 1; },
        };
        for (const make of [() => [1, 2, 3], () => [1.5, 2.5, 3.5], () => ["x", , {}]]) {
            for (const lock of Object.values(locked)) {
                const a = make();
                lock(a);
                try { a.length = 0; } catch (e) { out.push(e.name); }
                out.push(a.length);
            }
        }
        return out.join(" ");
        "#,
    );
    let row = "TypeError 3 TypeError 2 TypeError 2 0";
    assert_eq!(result, [row; 3].join(" "));
}

#[test]
fn integrity_levels_account_for_elements() {
    let result = eval_str(
        r#"
        const show = o => [Object.isSealed(o), Object.isFrozen(o), Object.isExtensible(o)]
            .map(Number).join("");
        const fixed = n => {
            const a = [1, 2];
            for (let i = 0; i < n; i++)
                Object.defineProperty(a, i, { configurable: false, writable: false });
            Object.defineProperty(a, "length", { writable: false });
            return Object.preventExtensions(a);
        };
        const lengthOnly = Object.seal([1]);
        Object.defineProperty(lengthOnly, "length", { writable: false });
        const out = [show(Object.preventExtensions([1])), show(Object.preventExtensions([,])),
            show(Object.seal([1])), show(lengthOnly), show(fixed(1)), show(fixed(2)),
            show(Object.preventExtensions(new Uint8Array(2))), show(Object.seal(new Uint8Array(0)))];
        // Elements stay configurable, so either level fails after preventing extensions.
        for (const change of [Object.seal, Object.freeze]) {
            const t = new Float64Array([4]);
            try { change(t); out.push("no throw"); } catch (e) { out.push(e.name, show(t)); }
            t[0] = 6;
            out.push(t[0]);
        }
        // A view that can change length refuses before anything else.
        const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
        for (const view of [new Uint8Array(buffer), new Uint8Array(buffer, 0, 2), new Uint8Array(buffer, 8)]) {
            const row = [Reflect.preventExtensions(view), Reflect.preventExtensions(new Proxy(view, {}))];
            for (const change of [Object.preventExtensions, Object.seal, Object.freeze])
                try { change(view); } catch (e) { row.push(e instanceof TypeError); }
            out.push(row.map(Number).join("") + show(view));
        }
        return out.join(" ");
        "#,
    );
    assert_eq!(
        result,
        "000 100 100 100 000 110 000 110 TypeError 000 6 TypeError 000 6 00111001 00111001 00111001"
    );
}

// Freezing makes data properties read-only. An accessor keeps its setter.
#[test]
fn assignment_runs_setters_on_frozen_objects() {
    let result = eval_str(
        r#"
        const out = [];
        const attempt = f => { try { f(); } catch (e) { out.push(e.name); } };
        class Counter { static total = 0; static set add(v) { state.sum += v; } }
        const state = { sum: 0 };
        class Child extends Counter {}
        Object.freeze(Counter); Object.freeze(Child);
        attempt(() => { Counter.add = 2; }); attempt(() => { Child.add = 3; });
        attempt(() => { Counter.total = 1; }); attempt(() => { Counter.name = ""; });
        out.push(state.sum);
        const setter = { configurable: true, set(v) { state.sum += v; } };
        const make = () => {
            const a = Object.defineProperty([1, 2], 1, setter);
            return Object.freeze(Object.defineProperty(a, "tag", setter));
        };
        const list = make();
        attempt(() => { list[1] = 10; }); attempt(() => { list.tag = 10; });
        attempt(() => { list[0] = 10; }); attempt(() => { list[5] = 10; });
        attempt(() => { list.length = 0; }); attempt(() => { list.copyWithin(1, 0, 1); });
        out.push(state.sum, list.length);
        return out.join(" ");
        "#,
    );
    assert_eq!(result, "TypeError TypeError 5 TypeError TypeError TypeError 26 2");
}

#[test]
fn assignment_finds_setters_on_any_kind_of_prototype() {
    let result = eval_str(
        r#"
        const out = [];
        for (const proto of [new Map, new Set, /a/, new ArrayBuffer(1), new Uint8Array(1),
                             Promise.resolve(), [], () => 1, {}]) {
            let got = 0;
            Object.defineProperty(proto, "x", { set(v) { got += v; } });
            Object.defineProperty(proto, "y", { value: 1 });
            const receivers = [Object.create(proto), Object.setPrototypeOf([], proto),
                               Object.setPrototypeOf(() => 1, proto)];
            for (const o of receivers) {
                o.x = 1;
                try { o.y = 2; } catch (e) { got += e instanceof TypeError ? 10 : 100; }
                if (Object.hasOwn(o, "x") || Object.hasOwn(o, "y")) got += 1000;
            }
            out.push(got);
        }
        return out.join(" ");
        "#,
    );
    assert_eq!(result, [33; 9].map(|n| n.to_string()).join(" "));
}

#[test]
fn typed_array_set_checks_the_bounds_of_resizable_views() {
    let result = eval_str(
        r#"
        const thrown = f => { try { f(); return "none"; } catch (e) { return e.name; } };
        const out = [];
        for (const TA of [Uint8Array, Int32Array, Float64Array, BigInt64Array]) {
            const n = TA.BYTES_PER_ELEMENT, one = TA === BigInt64Array ? 1n : 1;
            const buffer = new ArrayBuffer(n * 4, { maxByteLength: n * 4 });
            const view = new TA(buffer, 0, 4), full = new TA(4).fill(one);
            view.set(full.subarray(1), 1);
            out.push(view.join(""));
            buffer.resize(n);
            out.push(thrown(() => view.set(full)), thrown(() => full.set(view)));
            buffer.resize(n * 4);
            out.push(new TA(buffer).join(""));
        }
        return out.join(" ");
        "#,
    );
    assert_eq!(result, ["0111 TypeError TypeError 0000"; 4].join(" "));
}

#[test]
fn own_fields_of_built_in_objects_are_listed_and_serialized() {
    let result = eval_str(
        r#"
        class Table extends Map { b = [2]; constructor() { super([[1, 2]]); this.a = 1; } }
        const objects = [new Table, new Set([1]), /a/g, Promise.resolve(), new WeakMap, new WeakSet,
                         new ArrayBuffer(1), new WeakRef({}), new Uint8Array([7, 8])];
        const out = [];
        for (const o of objects) {
            if (!(o instanceof Table)) Object.assign(o, { b: [2], a: 1 });
            Object.defineProperty(o, "hidden", { value: 1 });
            Object.defineProperty(o, "live", { enumerable: true, get() { return this === o; } });
            o.skipped = undefined;
            const plain = { ...o };
            out.push(String(Object.keys(o)) === String(Object.keys(plain)) &&
                     String(Object.entries(o)) === String(Object.entries(plain)) &&
                     Object.values(o).length === Object.keys(o).length &&
                     JSON.stringify(o) === JSON.stringify(plain) &&
                     JSON.stringify([o], null, 1) === JSON.stringify([plain], null, 1) &&
                     JSON.stringify(o, (k, v) => v) === JSON.stringify(plain) &&
                     JSON.stringify(o, ["a", "0"]) === JSON.stringify(plain, ["a", "0"]));
        }
        out.push(JSON.stringify(objects[0]), JSON.stringify(objects[8]));
        const cycle = new Set; cycle.self = cycle;
        try { JSON.stringify(cycle); } catch (e) { out.push(e.name); }
        out.push(JSON.stringify([new Map([[1, 2]]), new Float64Array([1.5, NaN])]));
        return out.join(" ");
        "#,
    );
    let expected = r#"{"b":[2],"a":1,"live":true} {"0":7,"1":8,"b":[2],"a":1,"live":true} TypeError [{},{"0":1.5,"1":null}]"#;
    assert_eq!(result, format!("{}{expected}", "true ".repeat(9)));
}

#[test]
fn bigint_arrays_keep_their_elements() {
    let result = eval_str(
        r#"
        const thrown = f => { try { return f(); } catch (e) { return e.name; } };
        const out = [];
        for (const TA of [BigInt64Array, BigUint64Array]) {
            const a = new TA([3n, 1n, -1n]);
            out.push(a.toReversed().join(), a.join(), ((...x) => x.join()).apply(null, a),
                     Reflect.apply((...x) => typeof x[0], null, a),
                     thrown(() => Math.max.apply(null, a)), thrown(() => String.fromCharCode.apply(null, a)),
                     thrown(() => JSON.stringify(a)), JSON.stringify(a, (k, v) => typeof v === "bigint" ? `${v}` : v));
        }
        return out.join(" ");
        "#,
    );
    let expected = |last: &str| {
        format!(
            r#"{last},1,3 3,1,{last} 3,1,{last} bigint TypeError TypeError TypeError {{"0":"3","1":"1","2":"{last}"}}"#
        )
    };
    assert_eq!(result, format!("{} {}", expected("-1"), expected("18446744073709551615")));
}

// Freezing an array makes its elements read-only, for objects that inherit them too.
#[test]
fn assignment_respects_inherited_array_elements() {
    let result = eval_str(
        r#"
        const out = [];
        const frozen = () => Object.freeze([1, , 3]);
        const receivers = [
            proto => Object.create(proto), proto => Object.create(Object.create(proto)),
            proto => Object.setPrototypeOf([], proto), proto => Object.setPrototypeOf([, , , 4], proto),
            proto => Object.setPrototypeOf(() => 1, proto), proto => Object.setPrototypeOf(new Map, proto),
            proto => Object.setPrototypeOf(/a/, proto),
        ];
        for (const make of receivers) {
            let got = "";
            for (const key of [0, "2", 1, 7]) {
                const o = make(frozen());
                try { o[key] = 5; } catch (e) { got += e instanceof TypeError ? "T" : "?"; }
                got += Number(Object.hasOwn(o, key));
            }
            const o = make([1, , 3]);
            o[0] = 5; o[1] = 6;
            out.push(got + o[0] + o[1]);
        }
        // The nearest array decides, not a setter or a frozen array behind it.
        const set = v => out.push(v);
        for (const proto of [Object.create(null, { 0: { set }, length: { set } }), frozen()]) {
            const o = Object.create(Object.setPrototypeOf([1], proto));
            o[0] = 5; o.length = 6;
            out.push(Object.getOwnPropertyNames(o));
        }
        const list = Object.setPrototypeOf([9], frozen());
        for (const f of [() => list.push(1, 2), () => list.fill(8), () => Object.assign(list, [7, 7, 7])]) {
            try { f(); out.push("done"); } catch (e) { out.push(e.name); }
        }
        out.push(Reflect.set(list, 2, 5), list.length, list[0]);
        const re = Object.setPrototypeOf(/a/, new Proxy({}, { set: (_, key, v) => out.push(key + v) }));
        re.x = 5;
        out.push(Object.hasOwn(re, "x"));
        return out.join(" ");
        "#,
    );
    let kinds = ["T0T01156"; 7].join(" ");
    assert_eq!(result, format!("{kinds} 0,length 0,length TypeError done TypeError false 2 7 x5 false"));
}

// The engine creates `prototype` on the first read. Nothing else may show that it is missing.
#[test]
fn function_prototype_exists_before_the_first_read() {
    let result = eval_str(
        r#"
        "use strict";
        const describe = f => {
            const d = Object.getOwnPropertyDescriptor(f, "prototype");
            return d && [typeof d.value, d.writable, d.enumerable, d.configurable].join();
        };
        const attempt = f => { try { return f(); } catch (e) { return e.name; } };
        const checks = [
            f => Object.hasOwn(f, "prototype") && f.hasOwnProperty("prototype"),
            f => "prototype" in f && Reflect.has(f, "prototype") && "prototype" in Object.create(f),
            f => { f.x = 1; f[0] = 1; return Reflect.ownKeys(f); },
            f => { f.x = 1; f.prototype; return Object.getOwnPropertyNames(f); },
            f => { f.x = 1; return Object.keys(Object.getOwnPropertyDescriptors(Object.freeze(f))); },
            f => describe(f), f => describe(Object.freeze(f)), f => describe(Object.freeze(new Proxy(f, {}))),
            f => delete Object.freeze(f).prototype,
            f => [[], () => 1, new Map, /a/].every(o => Object.setPrototypeOf(o, f).prototype === f.prototype),
            f => Object.create(new Proxy(Object.freeze(f), {})).prototype === f.prototype,
            f => { const o = Object.create(f); o.prototype = 5; return Object.keys(o); },
            f => { const o = Object.create(Object.freeze(f)); o.prototype = 5; return Object.keys(o); },
            f => Reflect.set(Object.setPrototypeOf([], Object.freeze(f)), "prototype", 5),
            f => Reflect.ownKeys(new Proxy(f, { ownKeys: () => [] })),
        ];
        const kinds = [() => function f() {}, () => function* f() {}, () => async function* f() {},
                       () => (f => f), () => class { static x = 0; }];
        return kinds.map(make => checks.map(check => String(attempt(() => check(make())))).join(" ")).join("\n");
        "#,
    );
    let created = "true true 0,length,name,prototype,x length,name,prototype,x length,name,prototype,x \
        object,true,false,false object,false,false,false object,false,false,false TypeError true true \
        prototype TypeError false TypeError";
    let arrow = "false false 0,length,name,x length,name,x length,name,x \
        undefined undefined undefined true true true prototype prototype true ";
    let class = "true true 0,length,name,prototype,x length,name,prototype,x length,name,prototype,x \
        object,false,false,false object,false,false,false object,false,false,false TypeError true true \
        TypeError TypeError false TypeError";
    assert_eq!(result, [created, created, created, arrow, class].join("\n"));
}

// A prototype can be any object. Its own and inherited properties reach the derived object.
#[test]
fn built_in_objects_work_as_prototypes() {
    let result = eval_str(
        r#"
        "use strict";
        const attempt = f => { try { return f(); } catch (e) { return e.name; } };
        const out = [];
        for (const proto of [new Map, new Set, new WeakMap, new WeakSet, new WeakRef({}), /a/g,
                             Promise.resolve(), new ArrayBuffer(1)]) {
            const { constructor } = proto;
            proto.own = 1;
            Object.defineProperty(proto, "self", { get() { return this; } });
            out.push([Object.create(proto), Object.setPrototypeOf([], proto), Object.create(Object.create(proto))]
                .every(o => o.own === 1 && o.self === o && o.constructor === constructor &&
                       o.toString === proto.toString && o.missing === undefined));
        }
        out.push(attempt(() => Object.create(new Map).size), attempt(() => Object.create(/a/).flags));
        for (const freeze of [r => r, Object.freeze]) {
            const re = /a/g;
            re.exec("ba");
            const o = Object.create(freeze(re));
            out.push(o.lastIndex, attempt(() => (o.lastIndex = 7)),
                     Reflect.set(o, "lastIndex", 8), Object.hasOwn(o, "lastIndex"), re.lastIndex,
                     Object.getOwnPropertyDescriptor(re, "lastIndex").writable);
        }
        const chars = Object.setPrototypeOf([], Object("ab"));
        out.push(attempt(() => { chars[0] = 1; }), chars[0], (chars[2] = 5, chars[2]));
        return out.join(" ");
        "#,
    );
    let expected = "TypeError TypeError 2 7 true true 2 true 2 TypeError false false 2 false TypeError a 5";
    assert_eq!(result, format!("{}{expected}", "true ".repeat(8)));
}

// Functions do not store `name` and `length`, and typed arrays compute their size. An object that
// inherits from one reads the same values, or the error of the getter, as in Node 26.13.1.
#[test]
fn heirs_of_functions_and_typed_arrays_read_inherited_properties() {
    let result = eval_str(
        r#"
        "use strict";
        const attempt = f => { try { return f(); } catch (e) { return e.name; } };
        const heirs = [f => Object.create(f), f => Object.create(Object.create(f)), f => Object.setPrototypeOf(new Map, f)];
        const functions = [function plain(a, b) {}, x => x, async function later(a) {}, function* steps() {},
            async function* stream(a, b, c) {}, class Point { constructor(x) {} }, function rest(a, ...b) {}.bind(null)];
        const out = [];
        for (const f of [...functions, Math.max, Map]) {
            out.push(heirs.every(heir => heir(f).name === f.name && heir(f).length === f.length &&
                ["name", "length", "constructor", Symbol.toStringTag].every(key => heir(f)[key] === f[key])));
        }
        for (const f of functions) {
            out.push(attempt(() => { Object.create(f).name = 1; }), Reflect.set(Object.create(f), "length", 1));
        }
        class Base { constructor(x) {} static read() { return super.name + super.length; } }
        class Heir extends Base { static read() { return super.name + super.length; } }
        out.push(Base.read(), Heir.read(), delete Heir.name && delete Heir.length && Heir.name + Heir.length);
        out.push(delete Base.name && JSON.stringify(Heir.name), Object.hasOwn(Object.create(Base), "length"));
        const shadow = Object.create(Math.max); // A hardened intrinsic lets its heirs shadow it.
        shadow.name = "own";
        out.push(shadow.name, Object.setPrototypeOf(new Uint8Array(5), new Uint8Array(3)).byteLength);
        for (const array of [new Uint8Array(2), new (class extends Float64Array {})(1)]) {
            const heir = Object.create(array);
            out.push(attempt(() => heir.length), attempt(() => heir.byteLength),
                ...["length", "byteLength", "byteOffset", "buffer"].map(key => attempt(() => heir[key])),
                heir[0], heir[2], heir.BYTES_PER_ELEMENT, array.length, array.byteLength);
        }
        return out.join(" ");
        "#,
    );
    let sizes = "TypeError ".repeat(6);
    assert_eq!(result, format!("{}{}0 Base1 Base1 \"\" false own 5 {sizes}0  1 2 2 {sizes}0  8 1 8",
        "true ".repeat(9), "TypeError false ".repeat(7)));
}

// Async functions and generators inherit from their own prototypes. A cached read of an ordinary
// function must not give them its value.
#[test]
fn one_read_site_sees_the_prototype_of_each_kind_of_function() {
    let src = r#"
        const functions = [() => 1, async () => 1, function* () {}, class {}, async function* () {}, Math.max];
        const all = read => functions.map(read).join();
        const named = f => f.constructor.name;
        const tagged = f => String(f[Symbol.toStringTag]);
        const printed = f => Object.prototype.toString.call(f).slice(8, -1);
        const out = [];
        for (let i = 0; i < 2; i++) out.push(all(named), all(tagged), all(printed));
        out.push(others.map(printed).join());
        const add = (f, key, value) => Reflect.defineProperty(Object.getPrototypeOf(f), key, { value, configurable: true });
        // A read fills the cache of its site before each change.
        const reads = [f => f.a, f => f.b, f => f.c, f => f.d];
        if (reads.every((read, i) => add(functions[0], "abcd"[i], "F"))) {
            for (const [i, f] of [functions[1], functions[2], functions[4]].entries()) {
                out.push(all(reads[i]));
                add(f, "abc"[i], "H");
                out.push(all(reads[i]));
            }
            out.push(all(reads[3]));
            Object.setPrototypeOf(Object.getPrototypeOf(functions[1]), Object.create(Function.prototype, { d: { value: "P" } }));
            out.push(all(reads[3]));
        }
        globalThis.__out = out.join("|");
    "#;
    // The function with the same number in the other module is of another kind.
    let others = "globalThis.others = [async () => 1, () => 1, async function* () {}, async () => 1, () => 1];";
    let names = "Function,AsyncFunction,GeneratorFunction,Function,AsyncGeneratorFunction,Function";
    let tags = "undefined,AsyncFunction,GeneratorFunction,undefined,AsyncGeneratorFunction,undefined";
    let printed = "AsyncFunction,Function,AsyncGeneratorFunction,AsyncFunction,Function";
    let intrinsics = format!("{names}|{tags}|{names}|").repeat(2) + printed;
    for lockdown in [true, false] {
        let mut vm = Vm::new(VmConfig { lockdown, ..VmConfig::default() }).expect("vm");
        for src in [others, src] {
            let bc = compile_source(src, &CompileOptions::default()).expect("compile");
            vm.run_module(bc).expect("run");
        }
        let v = vm.get_global("__out");
        let result = unsafe { heap_string_to_rust(&vm.heap, v.as_ptr().unwrap()) };
        let inherited = "F,F,F,F,F,F";
        let added = format!(
            "|{inherited}|F,H,F,F,F,F|{inherited}|F,F,H,F,F,F|{inherited}|F,F,F,F,H,F|{inherited}|F,P,F,F,F,F"
        );
        assert_eq!(result, intrinsics.clone() + if lockdown { "" } else { &added });
    }
}

// Alternatives can use the same group name. The group that took part gives the value.
#[test]
fn regexp_alternatives_share_group_names() {
    let result = eval_str(
        r#"
        const out = [];
        const either = "(?:(?<n>a)|(?<n>b))", re = RegExp("(?<n>a)|(?<m>x)|(?<n>b)", "dg");
        for (const text of ["a", "b"]) {
            const { groups, indices } = /(?<n>a)|(?<m>x)|(?<n>b)/d.exec(text);
            out.push(Object.keys(groups), groups.n, indices.groups.n.join("-"));
        }
        out.push([..."ab".matchAll(re)].map(m => m.groups.n).join("+"));
        out.push("abx✓".replace(re, "[$<n>]"), "abx".replace(re, "[$<n>]"), "ab".replace(re, (...a) => a.at(-1).n + "!"));
        for (const text of ["aa", "bb", "ab"]) out.push(RegExp(`^${either}\\k<n>$`).test(text));
        out.push(RegExp(`^(?:${either}\\k<n>)*$`).exec("bbaa").groups.n, RegExp(`(?<=\\k<n>${either})x`).test("bbx"));
        for (const [source, flags] of ["(?<n>a)(?<n>b)", "(?<n>a(?<n>b))", `${either}(?<n>c)`, `(?<n>c)${either}`,
                "(?=(?<n>a))(?<n>b)", "(?:(?<n>a)|b)(?:(?<n>c)|d)", "(?<n>a)|(?<m>b)(?<n>c)"].flatMap(s => ["", "u", "v"].map(f => [s, f]))) {
            const error = make => { try { make(); return "ok"; } catch (e) { return e.name; } };
            out.push(error(() => RegExp(source, flags)));
        }
        // A reference needs a group, or matches `k` if the pattern has no named groups at all.
        for (const source of ["\\k<n>", "\\k", "\\k<", "(?<m>k)\\k<n>", "\\k<(?<n>k)", "(?<n>k)\\k", "\\k<n>(?<n>k)"])
            for (const flags of ["", "u"]) {
                try { out.push(RegExp(source, flags).exec("k<n>")?.[0]); } catch (e) { out.push(e.name); }
            }
        return out.join(" ");
        "#,
    );
    let errors = "SyntaxError ".repeat(18);
    let expected = "n,m a 0-1 n,m b 0-1 a+b [a][b][]✓ [a][b][] a!b! true true false a true ";
    assert_eq!(result, format!("{expected}{errors}ok ok ok \
        k<n> SyntaxError k SyntaxError k< SyntaxError {}k k", "SyntaxError ".repeat(6)));
}
