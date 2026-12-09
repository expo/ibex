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
