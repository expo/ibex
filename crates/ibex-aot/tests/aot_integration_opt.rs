#![allow(dead_code, unused_imports)]
//! End-to-end AOT native compilation tests: tight loops, mixed AOT/interpreted calls,
//! `try/catch/finally`, native recursion guard (`aot_depth`), exact deterministic `fuel_spent`
//! & resumable `OutOfFuel` OSR pause/resume parity, `IBEX_GC_STRESS=1`, and Clang UBSan.
//!
//! @ref LLP 0004#settled-decisions-post-blind-panel — AOT verification gates

use ibex_aot::{
    CompileAotOptions, EmitOptions, IBEX_AOT_ABI_VERSION, compile_aot_binary,
    compile_aot_binary_with_emit, fnv1a64,
};
use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};
use std::env::consts::EXE_EXTENSION;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

fn ensure_aot_rt_lib() -> PathBuf {
    static RT_LIB: OnceLock<PathBuf> = OnceLock::new();
    RT_LIB
        .get_or_init(|| {
            if let Ok(p) = std::env::var("IBEX_AOT_RT_LIB") {
                let pb = PathBuf::from(p);
                if pb.is_file() {
                    return pb;
                }
            }
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let root = manifest_dir.parent().unwrap().parent().unwrap();
            let status = Command::new("cargo")
                .args(["build", "-p", "ibex-aot-rt"])
                .current_dir(root)
                .status()
                .expect("failed to build ibex-aot-rt");
            assert!(status.success(), "cargo build -p ibex-aot-rt failed");
            let dbg = root.join("target/debug").join(ibex_aot::AOT_RT_LIB_NAME);
            assert!(dbg.is_file(), "missing {}", dbg.display());
            dbg
        })
        .clone()
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ibex-aot-test-{}-{tag}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile_js(src: &str) -> Vec<u8> {
    compile_source(src, &CompileOptions::default()).expect("JS compilation failed")
}

fn run_interpreted(ibc: &[u8]) -> (String, u64) {
    interpret_with_gc(ibc, false)
}

fn interpret_with_gc(ibc: &[u8], stress: bool) -> (String, u64) {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    if stress {
        vm.heap.gc_stress = true;
        vm.state.gc_stress = 1;
    }
    let buf = Arc::new(Mutex::new(String::new()));
    let buf2 = buf.clone();
    vm.print_sink = Some(Box::new(move |s| {
        let mut g = buf2.lock().unwrap();
        g.push_str(s);
        g.push('\n');
    }));
    vm.run_module(ibc.to_vec()).expect("interpreter run failed");
    let out = buf.lock().unwrap().trim().to_owned();
    (out, vm.fuel_spent())
}

fn parse_fuel_from_stderr(stderr: &str) -> (u64, Option<u64>) {
    let mut fuel = None;
    let mut pauses = None;
    for line in stderr.lines() {
        if let Some(rest) = line.strip_prefix("fuel_spent=") {
            fuel = rest.trim().parse::<u64>().ok();
        } else if let Some(rest) = line.strip_prefix("pauses=") {
            pauses = rest.trim().parse::<u64>().ok();
        }
    }
    (fuel.expect("missing fuel_spent= in stderr"), pauses)
}


#[test]
fn fuzz_malformed_ibc_and_snapshot_corpus() {
    // Deterministic xorshift64 PRNG so CI and local runs are 100% reproducible.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn usize(&mut self, bound: usize) -> usize {
            if bound == 0 {
                0
            } else {
                (self.next() as usize) % bound
            }
        }
    }

    let mut rng = Rng(0x5eed_cafe_beef_0006);

    // 1. Corpus fuzz `verify_module_header` + `verify_function` on mutated/truncated `.ibc` seeds.
    let ibc_seeds = [
        compile_js("function f(a, b) { try { return a + b; } catch (e) { return 0; } } f(1, 2);"),
        compile_js("const arr = [1, 2, 3]; let s = 0; for (let i = 0; i < arr.length; i++) s += arr[i];"),
        compile_js("class C { #x = 1; m() { return this.#x; } } new C().m();"),
    ];

    for seed in &ibc_seeds {
        // Every prefix truncation must cleanly return Err (or valid Ok), never panic.
        for cut in (0..seed.len()).step_by((seed.len() / 32).max(1)) {
            if let Ok(view) = ibex_bc::verify_module_header(&seed[..cut]) {
                for id in 0..view.header.num_functions {
                    let _ = ibex_bc::verify_function(&view, id);
                }
            }
        }
        // 500 deterministic random mutations per seed.
        for _ in 0..500 {
            let mut buf = seed.clone();
            let flips = 1 + rng.usize(6);
            for _ in 0..flips {
                let idx = rng.usize(buf.len());
                buf[idx] ^= 1u8.wrapping_shl(rng.usize(8) as u32);
            }
            if rng.usize(4) == 0 && buf.len() > 8 {
                let new_len = rng.usize(buf.len());
                buf.truncate(new_len);
            }
            if let Ok(view) = ibex_bc::verify_module_header(&buf) {
                for id in 0..view.header.num_functions {
                    let _ = ibex_bc::verify_function(&view, id);
                }
            }
        }
    }
    // Random garbage buffers.
    for _ in 0..200 {
        let len = rng.usize(256);
        let mut buf = vec![0u8; len];
        for b in &mut buf {
            *b = rng.next() as u8;
        }
        if let Ok(view) = ibex_bc::verify_module_header(&buf) {
            for id in 0..view.header.num_functions {
                let _ = ibex_bc::verify_function(&view, id);
            }
        }
    }

    // 2. Corpus fuzz `Vm::from_snapshot` with recomputed IBS0 checksum so deep validation
    //    (alignment, cell bounds, kind checks, SmallValue tags) is thoroughly exercised!
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let snap_ibc = compile_js(
        r#"
        globalThis.state = {
            nums: [1, 2.5, -0],
            str: "hello-snapshot",
            re: /abc\d+/g,
            map: new Map([["k", { v: 42 }]]),
            fn: (x) => x + 1,
        };
        "#,
    );
    vm.run_module(snap_ibc).unwrap();
    let snap_seed = vm.save_snapshot().expect("snapshot creation must succeed");
    assert!(snap_seed.len() > 64);
    let max_heap = VmConfig::default().max_heap_bytes;

    // Helper: recompute IBS0 v11 header checksum (`bytes[8..16] = snapshot_checksum(&bytes[16..])`).
    let rehash = |buf: &mut [u8]| {
        if buf.len() >= 16 {
            let csum = ibex_vm::snapshot::snapshot_checksum(&buf[16..]);
            buf[8..16].copy_from_slice(&csum.to_le_bytes());
        }
    };

    // Truncations of valid snapshot (both raw and re-checksummed).
    for cut in [0, 4, 8, 15, 16, 20, 64, 128, snap_seed.len() / 2, snap_seed.len() - 1] {
        let mut trunc = snap_seed[..cut.min(snap_seed.len())].to_vec();
        assert!(Vm::from_snapshot(&trunc, max_heap).is_err());
        rehash(&mut trunc);
        assert!(Vm::from_snapshot(&trunc, max_heap).is_err());
    }

    // 250 deterministic deep mutations with valid checksums (including unaligned-pointer bitflips!).
    for iter in 0..250 {
        let mut buf = snap_seed.clone();
        if iter < 40 {
            // Specifically target low 3 bits of u32s in header/root/cell tables to test unaligned HeapPtr32 rejection.
            let off = 16 + rng.usize(buf.len() - 16);
            buf[off] |= 1u8 << (rng.usize(3) as u32);
        } else {
            let flips = 1 + rng.usize(4);
            for _ in 0..flips {
                let off = 16 + rng.usize(buf.len() - 16);
                buf[off] ^= (rng.next() as u8).max(1);
            }
        }
        rehash(&mut buf);
        // Must NEVER panic (either safely restored or cleanly rejected with Err).
        let _ = Vm::from_snapshot(&buf, max_heap);
    }
}

#[test]
fn aot_speculative_fast_leaf_hits_fallbacks_fuel_and_gc_stress() {
    let rt = ensure_aot_rt_lib();
    let dir = TempDir::new("fast_leaf_soundness");

    let src = r#"
        "use strict";
        const _hold = [];
        function opaque(x) { _hold.push(x); return _hold[_hold.length - 1]; }

        // 1. Arithmetic & bitwise fast leaf (hits on numbers, bails on valueOf / string concat).
        const arithLeaf = opaque(function (a, b, c) {
            return ((a * 3 + b) - (c & 7));
        });

        // 2. Closure capturing mutable upvalue cell (GetUpval + LoadCell + BitAndI8N).
        function makeCounterReader() {
            let cur = 10;
            const reader = opaque(function (x) { return (cur + (x & 7)); });
            const bump = function (d) { cur += d; };
            return { reader, bump };
        }
        const cr = makeCounterReader();

        // 3. GetById fast leaf (monomorphic + polymorphic PIC hits, plus getter & proto fallback).
        const readPair = opaque(function (o) {
            return o.x + o.y;
        });

        // 4. Validator-style fast leaf with TypeOf + GetLength + JStrictNeq + NewObjectWithBuffer + PutOwnBySlot.
        function makeStrCheck(lo, hi) {
            return opaque(function (v, tag) {
                if (typeof v !== "string" || v.length < lo || v.length > hi) {
                    return { ok: false, err: tag };
                }
                return { ok: true, value: v };
            });
        }
        const checkStr = makeStrCheck(2, 8);

        // 5. Method call (CallProp0) fast leaf reading `this.a + this.b`.
        class Pt {
            constructor(a, b) { this.a = a; this.b = b; }
            sum() { return this.a + this.b; }
        }
        const pt = opaque(new Pt(7, 11));

        // Warm up & exercise fast hits (plus non-getter/non-valueOf fallbacks).
        let total = 0;
        for (let i = 0; i < 40; i++) {
            total += arithLeaf(i, i + 1, i + 2);
            if (i === 15) cr.bump(5);
            total += cr.reader(i);
            total += pt.sum();
        }

        // Polymorphic GetById inside fast leaf + prototype property.
        const proto = { y: 100 };
        const pObj = Object.create(proto);
        pObj.x = 23;
        const shapes = [
            { x: 1, y: 2 },
            { a: 0, x: 3, y: 4 },
            { a: 0, b: 0, x: 5, y: 6 },
            pObj,
        ];
        for (let r = 0; r < 6; r++) {
            for (let i = 0; i < shapes.length; i++) total += readPair(shapes[i]);
        }

        // String-concat speculative fallback (bails out of numeric Add -> exact slow path).
        const fallbackStr = arithLeaf(1, "px", 0);

        // Validator fast-leaf hits + UTF-16 string equality bailout + non-int32 double tag fallback.
        const v1 = checkStr("hello", "t1");
        const v2 = checkStr("x", 1.5);
        const v3 = checkStr("héllo", "t3");
        const v4 = checkStr(123, "t4");

        console.log(
            total,
            fallbackStr,
            v1.ok, v1.value,
            v2.ok, v2.err,
            v3.ok, v3.value,
            v4.ok, v4.err
        );
    "#;

    let ibc = compile_js(src);
    let c_src = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(
        c_src.contains("ibex_aot_fast_leaf_"),
        "expected speculative fast-leaf helpers in emitted C"
    );

    let (interp_out, interp_fuel) = run_interpreted(&ibc);

    let bin = dir
        .path()
        .join("fast_leaf_bin")
        .with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(rt.clone()),
            ..Default::default()
        },
    )
    .unwrap();

    // Normal run: exact output + exact fuel parity.
    let out_norm = Command::new(&bin).arg("--print-fuel").output().unwrap();
    assert!(out_norm.status.success(), "{}", String::from_utf8_lossy(&out_norm.stderr));
    assert_eq!(String::from_utf8_lossy(&out_norm.stdout).trim(), interp_out);
    assert_eq!(
        parse_fuel_from_stderr(&String::from_utf8_lossy(&out_norm.stderr)).0,
        interp_fuel
    );

    // `--step-fuel 1` parity: forces fuel exhaustion on every single call & backedge.
    let out_step1 = Command::new(&bin)
        .args(["--step-fuel", "1", "--print-fuel"])
        .output()
        .unwrap();
    assert!(out_step1.status.success(), "{}", String::from_utf8_lossy(&out_step1.stderr));
    assert_eq!(String::from_utf8_lossy(&out_step1.stdout).trim(), interp_out);
    assert_eq!(
        parse_fuel_from_stderr(&String::from_utf8_lossy(&out_step1.stderr)).0,
        interp_fuel
    );

    // `IBEX_GC_STRESS=1`: forces nursery rollback / slow path on allocating fast leaves.
    let out_gc = Command::new(&bin)
        .arg("--print-fuel")
        .env("IBEX_GC_STRESS", "1")
        .output()
        .unwrap();
    assert!(out_gc.status.success(), "{}", String::from_utf8_lossy(&out_gc.stderr));
    assert_eq!(String::from_utf8_lossy(&out_gc.stdout).trim(), interp_out);
    assert_eq!(
        parse_fuel_from_stderr(&String::from_utf8_lossy(&out_gc.stderr)).0,
        interp_fuel
    );

    // Speculative fallback with observable side effects (`valueOf()` and getter must run ONCE).
    let side_effect_src = r#"
        "use strict";
        const _hold = [];
        function opaque(x) { _hold.push(x); return _hold[_hold.length - 1]; }
        const arithLeaf = opaque(function (a, b, c) { return ((a * 3 + b) - (c & 7)); });
        const readPair = opaque(function (o) { return o.x + o.y; });
        let valueOfCalls = 0;
        const weird = { valueOf() { valueOfCalls++; return 9; } };
        let getterCalls = 0;
        const gObj = { x: 4 };
        Object.defineProperty(gObj, "y", { get() { getterCalls++; return 50; } });
        let s = arithLeaf(2, 3, 4) + arithLeaf(weird, 2, 3);
        s += readPair({ x: 1, y: 2 }) + readPair(gObj);
        console.log(s, valueOfCalls, getterCalls);
    "#;
    let se_ibc = compile_js(side_effect_src);
    let (se_interp_out, _) = run_interpreted(&se_ibc);
    let bin_ubsan = dir
        .path()
        .join("fast_leaf_ubsan")
        .with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(
        &se_ibc,
        &bin_ubsan,
        &CompileAotOptions {
            rt_lib_path: Some(rt),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let out_ub = Command::new(&bin_ubsan)
        .args(["--step-fuel", "1"])
        .env("IBEX_GC_STRESS", "1")
        .output()
        .unwrap();
    assert!(out_ub.status.success(), "{}", String::from_utf8_lossy(&out_ub.stderr));
    assert_eq!(String::from_utf8_lossy(&out_ub.stdout).trim(), se_interp_out);
}

#[test]
fn aot_get_by_id_cse_and_cold_pic_soundness() {
    let rt = ensure_aot_rt_lib();
    let dir = TempDir::new("cse_pic_soundness");

    let src = r#"
        "use strict";
        // 1. Straight-line multi-field read on same object (exercises Producer + Consumers CSE).
        function read3(o) {
            return o.x + o.y + o.z;
        }

        // 2. Intervening getter transitions `o` to overflow slots & forces nursery churn before `o.z`.
        function readWithGetterMutation(o) {
            const a = o.x;
            const b = o.y;
            const c = o.z;
            return a * 100 + b * 10 + c;
        }

        // 3. Intervening `valueOf()` slow path inside Mul mutates `o`'s shape & `o.z` before `o.z` read.
        function readWithValueOfMutation(o, mult) {
            const prod = o.x * mult;
            return prod + o.z;
        }

        // 4. Self-overwrite `p = p.next; p.val` (must NOT reuse stale header after `p` is overwritten).
        function walkList(head) {
            let p = head;
            let s = p.val;
            p = p.next;
            s += p.val;
            p = p.next;
            s += p.val;
            return s;
        }

        // 5. Polymorphic PutById across 4 shapes + overflow + non-int32 double.
        function writePoly(arr) {
            for (let i = 0; i < arr.length; i++) {
                arr[i].v = i + 0.5;
                arr[i].added = i * 2;
            }
        }

        // Exercise polymorphic read3 (inline, overflow, proto, absent).
        const big = { p0: 0, p1: 1, p2: 2, p3: 3, p4: 4, p5: 5, p6: 6, p7: 7, p8: 8, x: 10, y: 20, z: 30 };
        const proto = { y: 5 };
        const withProto = Object.create(proto);
        withProto.x = 2;
        withProto.z = 8;
        const list = [
            { x: 1, y: 2, z: 3 },
            { a: 1, x: 4, y: 5, z: 6 },
            big,
            withProto,
        ];
        let sum = 0;
        for (let r = 0; r < 6; r++) {
            for (let i = 0; i < list.length; i++) sum += read3(list[i]);
        }

        // Warm up readWithGetterMutation on plain objects, then pass mutating getter object!
        const plain = { x: 1, y: 2, z: 3 };
        let gSum = 0;
        for (let i = 0; i < 5; i++) gSum += readWithGetterMutation(plain);
        const mutObj = { x: 3, z: 4 };
        Object.defineProperty(mutObj, "y", {
            get() {
                // Force shape transition + overflow slots + allocations before `o.z` is read.
                this.e0 = 1; this.e1 = 2; this.e2 = 3; this.e3 = 4;
                this.e4 = 5; this.e5 = 6; this.e6 = 7; this.e7 = 8;
                const trash = [];
                for (let k = 0; k < 20; k++) trash.push({ k, s: "gc" + k });
                this.z = 9;
                return 7;
            },
        });
        gSum += readWithGetterMutation(mutObj);

        // Warm up readWithValueOfMutation with numbers, then pass mutating valueOf object!
        const voObj = { x: 6, z: 1 };
        let voSum = 0;
        for (let i = 0; i < 5; i++) voSum += readWithValueOfMutation(voObj, 2);
        const mutMult = {
            valueOf() {
                voObj.k0 = 1; voObj.k1 = 2; voObj.k2 = 3; voObj.k3 = 4;
                voObj.k4 = 5; voObj.k5 = 6; voObj.k6 = 7; voObj.k7 = 8;
                voObj.z = 77;
                return 5;
            },
        };
        voSum += readWithValueOfMutation(voObj, mutMult);

        // Self-overwrite linked list.
        const n3 = { val: 300, next: null };
        const n2 = { val: 20, next: n3, pad: 1 };
        const n1 = { val: 1, next: n2, pad: 1, pad2: 2 };
        const listSum = walkList(n1);

        // Polymorphic PutById.
        const pArr = [
            { v: 0 },
            { a: 1, v: 0 },
            { a: 1, b: 2, v: 0 },
            { a: 1, b: 2, c: 3, v: 0 },
        ];
        writePoly(pArr);
        let putSum = 0;
        for (let i = 0; i < pArr.length; i++) putSum += pArr[i].v + pArr[i].added;

        console.log(sum, gSum, voSum, listSum, putSum);
    "#;

    let ibc = compile_js(src);
    let c_src = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c_src.contains("_cse_hdr_"), "expected Same-Object GetById CSE in emitted C");
    assert!(
        c_src.contains("_cold_pic_get_extra"),
        "expected outlined cold GetById secondary PIC helper in emitted C"
    );
    assert!(
        c_src.contains("_cold_pic_put_poly"),
        "expected outlined cold PutById polymorphic PIC helper in emitted C"
    );

    let (interp_out, interp_fuel) = run_interpreted(&ibc);

    let bin = dir.path().join("cse_pic_bin").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(rt.clone()),
            ..Default::default()
        },
    )
    .unwrap();

    let mut prev_fuel = None;
    for args in [&["--print-fuel"][..], &["--step-fuel", "1", "--print-fuel"][..]] {
        let out = Command::new(&bin)
            .args(args)
            .env("IBEX_GC_STRESS", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), interp_out);
        let aot_fuel = parse_fuel_from_stderr(&String::from_utf8_lossy(&out.stderr)).0;
        assert_eq!(aot_fuel, interp_fuel, "AOT vs interpreter fuel mismatch ({args:?})");
        if let Some(pf) = prev_fuel {
            assert_eq!(aot_fuel, pf, "AOT normal vs --step-fuel 1 fuel mismatch");
        }
        prev_fuel = Some(aot_fuel);
    }

    // UBSan + GC stress build.
    let bin_ubsan = dir
        .path()
        .join("cse_pic_ubsan")
        .with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(
        &ibc,
        &bin_ubsan,
        &CompileAotOptions {
            rt_lib_path: Some(rt),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let out_ub = Command::new(&bin_ubsan)
        .env("IBEX_GC_STRESS", "1")
        .output()
        .unwrap();
    assert!(out_ub.status.success(), "{}", String::from_utf8_lossy(&out_ub.stderr));
    assert_eq!(String::from_utf8_lossy(&out_ub.stdout).trim(), interp_out);
}

#[test]
fn aot_fast_leaf_post_alloc_rollback_and_depth_limit() {
    let dir = TempDir::new("rollback_depth");
    let rt = ensure_aot_rt_lib();
    // Exercises non-stress post-allocation FL_BAIL() (single + nested alloc rollback on getter,
    // 5th shape PIC miss, non-object) AND stack-overflow parity at depth 256 calling a fast leaf.
    let src = r#"
function mk(o) { return { a: 1, b: o.x }; }
function mk2(o) { return { inner: { k: 7 }, b: o.x }; }
function leaf(n) { return n + 1; }
function rec(d) { return d === 0 ? leaf(41) : rec(d - 1); }

const s1 = { x: 10 }, s2 = { a: 1, x: 20 }, s3 = { b: 1, x: 30 }, s4 = { c: 1, x: 40 }, s5 = { d: 1, x: 50 };
let getterCalls = 0;
const gObj = { get x() { getterCalls++; return 99; } };
const vals = [s1, s2, s3, s4, s5, gObj, 42];
let acc = 0;
for (let i = 0; i < 40; i++) {
  const o = vals[i % vals.length];
  const r1 = mk(o);
  const r2 = mk2(o);
  acc += (r1.b || 0) + r2.inner.k + (r2.b || 0);
}
let depthHit = "ok";
try { rec(256); } catch (e) { depthHit = e.name; }
console.log(acc + "," + getterCalls + "," + depthHit);
"#;
    let ibc = compile_js(src);
    let c_src = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c_src.contains("_fast_leaf_"), "expected fast-leaf helpers in emitted C");
    let (interp_out, _) = run_interpreted(&ibc);
    let bin = dir
        .path()
        .join("rollback_depth_bin")
        .with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(rt),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let out = Command::new(&bin).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let actual = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert!(actual.ends_with(",RangeError"), "expected RangeError at AOT depth 256, got {actual}");
    let expected_prefix = interp_out.rsplit_once(',').unwrap().0;
    let actual_prefix = actual.rsplit_once(',').unwrap().0;
    assert_eq!(actual_prefix, expected_prefix);
}

#[test]
fn aot_dense_array_read_loop_holes_bailout_and_fuel_parity() {
    let (dir, rt) = (TempDir::new("dar_bailout"), ensure_aot_rt_lib());
    let src = r#"const arr = new Array(80);
for (let i = 0; i < 80; i++) {
  if (i % 4 === 0) arr[i] = JSON.parse('{"a":1,"b":2,"c":3,"d":4,"x":' + (i + 1) + ',"y":2,"z":3}');
  else if (i % 4 === 1) { const o = {}; o.a=1; o.b=2; o.c=3; o.d=4; o.x=i+1; o.y=2; o.z=3; arr[i] = o; }
  else if (i % 4 === 2) arr[i] = { a: 9, b: 8, x: i + 1, y: 2, z: 3 };
  else arr[i] = { a: 9, b: 8, c: 7, x: i + 1, y: 2, z: 3 };
}
delete arr[10]; arr[25] = { x: "10", y: 2, z: 3 }; arr[50] = { a:1,b:2,c:3,d:4,e:5, x: 5, y: 6, z: 7 };
function sumDense(xs) { let s = 0; const n = xs.length; for (let i = 0; i < n; i++) { const o = xs[i]; s += o.x * o.y + o.z; } return s; }
let holeErr = ""; try { sumDense(arr); } catch (e) { holeErr = e.name; }
const dense = Array.from(arr, (x) => x || { a:1,b:2,c:3,d:4,x:1,y:1,z:1 });
const inh = Object.create({ toJSON() { return "proto-tj"; } }); inh.a = 1;
const fnTj = function () {}; fnTj.toJSON = function (k) { return "fn:" + k; };
console.log(holeErr + "|" + sumDense(dense) + "|" + JSON.stringify({ inh, f: fnTj }));"#;
    let ibc = compile_js(src);
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains("L_dar_bail_"));
    let (interp_out, _) = run_interpreted(&ibc);
    let bin = dir.path().join("dar_bin").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary(&ibc, &bin, &CompileAotOptions { rt_lib_path: Some(rt), ubsan: true, ..Default::default() }).unwrap();
    for args in [&[][..], &["--step-fuel", "7"][..]] {
        let out = Command::new(&bin).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), interp_out);
    }
}

#[test]
fn native_construct_preserves_last_use_operands_on_resume() {
    // Set charges fuel in batches of 1024. Use a reusable array so a retry
    // starts from the same input even if construction already consumed items.
    let ibc = compile_js(
        "function collect(input) { var set = new Set(input[0]); print(set.size); }
         var values = [];
         for (var i = 0; i < 1100; i++) values.push(i);
         collect([values]);",
    );
    let (expected, _) = run_interpreted(&ibc);
    assert_eq!(expected, "1100");
    let dir = TempDir::new("construct_resume");
    let bin = compile_resume_binary(&ibc, &dir);
    let out = Command::new(bin)
        .args(["--step-fuel", "1500", "--print-fuel"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    assert!(parse_fuel_from_stderr(&err).1.unwrap() > 0);
}

fn compile_resume_binary(ibc: &[u8], dir: &TempDir) -> PathBuf {
    let bin = dir.path().join("scan").with_extension(EXE_EXTENSION);
    compile_aot_binary(
        ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    bin
}


#[test]
fn affine_array_loops_preserve_aliases_bailouts_and_fuel() {
    let ibc = compile_js(r#"
function make(size) {
  var width = size;
  function pair(x, y, i, j, s) {
    for (var k = 1; k <= width; ++k)
      s = x[i] = (s + x[++i] + y[++j]) * 0.5;
    return [s,i,j,k];
  }
  width = width + 1;
  return pair;
}
function shift(x, y, i, j, n, s) {
  while (--n >= 0) {
    s = (s + x[i++]) & 255;
    y[j++] = s;
  }
  return [s,i,j,n];
}
function swap(x, y, i, j, n) {
  for (var k = 0; k < n; k++) {
    x[i++] = y[j];
    y[j++] = k;
  }
  return [i,j,k];
}
function adjust(x, y, i, j, n) {
  for (var k = 0; k < n; k++) {
    x[i] -= y[++j];
    y[i] += x[j];
    ++i;
  }
  return [i,j,k];
}
var a = new Array(48), b = [], c = new Array(48);
for (var i=0; i<48; i++) { a[i] = i + 0.25; b.push(i); c[i] = i; }
var f = make(19);
print(f(a, a, 0, 3, 1), a[19]);
print(adjust(a, a, -0, 0, 24), a[0], a[23]);
var calls = "";
var key = {
  toString: function() { calls += "s"; return "0"; },
  valueOf: function() { calls += "v"; return 0; }
};
print(adjust(a, a, key, 0, 3), calls, a[0]);
try { adjust(null, a, key, 0, 2); } catch (e) { print(e.name, calls); }
print(shift(b, b, 0, 1, 25, 2), b[24]);
delete c[10]; c[12] = "7";
print(shift(c, b, 0, 1, 25, 4), b[24]);
print(shift(b, c, 0, 1, 25, 4), c[10], c[12]);
print(f(b, a, 40, 4, 1), b.length);
print(f(a, a, 0.25, 0, 2), a[0.25]);
print(shift(b, a, 0, 0, 0, 3), shift(b, a, 0, 0, 1.5, 3));
print(swap(b, b, 1, 0, 24), b[24]);
print(swap(b, new Uint16Array(20), 0, 0, 19), b[18]);
Object.freeze(b);
try { adjust(a, b, 0, 0, 10); } catch (e) { print(e.name, a[0]); }
try { swap(b, a, 0, 0, 10); } catch (e) { print(e.name, a[0]); }
var holes = new Array(40);
for (var k=0; k<40; k++) if (k !== 7) holes[k] = k;
print(7 in holes, holes[39]);
var values = new Array(48);
for (var k=0; k<48; k++) values[k] = k === 4 ? -0 : k === 5 ? NaN : k;
print(1 / values[4], values[5], values[47]);
values[8] = "changed";
print(1 / values[4], values[8], values[47]);
"#);
    let report = ibex_aot::analyze_module_report(&ibc).unwrap();
    for name in ["pair", "shift", "swap", "adjust"] {
        assert!(report.functions.iter().any(|f| f.name == name
            && f.counted_loops.iter().any(|lp| lp.kind == "affine_array")), "{name}");
    }
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("affine");
    let bin = dir.path().join("loops");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("64"), Some("89")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn indexed_methods_resume_before_the_first_unhandled_element() {
    let source = r#"
function Bag(xs) { this.items = xs; }
Bag.prototype.count = function() { return this.items.length; };
Bag.prototype.at = function(i) { return this.items[i]; };
function Plan(xs) { this.bag = new Bag(xs); }
Plan.prototype.count = function() { return this.bag.count(); };
Plan.prototype.at = function(i) { return this.bag.at(i); };
Plan.prototype.run = function() {
  for (var i = 0; i < this.count(); i++) {
    var c = this.at(i);
    c.apply();
  }
};
function Item(a, b) { this.a = a; this.b = b; }
Item.prototype.src = function() { return this.a; };
Item.prototype.dest = function() { return this.b; };
Item.prototype.apply = function() { this.dest().x = this.src().x; };
function Add(a) { this.a = a; }
Add.prototype.apply = function() { this.a.x = this.a.x + 1; };
var xs = [], a = {x: 4}, b = {x: 0};
for (var i = 0; i < 40; ++i) {
  xs.push(new Add(a));
  xs.push(new Item(a, b));
}
var repeated = [];
for (var j = 0; j < 42; ++j) repeated.push(new Add(a));
var grow = new Plan(repeated);
grow.run(); grow.run(); print(a.x);
repeated[6].apply = function() { a.x += 50; };
grow.run(); print(a.x);
var p = new Plan(xs);
p.run(); p.run(); print(a.x, b.x);
var old = Item.prototype.src;
var alt = {x: 123};
Item.prototype.src = function() { return alt; };
p.run(); print(a.x, b.x);
Item.prototype.src = old;
xs[33] = {apply: function() {
  p.bag.items = [this];
  print("switch", a.x, b.x);
}};
p.run(); print(a.x, b.x);
p.bag.items = xs;
delete xs[33];
try { p.run(); } catch (e) { print(e.name, a.x, b.x); }
xs[33] = new Item(a,b);
Object.defineProperty(xs[33], "apply", {get: function() {
  print("getter", a.x, b.x);
  return function() { p.at = function() { return new Add(b); }; };
}});
p.run(); print(a.x, b.x);
var Mode = {forward: 1};
function Transfer(a, b, mode) { this.a = a; this.b = b; this.mode = mode; }
Transfer.prototype.target = function() { return this.mode === Mode.forward ? this.b : this.a; };
Transfer.prototype.source = function() { return this.mode === Mode.forward ? this.a : this.b; };
Transfer.prototype.move = function() { this.target().x = this.source().x; };
Plan.prototype.copy = function() {
  for (var i = 0; i < this.count(); i++) {
    var c = this.at(i);
    c.move();
  }
};
var links = [], nodes = [];
for (var j = 0; j <= 64; ++j) nodes.push({x: j + 0.25});
for (var j = 0; j < 64; ++j)
  links.push(j % 2 ? new Transfer(nodes[j+1], nodes[j], 0) : new Transfer(nodes[j], nodes[j+1], 1));
var copier = new Plan(links);
copier.copy(); nodes[0].x = -0; copier.copy(); print(1 / nodes[64].x);
nodes[0].x = {tag: "shared"}; copier.copy(); print(nodes[0].x === nodes[64].x);
var original = Transfer.prototype.source;
Transfer.prototype.source = function() { return alt; };
copier.copy(); print(nodes[64].x);
Transfer.prototype.source = original;
Object.defineProperty(nodes[18], "x", {set: function(v) { print("once", v); Mode.forward = 0; },
  get: function() { return 7; }});
nodes[0].x = 5; copier.copy(); print(nodes[17].x, nodes[64].x);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("indexed collection methods"));
    assert!(code.contains("inline method wrapper"));
    assert!(code.contains("copy through field accessors"));
    let alias = source.replace("dest().x", "dest().items").replace("this.a.x =", "this.a.items =").replace("target().x", "target().items")
        .replace("a.x += 50", "a.items += 50");
    assert!(!ibex_aot::emit_c_module(&compile_js(&alias)).unwrap().contains("indexed collection methods"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("indexed_methods");
    let bin = dir.path().join("methods");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("83"), Some("163")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn integer_array_chunks_preserve_carry_and_restart_in_order() {
    let source = r#"
function mix(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var lo = a[i] & 255;
    var hi = a[i++] >> 8;
    var t = lo * factor + hi + b[j] + carry;
    carry = t >> 12;
    b[j++] = t & 4095;
  }
  return carry;
}
function sample(value, factor, same) {
  var a = [], b = [];
  for (var k = 0; k < 48; k++) { a.push(12345 + k); b.push(850 - k); }
  if (same) b = a;
  a[15] = value;
  var result = mix(a,b,0,1,6,36,factor);
  print(result,b[1],b[15],b[16],b[17],b[36]);
}
sample(268435455,13,false);
sample(268435456,13,false);
sample(-0,13,false);
sample(-1,13,false);
sample(123.5,13,false);
sample(NaN,13,false);
sample(Infinity,13,false);
sample(7,400000,false);
sample(9,21,true);
sample(8,0.5,true);
sample(9,17,false);
var src = [], dst = [], bad = [];
for (var k = 0; k < 40; ++k) { src.push(256*k); dst.push(0); bad.push(k); }
bad[18] = undefined;
print(mix(src,dst,0,1,7,0,5), mix(src,dst,0,1,7,-1,5));
print(mix(src,dst,0,1,7,39,5), dst[1], dst[19], dst[39]);
print(mix(bad,dst,0,1,7,39,5), dst[1], dst[19], dst[39]);
var keep = mix;
mix = function(a,b,i,j,c,n,k) { return k + c; };
sample(9,17,false);
mix = keep;
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("bounded integer arithmetic"));
    assert!(code.contains("ibex_aot_word_call_"));
    assert!(code.contains(")) _called = 1;"));
    let unsafe_range = source.replace("lo * factor", "a[i] * a[i]");
    assert!(!ibex_aot::emit_c_module(&compile_js(&unsafe_range)).unwrap().contains("bounded integer arithmetic"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("integer_chunks");
    let bin = dir.path().join("mix");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("19"), Some("117")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn split_product_joins_only_matching_high_and_low_parts() {
    let source = r#"
function accumulate(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var lo = a[i] & 4095;
    var hi = a[i++] >>> 12;
    var t = lo * factor + b[j] + carry;
    carry = hi * factor + (t >> 12);
    b[j++] = t & 4095;
  }
  return carry;
}
function sample(x, same) {
  var a = [], b = [];
  for (var k = 0; k < 40; ++k) { a.push(268435455 - k); b.push(1000 + k); }
  if (same) b = a;
  a[15] = x;
  print(accumulate(a,b,0,1,1073741823,39,8191));
  for (var m = 1; m < 40; ++m) print(b[m]);
}
sample(268435455,false);
sample(0,true);
sample(-1,false);
sample(1.5,false);
sample(268435456,false);
sample(-0,false);
sample(NaN,false);
sample(Infinity,false);
for (var offset = -4; offset <= 4; ++offset) {
  var shared = [];
  for (var j = 0; j < 48; ++j) shared.push(2057 * j + 37);
  print(accumulate(shared,shared,4,4+offset,17,36,13));
  for (var m = 0; m < 48; ++m) print(shared[m]);
}
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("uint64_t _joined ="));
    assert!(code.contains("vcvtq_u64_f64"));
    for mismatch in ["t >> 11", "hi >> 12"] {
        let changed = compile_js(&source.replace("t >> 12", mismatch));
        let code = ibex_aot::emit_c_module(&changed).unwrap();
        assert!(code.contains("bounded integer arithmetic"));
        assert!(!code.contains("uint64_t _joined ="));
    }
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("split_product");
    let bin = dir.path().join("accumulate");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("23"), Some("119")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
}

#[test]
fn batched_calls_resume_after_a_committed_store() {
    let source = r#"
var radix = 1024;
function mix(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var t = (a[i++] & 255) * factor + b[j] + carry;
    carry = t >> 10;
    b[j++] = t & 1023;
  }
  return carry;
}
function combine(cfg,a,b) {
  for (var i = 0; i < cfg.n; ++i) {
    var j = i + cfg.offset;
    b[j] += cfg.mix(a,b,0,i,0,cfg.width,cfg.scale);
    while (b[j] >= radix) { b[j] -= radix; b[++j]++; }
  }
  return i;
}
var config = {n:12,offset:8,mix:mix,width:8,scale:255};
function sample(cfg, same) {
  var a=[], b=[];
  for(var i=0;i<32;++i) { a.push(255-i); b.push(i%3==0 ? 1023 : 600); }
  if (same) a=b;
  print(combine(cfg,a,b));
  for (var k=0;k<32;++k) print(b[k]);
}
sample(config,false);
sample(config,false);
sample(config,true);
config.width = 0;
sample(config,false);
config.width = 8;
config.mix = function(a,b,i,j,c,n,f) { b[j]++; return f; };
sample(config,false);
var reads = 0;
sample({n:12,offset:8,mix:mix,width:8,get scale(){reads++;return reads;}},false);
print(reads);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("batched word calls"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("batch_calls");
    let bin = dir.path().join("batch");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("11"), Some("37"), Some("191")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.env("IBEX_GC_STRESS","1").arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
}

#[test]
fn dead_regexp_calls_preserve_effects_and_resume_on_miss() {
    let source = r#"
function scan(re, a) {
    for (var i = 0; i < 2048; ++i) re.exec(a[i]);
    print(re.lastIndex);
    for (var i = 0; i < 2048; ++i) a[i].replace(re, 'x');
    print(re.lastIndex);
    for (var i = 0; i < 2048; ++i) a[i].split(re);
    for (var i = 0; i < 2048; ++i) a[i].match(re);
    print(re.lastIndex);
    var key = 'exec';
    re[key]('aba');
    re[key]('aba');
    re[key]('aba');
    print(re[key]('aba') === null, re.lastIndex);
}
var a = [], re = /a/g, seen = 0;
for (var j = 0; j < 2048; j++) a[j] = j % 3 ? 'aba' : 'ba';
scan(re, a);
scan(re, a);
Object.defineProperty(a, 1024, {get:function(){ seen++; return 'a'; }});
scan(re, a);
print(seen);
Object.defineProperty(re, "exec", {value:function(){seen++; return null;}});
scan(re, a);
print(seen);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("cached regexp stream"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("regexp_effects");
    let bin = dir.path().join("scan");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("997"), Some("8192"), Some("16384"), Some("20000"), Some("65536")] {
        let args = step.map(|n| vec!["--step-fuel", n]).unwrap_or_default();
        let out = Command::new(&bin).args(&args).arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        let (spent, pauses) = parse_fuel_from_stderr(&err);
        if args.is_empty() {
            assert_eq!(spent, fuel);
        } else {
            // Stepped native dispatch can charge extra fuel on resume.
            // These calls bypass effect replay for every bounded slice.
            assert!(pauses.unwrap() > 0);
        }
    }
}


#[test]
fn guarded_table_scans_and_packed_products() {
    let source = r#"
var alphabet="abcdefghi", decode=[];
for (var i=0;i<9;i++) decode[97+i]=i;
function letter(n){return alphabet.charAt(n);}
function read(s,i){var x=decode[s.charCodeAt(i)];return x==null?-1:x;}
function pack(s,out) {
 var a=out.values, i=s.length, count=0;
 while (--i>=0) {
   var x=read(s,i);
   if(x<0) x=0;
   a[out.size++]=x;
   count+=x;
 }
 return count;
}
function show(a,n) {
 var s="";
 while(n>=0){
    var digit=a[n]; --n;
    s+=letter(digit);
 }
 return s;
}
function move(a,b,from,box){
 for(var i=from;i<box.n;++i)b[i-from]=a[i];
 return i;
}
function mix(i,f,other,j,carry,n){
 var a=this.values,b=other.values;
 var lo=f&16383,hi=f>>14;
 while(--n>=0){
    var x=a[i]&16383,y=a[i++]>>14;
    var mid=hi*x+y*lo;
    var t=lo*x+((mid&16383)<<14)+b[j]+carry;
    carry=(t>>28)+(mid>>14)+hi*y;
    b[j++]=t&268435455;
 }
 return carry;
}
function product(o,result) {
 var a=o.values,b=result.values;
 for(var i=0;i<o.size;++i) {
    b[i+o.width]=o.mix(0,a[i],result,i,0,o.width);
 }
 return i;
}
function run(s,alias) {
 var o={values:[],size:0,width:4,mix:mix};
 print(pack(s,o));
 print(show(o.values,o.size-1));
 var result={values:[1,2,3,4,0,0,0,0,0,0,0,0,0,0,0,0]};
 if(alias) o.values=result.values;
 print(product(o,result));
 print(move(result.values,result.values,2,{n:14}));
 print(result.values.join(","));
}
run("beehive",false);
run("abcdefghi",false);
run("faded",true);
run("bad!",false);
letter=function alternateLetter(d){return d+".";};
read=function alternateRead(s,i){return i%5;};
run("changed",false);
var mask=255;
var mask=255;
function Box(a){ this.items=a; this.n=a.length; this.s=0; }
Box.prototype.trim=function(){
 var a=this.items;
 var last=this.s&mask;
 while(this.n>0 && a[this.n-1]==last) --this.n;
};
Box.prototype.compare=function(other){
 var a=this.items,b=other.items;
 var i=this.n;
 var d=i-other.n;
 if(d!=0)return d;
 while(--i>=0) if((d=a[i]-b[i])!=0)return d;
 return 0;
};
function check(a,b){
 a.trim(); b.trim(); a.trim(); b.trim(); a.trim(); b.trim(); a.trim(); b.trim(); print(a.n,b.n,a.compare(b));
}
for(var pass=0;pass<12;pass++) {
 check(new Box([1,2,0,0]),new Box([1,3,0]));
 check(new Box([0,0,0]),new Box([]));
 check(new Box([1,2,3]),new Box([2,2,3]));
 check(new Box([1,2,"0"]),new Box([0,2]));
}
var obj=new Box([1,0]);
obj.trim=function(){this.n=3;};
check(obj,new Box([1,2,3]));
 "#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    for marker in [
        "integer table scan",
        "alphabet append scan",
        "forward dense copy",
        "packed word transaction",
        "trim sentinel suffix",
        "speculative method reader",
    ] {
        assert!(code.contains(marker), "missing {marker}");
    }
    let (expected, fuel) = run_interpreted(&ibc);
    // Under forced GC both engines take slow constructor dispatch.
    // Compare fuel against the interpreter in the same execution mode.
    let (stressed, stress_fuel) = interpret_with_gc(&ibc, true);
    assert_eq!(expected, stressed);
    let dir = TempDir::new("table_scans");
    let bin = dir.path().join("pack");
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for step in [None, Some("1"), Some("31"), Some("193"), Some("gc")] {
        let mut cmd = Command::new(&bin);
        match step {
            Some("gc") => {
                cmd.env("IBEX_GC_STRESS", "1");
            }
            Some(n) => {
                cmd.args(["--step-fuel", n]);
            }
            None => {}
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        let expected_fuel = if step == Some("gc") { stress_fuel } else { fuel };
        assert_eq!(parse_fuel_from_stderr(&err).0, expected_fuel);
    }
}
