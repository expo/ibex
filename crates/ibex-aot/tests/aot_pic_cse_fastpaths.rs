//! Targeted AOT + VM regression tests for 2-way inline PIC (`PIC_OWN_OVERFLOW`/`PIC_ABSENT`),
//! unified `GetById`+`PutById` Shape CSE + invalidation, `ta_opt` non-TypedArray & string-keyed
//! `GetByVal` fallback, `NewRestArray` nursery fast path, inline `Object.is`/`Array.isArray`,
//! register-ABI `compact_call_reg`, 2-phase `GetUpval` devirtualization, and sharded AOT builds.

use ibex_aot::{
    CompileAotOptions, EmitOptions, IcFeedbackKind, PgoFeedback, compile_aot_binary_with_emit,
    emit_c_module_with_options,
};
use std::collections::{BTreeMap, BTreeSet};
use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{RunOutcome, Vm, VmConfig};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

fn ensure_aot_rt_lib() -> PathBuf {
    static RT_LIB: OnceLock<PathBuf> = OnceLock::new();
    RT_LIB
        .get_or_init(|| {
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let root = manifest_dir.parent().unwrap().parent().unwrap();
            let status = Command::new("cargo")
                .args(["build", "-p", "ibex-aot-rt"])
                .current_dir(root)
                .status()
                .expect("failed to build ibex-aot-rt");
            assert!(status.success(), "cargo build -p ibex-aot-rt failed");
            let dbg = root.join("target/debug/libibex_aot_rt.a");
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
        let dir = std::env::temp_dir().join(format!(
            "ibex-aot-pic-cse-{}-{tag}-{id}",
            std::process::id()
        ));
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

fn run_interpreted(ibc: &[u8], gc_stress: bool) -> (String, u64) {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    if gc_stress {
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

fn run_step_fuel_interp(ibc: &[u8], slice: u64) -> (String, u64) {
    let cfg = VmConfig {
        fuel_budget: slice,
        ..VmConfig::default()
    };
    let mut vm = Vm::new(cfg).unwrap();
    let buf = Arc::new(Mutex::new(String::new()));
    let buf2 = buf.clone();
    vm.print_sink = Some(Box::new(move |s| {
        let mut g = buf2.lock().unwrap();
        g.push_str(s);
        g.push('\n');
    }));
    vm.load_module(ibc.to_vec()).unwrap();
    let mut out = vm.run_loaded_module_stepped().unwrap();
    while matches!(out, RunOutcome::OutOfFuel) {
        out = vm.resume_with_fuel(slice).unwrap();
    }
    (buf.lock().unwrap().trim().to_owned(), vm.fuel_spent())
}

fn run_aot_bin(bin: &Path, gc_stress: bool, step_fuel: Option<u64>) -> (String, u64) {
    let mut cmd = Command::new(bin);
    cmd.arg("--print-fuel");
    if let Some(s) = step_fuel {
        cmd.arg("--step-fuel").arg(s.to_string());
    }
    if gc_stress {
        cmd.env("IBEX_GC_STRESS", "1");
    }
    let out = cmd.output().expect("failed to run AOT binary");
    assert!(
        out.status.success(),
        "AOT binary failed ({}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let fuel = stderr
        .lines()
        .find_map(|l| l.strip_prefix("fuel_spent="))
        .and_then(|s| s.trim().parse::<u64>().ok())
        .expect("missing fuel_spent");
    (String::from_utf8_lossy(&out.stdout).trim().to_owned(), fuel)
}

fn verify_aot_parity(tag: &str, src: &str, step_slice: u64) -> String {
    let ibc = compile_js(src);
    let (exp, exp_fuel) = run_interpreted(&ibc, false);
    let (exp_gc, _) = run_interpreted(&ibc, true);
    assert_eq!(exp_gc, exp, "{tag}: interp gc_stress mismatch");
    let (exp_step, step_fuel) = run_step_fuel_interp(&ibc, step_slice);
    assert_eq!(exp_step, exp, "{tag}: interp step_fuel mismatch");
    assert_eq!(step_fuel, exp_fuel, "{tag}: interp fuel determinism mismatch");

    let dir = TempDir::new(tag);
    let rt = ensure_aot_rt_lib();
    let bin_ub = dir.path().join("bin_ubsan");
    compile_aot_binary_with_emit(
        &ibc,
        &bin_ub,
        &CompileAotOptions {
            rt_lib_path: Some(rt.clone()),
            ubsan: true,
            ..CompileAotOptions::default()
        },
        &EmitOptions::default(),
    )
    .expect("AOT UBSan compile failed");
    let (aot_out, aot_fuel) = run_aot_bin(&bin_ub, false, None);
    assert_eq!(aot_out, exp, "{tag}: AOT UBSan output mismatch");
    assert_eq!(aot_fuel, exp_fuel, "{tag}: AOT UBSan fuel mismatch");

    let (aot_gc, _) = run_aot_bin(&bin_ub, true, None);
    assert_eq!(aot_gc, exp, "{tag}: AOT UBSan GC-stress mismatch");

    let (aot_step, aot_step_fuel) = run_aot_bin(&bin_ub, false, Some(step_slice));
    assert_eq!(aot_step, exp, "{tag}: AOT step-fuel output mismatch");
    assert_eq!(aot_step_fuel, exp_fuel, "{tag}: AOT step-fuel fuel mismatch");

    // Also verify optimized (-O2) binary parity.
    let bin_opt = dir.path().join("bin_opt");
    compile_aot_binary_with_emit(
        &ibc,
        &bin_opt,
        &CompileAotOptions {
            rt_lib_path: Some(rt),
            ubsan: false,
            ..CompileAotOptions::default()
        },
        &EmitOptions::default(),
    )
    .expect("AOT -O2 compile failed");
    let (opt_out, opt_fuel) = run_aot_bin(&bin_opt, false, None);
    assert_eq!(opt_out, exp, "{tag}: AOT -O2 output mismatch");
    assert_eq!(opt_fuel, exp_fuel, "{tag}: AOT -O2 fuel mismatch");

    emit_c_module_with_options(&ibc, &EmitOptions::default()).expect("emit C failed")
}

#[test]
fn aot_pic_overflow_absent_and_frame_backed_parity() {
    // Exercises 2-way inline PIC on PIC_OWN_OVERFLOW (including two objects with identical
    // shape_id but different inline_cap!), PIC_ABSENT + proto_epoch invalidation, compact_ics,
    // and 1-way inline PIC_OWN_OVERFLOW on a frame_backed (>48 regs) function.
    let mut fb_vars = String::new();
    let mut fb_sum = String::new();
    for i in 0..54 {
        fb_vars.push_str(&format!("let r{i} = {i};\n"));
        if i > 0 {
            fb_sum.push_str(" + ");
        }
        fb_sum.push_str(&format!("r{i}"));
    }
    let src = format!(
        r#"
"use strict";
const baseProto = {{}};
function makeWide(base, viaCtor) {{
  function Wide() {{}}
  const o = viaCtor ? new Wide() : {{}};
  Object.setPrototypeOf(o, baseProto);
  for (let i = 0; i < 20; i++) o["p" + i] = base + i;
  return o;
}}
function makeWideB(base) {{
  const o = {{ tag: 1 }};
  Object.setPrototypeOf(o, baseProto);
  for (let i = 0; i < 20; i++) o["p" + i] = base + i * 2;
  return o;
}}
function readWriteOverflow(arr) {{
  let s = 0;
  for (let i = 0; i < arr.length; i++) {{
    const o = arr[i];
    o.p18 = o.p18 + 1.5;
    s += o.p15 + o.p18 + (o.missingProp === undefined ? 1 : o.missingProp);
  }}
  return s;
}}
function compactOverflow(arr) {{
  let s = 0;
  for (let i = 0; i < arr.length; i++) {{
    const o = arr[i];
    const k = i % 26;
    if (k === 0) s += 1;
    else if (k === 1) s += 2;
    else if (k === 2) s += 3;
    else if (k === 3) s += 4;
    else if (k === 4) s += 5;
    else if (k === 5) s += 6;
    else if (k === 6) s += 7;
    else if (k === 7) s += 8;
    else if (k === 8) s += 9;
    else if (k === 9) s += 10;
    else if (k === 10) s += 11;
    else if (k === 11) s += 12;
    else if (k === 12) s += 13;
    else if (k === 13) s += 14;
    else if (k === 14) s += 15;
    else if (k === 15) s += 16;
    else if (k === 16) s += 17;
    else if (k === 17) s += 18;
    else if (k === 18) s += 19;
    else if (k === 19) s += 20;
    else if (k === 20) s += 21;
    else if (k === 21) s += 22;
    else if (k === 22) s += 23;
    else if (k === 23) s += 24;
    else if (k === 24) s += 25;
    else s += 26;
    o.p17 = o.p17 + 1;
    s += o.p17 + (o.missingProp === undefined ? 0 : o.missingProp);
  }}
  return s;
}}
function frameBackedOverflow(arr) {{
  {fb_vars}
  let s = 0;
  for (let i = 0; i < arr.length; i++) {{
    const o = arr[i];
    s += o.p0 + o.p19;
    r0 = (r0 + 1) | 0;
    r53 = (r53 + 1) | 0;
  }}
  return s + ({fb_sum});
}}
const items = [
  makeWide(10, false),
  makeWide(20, true),
  makeWideB(30),
  makeWide(40, false),
  makeWide(50, true),
  makeWideB(60),
];
const r1 = readWriteOverflow(items);
const r2 = compactOverflow(items);
const r3 = frameBackedOverflow(items);
// Mutate prototype to invalidate PIC_ABSENT and verify epoch check!
baseProto.missingProp = 77;
const r4 = readWriteOverflow(items);
const r5 = compactOverflow(items);
delete baseProto.missingProp;
console.log([r1, r2, r3, r4, r5].join("|"));
"#
    );
    let c_src = verify_aot_parity("pic_overflow_absent", &src, 31);
    assert!(c_src.contains("PIC_OWN_OVERFLOW && _ic == _pe->aux_u32"));
    assert!(c_src.contains("PIC_ABSENT && (_ke >> 8)"));
}

#[test]
fn aot_unified_get_put_cse_and_invalidation_soundness() {
    // Exercises unified GetById+PutById CSE (Producer & Consumer) and verifies invalidation
    // when PutById triggers shape transitions (PIC_ADD_INLINE/OVERFLOW), setters with shape
    // mutation, read-only TypeError, and nursery BoxedDouble allocation under GC stress.
    let src = r#"
"use strict";
function updateHot(a, b) {
  a.x = a.x + 1;
  a.y = a.y + 2;
  b.z = a.x + a.y;
  return a.x + a.y + a.z;
}
function producerIsPut(o, v) {
  o.a = v;
  o.b = v + 0.25;
  return o.a + o.b + o.c;
}
function Point(x, y, z) {
  this.x = x;
  this.y = y;
  this.z = z;
}
function arrayProducerThenPut(a) {
  a.length = 0;
  a.x = 1;
  return a.length + a.x;
}
let out = [];
// 1. Warm monomorphic fast path (PutById preserves CSE)
for (let i = 0; i < 6; i++) {
  const o = { x: i, y: i * 2, z: 0 };
  out.push(updateHot(o, o));
  const p = { a: 0, b: 0, c: i };
  out.push(producerIsPut(p, i + 1));
  const pt = new Point(i, i + 1, i + 2);
  out.push(pt.x + pt.y + pt.z);
}
out.push(arrayProducerThenPut([10, 20, 30]));
// 2. Aliased object where `b.z = ...` adds a NEW property (PIC_ADD_INLINE shape transition)
//    so `a.z` immediately after MUST NOT read a stale shape header!
const noZ = { x: 10, y: 20 };
out.push(updateHot(noZ, noZ));

// 3. Setter on `b.z` that mutates `a`'s shape (deletes `a.y` and adds `a.w`) mid-block!
const withSetter = { x: 3, y: 4 };
Object.defineProperty(withSetter, "z", {
  configurable: true,
  get() { return this.w || 0; },
  set(v) {
    delete this.y;
    this.w = v * 10;
    this.y = 100;
  },
});
out.push(updateHot(withSetter, withSetter));

// 4. Read-only property throws TypeError in strict mode on PutById CSE consumer
const ro = { a: 1, c: 5 };
Object.defineProperty(ro, "b", { value: 9, writable: false });
let roCaught = 0;
try { producerIsPut(ro, 2); } catch (e) { roCaught = e instanceof TypeError ? 1 : 2; }
out.push(roCaught);

console.log(out.join(","));
"#;
    let c_src = verify_aot_parity("unified_cse", src, 19);
    // Verify PutById actually acts as a CSE consumer with zero-slot compact fallback (no direct Rust slow drop)
    assert!(c_src.contains("!ibex_aot_compact_put_by_id("));
    assert!(c_src.contains("_cse_o_0 = _o; _cse_hdr_0 = _hdr;"));

    // Verify PutById CSE stays sound under PGO `MonoAddInline` and `Cold` feedback (breaks CSE cleanly).
    let pgo_src = r#"
"use strict";
function addMidBlock(a, b) {
  const x = a.x;
  b.z = x + 1;
  return a.y + a.z;
}
const o = { x: 10, y: 20 };
console.log(addMidBlock(o, o));
"#;
    let pgo_ibc = compile_js(pgo_src);
    let (exp, _) = run_interpreted(&pgo_ibc, false);
    for kind in [IcFeedbackKind::MonoAddInline, IcFeedbackKind::Cold] {
        let mut ic_kinds = BTreeMap::new();
        let mut verified_fns = BTreeSet::new();
        for fid in 0..4u32 {
            verified_fns.insert(fid);
            for ic in 0..8u8 {
                ic_kinds.insert((fid, ic), kind);
            }
        }
        let fb = Arc::new(PgoFeedback {
            module_hash: 0,
            verified_fns,
            ic_kinds,
            mono_calls: BTreeMap::new(),
        });
        let dir = TempDir::new("cse_pgo");
        let rt = ensure_aot_rt_lib();
        let bin = dir.path().join("bin_pgo");
        compile_aot_binary_with_emit(
            &pgo_ibc,
            &bin,
            &CompileAotOptions {
                rt_lib_path: Some(rt),
                ubsan: true,
                ..CompileAotOptions::default()
            },
            &EmitOptions {
                pgo_feedback: Some(fb),
                ..EmitOptions::default()
            },
        )
        .expect("AOT PGO compile failed");
        let (out_pgo, _) = run_aot_bin(&bin, false, None);
        assert_eq!(out_pgo, exp, "PGO {kind:?} parity mismatch");
    }
}

#[test]
fn aot_ta_opt_fallback_and_compact_string_get_by_val() {
    // Exercises ta_opt fallback on non-TypedArray (plain Array + plain Object with string key)
    // and inline string-keyed GetByVal under compact_ics.
    let src = r#"
"use strict";
function loopLookup(container, keys) {
  let sum = 0;
  for (let i = 0; i < keys.length; i++) {
    const v = container[keys[i]];
    sum += v;
  }
  return sum;
}
function compactStringLookup(obj, keys) {
  let sum = 0;
  for (let i = 0; i < keys.length; i++) {
    const k = i % 26;
    if (k === 0) sum += 0;
    else if (k === 1) sum += 0;
    else if (k === 2) sum += 0;
    else if (k === 3) sum += 0;
    else if (k === 4) sum += 0;
    else if (k === 5) sum += 0;
    else if (k === 6) sum += 0;
    else if (k === 7) sum += 0;
    else if (k === 8) sum += 0;
    else if (k === 9) sum += 0;
    else if (k === 10) sum += 0;
    else if (k === 11) sum += 0;
    else if (k === 12) sum += 0;
    else if (k === 13) sum += 0;
    else if (k === 14) sum += 0;
    else if (k === 15) sum += 0;
    else if (k === 16) sum += 0;
    else if (k === 17) sum += 0;
    else if (k === 18) sum += 0;
    else if (k === 19) sum += 0;
    else if (k === 20) sum += 0;
    else if (k === 21) sum += 0;
    else if (k === 22) sum += 0;
    else if (k === 23) sum += 0;
    else if (k === 24) sum += 0;
    else sum += 0;
    sum += obj[keys[i]];
  }
  return sum;
}
const ta = new Int32Array([10, 20, 30, 40]);
const arr = [1, 2, 3, 4];
const obj = { alpha: 5, beta: 7, gamma: 11, delta: 13 };
const numKeys = [0, 1, 2, 3, 1, 0];
const strKeys = ["alpha", "beta", "gamma", "delta", "alpha", "gamma"];
console.log([
  loopLookup(ta, numKeys),
  loopLookup(arr, numKeys),
  loopLookup(obj, strKeys),
  compactStringLookup(obj, strKeys),
].join("|"));
"#;
    verify_aot_parity("ta_opt_str_gbv", src, 23);
}

#[test]
fn aot_new_rest_array_fast_and_gc_fallback() {
    let src = r#"
"use strict";
function collect(head, ...rest) {
  let s = head;
  for (let i = 0; i < rest.length; i++) s += rest[i];
  return rest.length + ":" + s;
}
const out = [];
out.push(collect(1));
out.push(collect(1, 2));
out.push(collect(1, 2, 3, 4, 5));
// Non-SMI double forces fast-path bailout to ibex_slow_new_rest_array
out.push(collect(1, 1.5, 2.25, 3.75));
// > 16 rest args forces slow path
out.push(collect(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18));
// Loop allocating many rest arrays to exercise nursery exhaustion + GC
let total = 0;
for (let i = 0; i < 400; i++) {
  const r = collect(i, i + 1, i + 2, i + 3);
  if (i === 399) out.push(r);
  total += i;
}
out.push(total);
console.log(out.join("|"));
"#;
    let c_src = verify_aot_parity("new_rest_array", src, 29);
    assert!(c_src.contains("ibex_try_new_rest_array_fast("));
}

#[test]
fn aot_inline_object_is_and_array_is_array_es2024() {
    // Tests Object.is and Array.isArray across compact_calls (ibex_aot_call_leaf_1/2),
    // non-compact calls, and all ES2024 edge cases (NaN, +0/-0, BigInt, String,
    // Array.prototype, Proxy on Array, revoked Proxy -> TypeError).
    let src = r#"
"use strict";
function checkAll() {
  const o1 = {};
  const o2 = {};
  const sDyn = "hel" + "lo";
  const b1 = 1n << 80n;
  const b2 = (1n << 80n) + 0n;
  const b3 = (1n << 80n) + 1n;
  const pArr = new Proxy([1, 2], {});
  const pNested = new Proxy(pArr, {});
  const pObj = new Proxy({}, {});
  const rev = Proxy.revocable([], {});
  const revBefore = Array.isArray(rev.proxy);
  rev.revoke();
  let revThrew = 0;
  try {
    Array.isArray(rev.proxy);
  } catch (e) {
    revThrew = e instanceof TypeError ? 1 : 2;
  }
  // Force >= 10 calls so compact_calls = true (exercises ibex_aot_call_leaf_1 & _2)
  const r = [
    Object.is(NaN, NaN),
    Object.is(NaN, 0 / 0),
    Object.is(0, -0),
    Object.is(-0, 0),
    Object.is(-0, -0),
    Object.is(0, 0),
    Object.is(o1, o1),
    Object.is(o1, o2),
    Object.is("hello", sDyn),
    Object.is("hello", "world"),
    Object.is(b1, b2),
    Object.is(b1, b3),
    Object.is(null, undefined),
    Object.is(undefined, undefined),
    Object.is(),
    Array.isArray([]),
    Array.isArray(Array.prototype),
    Array.isArray({}),
    Array.isArray(null),
    Array.isArray(42),
    Array.isArray("abc"),
    Array.isArray(new Int32Array(2)),
    Array.isArray(pArr),
    Array.isArray(pNested),
    Array.isArray(pObj),
    revBefore,
    revThrew,
  ];
  return r.join(",");
}
console.log(checkAll());
"#;
    let c_src = verify_aot_parity("object_is_array_is_array", src, 17);
    assert!(c_src.contains("ibex_aot_call_leaf_1("));
    assert!(c_src.contains("ibex_aot_call_leaf_2("));
}

#[test]
fn aot_compact_call_reg_upval_devirt_and_sharded_build() {
    // >50 functions to exercise sharded AOT compilation, hoisted closure upvalue devirtualization,
    // widened fast_leaf eligibility, and register-ABI compact_call_reg (argc 0/1/2).
    let mut src = String::from("\"use strict\";\n");
    for i in 0..55 {
        src.push_str(&format!(
            "function helper_{i}(a, b) {{ let t = a + b + {i}; if (t > 100) t -= 50; return t; }}\n"
        ));
    }
    src.push_str(
        r#"
function makeUpvalCaller() {
  let target;
  function callZero() { return target(0, 0); }
  function callOne(x) { return target(x, 1); }
  function callTwo(x, y) {
    // >= 10 calls -> compact_calls = true -> exercises compact_call_reg
    let a = target(x, y);
    a += helper_0(a, 1);
    a += helper_1(a, 2);
    a += helper_2(a, 3);
    a += helper_3(a, 4);
    a += helper_4(a, 5);
    a += helper_5(a, 6);
    a += helper_6(a, 7);
    a += helper_7(a, 8);
    a += helper_8(a, 9);
    a += callZero();
    a += callOne(x);
    return a;
  }
  target = function(u, v) { return u * 3 + v * 5 + 7; };
  return callTwo;
}
const run = makeUpvalCaller();
let acc = 0;
for (let i = 0; i < 8; i++) acc += run(i, i + 1);
for (let i = 0; i < 55; i++) acc += helper_54(i, 1);
console.log(acc);
"#,
    );
    let c_src = verify_aot_parity("sharded_reg_upval", &src, 37);
    assert!(c_src.contains("_compact_call_reg("));
}

#[test]
fn aot_selective_and_pgo_hot_skip_large_module_compact_penalty() {
    // Module with > 96 functions where `hotUpdate` and `coldUpdate` exceed 128 B bytecode.
    // - Full-module builds (unselected, full all-true mask like `--aot-text-report`, or
    //   mismatched-hash PGO) keep `large_unselected` compact/OOL/compact_calls guards.
    // - Selective AOT subsets (<= 50% of functions, including sharded > 64 compiled fns) and
    //   functions with populated PGO ICs get full 2-way inline PIC, unified CSE, and inline calls,
    //   while functions only in `verified_fns` (no populated ICs) stay compact.
    let mut src = String::from("\"use strict\";\n");
    for i in 0..140 {
        src.push_str(&format!("function pad_{i}(x) {{ return x + {i}; }}\n"));
    }
    src.push_str(
        r#"
function hotUpdate(o, d, cb) {
  o.a = o.a + cb(d);
  o.b = o.b + o.a;
  o.c = o.c + o.b;
  o.d = o.d + o.c;
  o.e = o.e + o.d;
  o.f = o.f + o.e;
  o.g = o.g + o.f;
  o.h = o.h + o.g;
  return o.a + o.b + o.c + o.d + o.e + o.f + o.g + o.h;
}
function coldUpdate(o, d, cb) {
  o.a = o.a + cb(d);
  o.b = o.b + o.a;
  o.c = o.c + o.b;
  o.d = o.d + o.c;
  o.e = o.e + o.d;
  o.f = o.f + o.e;
  o.g = o.g + o.f;
  o.h = o.h + o.g;
  return o.a + o.b + o.c + o.d + o.e + o.f + o.g + o.h;
}
const obj = { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8 };
let acc = 0;
for (let i = 0; i < 4; i++) acc += hotUpdate(obj, i + 1, pad_0);
acc += coldUpdate(obj, 1, pad_1) + pad_139(2);
console.log(acc);
"#,
    );
    let ibc = compile_js(&src);
    let view = ibex_bc::verify_module_header(&ibc).expect("valid ibc");
    let nf = view.header.num_functions as usize;
    assert!(nf > 130, "expected > 130 functions, got {nf}");
    let find_fn = |name: &[u8]| -> u32 {
        (0..nf as u32)
            .find(|&id| {
                view.function_meta(id)
                    .and_then(|m| view.string_entry(m.name_str))
                    .is_some_and(|se| se.raw == name)
            })
            .expect("missing named fn")
    };
    let hot_fid = find_fn(b"hotUpdate");
    let cold_fid = find_fn(b"coldUpdate");
    assert!(view.function_meta(hot_fid).unwrap().code_len > 128);
    assert!(view.function_meta(cold_fid).unwrap().code_len > 128);

    let extract_fn_body = |c_src: &str, fid: u32| -> String {
        let marker = format!("ibex_aot_fn_{fid}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{");
        let start = c_src.find(&marker).expect("missing emitted fn body");
        let rest = &c_src[start..];
        let body = &rest[marker.len()..];
        let end = body
            .find("\nIBEX_AOT_FN_LINK ")
            .or_else(|| body.find("\nstatic const IbexAotFn "))
            .map_or(rest.len(), |i| marker.len() + i);
        rest[..end].to_owned()
    };

    // 1. Full-module (unselected, no PGO) and all-true mask (`--aot-text-report` shape): compact/OOL.
    for opts in [
        EmitOptions::default(),
        EmitOptions {
            compile_mask: Some(vec![true; nf]),
            ..EmitOptions::default()
        },
    ] {
        let full_c = emit_c_module_with_options(&ibc, &opts).expect("full emit");
        let full_body = extract_fn_body(&full_c, hot_fid);
        assert!(full_body.contains("#define inline_truthy"));
        assert!(!full_body.contains("_cse_hdr_0"));
        assert!(full_body.contains("_compact_call_reg("));
    }

    // 2. Selective AOT subset (65 fns: > 64 to exercise sharded build, and 65 * 2 <= nf):
    //    hotUpdate gets full inline PIC, unified CSE, and inline call (no compact_call_reg).
    let mut mask = vec![false; nf];
    mask[hot_fid as usize] = true;
    let mut selected = 1usize;
    for (id, slot) in mask.iter_mut().enumerate() {
        if selected >= 65 {
            break;
        }
        if !*slot && id != view.header.entry_func as usize {
            *slot = true;
            selected += 1;
        }
    }
    assert!(selected > 64 && selected * 2 <= nf);
    let sel_opts = EmitOptions {
        compile_mask: Some(mask),
        ..EmitOptions::default()
    };
    let sel_c = emit_c_module_with_options(&ibc, &sel_opts).expect("selective emit");
    let sel_body = extract_fn_body(&sel_c, hot_fid);
    assert!(!sel_body.contains("#define inline_truthy"));
    assert!(sel_body.contains("_cse_o_0 = _o; _cse_hdr_0 = _hdr;"));
    assert!(sel_body.contains("PIC_OWN_OVERFLOW && _ic == _pe->aux_u32"));
    assert!(!sel_body.contains("_compact_call_reg("));

    // 3. PGO feedback: hotUpdate (populated ICs) skips compact/OOL, while coldUpdate (only
    //    in verified_fns + Cold IC) and mismatched-hash feedback stay compact/OOL.
    let mut verified_fns = BTreeSet::new();
    verified_fns.insert(hot_fid);
    verified_fns.insert(cold_fid);
    let mut ic_kinds = BTreeMap::new();
    for ic in 0..32u8 {
        ic_kinds.insert((hot_fid, ic), IcFeedbackKind::DiOwnInline);
    }
    ic_kinds.insert((cold_fid, 0), IcFeedbackKind::Cold);
    let fb = Arc::new(PgoFeedback {
        module_hash: 0,
        verified_fns: verified_fns.clone(),
        ic_kinds: ic_kinds.clone(),
        mono_calls: BTreeMap::new(),
    });
    let pgo_opts = EmitOptions {
        pgo_feedback: Some(fb),
        ..EmitOptions::default()
    };
    let pgo_c = emit_c_module_with_options(&ibc, &pgo_opts).expect("pgo emit");
    let pgo_hot_body = extract_fn_body(&pgo_c, hot_fid);
    assert!(!pgo_hot_body.contains("#define inline_truthy"));
    assert!(pgo_hot_body.contains("_cse_o_0 = _o; _cse_hdr_0 = _hdr;"));
    assert!(pgo_hot_body.contains("PIC_OWN_OVERFLOW && _ic == _pe->aux_u32"));
    assert!(!pgo_hot_body.contains("_compact_call_reg("));

    let pgo_cold_body = extract_fn_body(&pgo_c, cold_fid);
    assert!(pgo_cold_body.contains("#define inline_truthy"));
    assert!(!pgo_cold_body.contains("_cse_hdr_0"));
    assert!(pgo_cold_body.contains("_compact_call_reg("));

    let bad_fb = Arc::new(PgoFeedback {
        module_hash: 0xdead_beef_cafe_babe,
        verified_fns,
        ic_kinds,
        mono_calls: BTreeMap::new(),
    });
    let bad_pgo_c = emit_c_module_with_options(
        &ibc,
        &EmitOptions {
            pgo_feedback: Some(bad_fb),
            ..EmitOptions::default()
        },
    )
    .expect("mismatched pgo emit");
    let bad_pgo_body = extract_fn_body(&bad_pgo_c, hot_fid);
    assert!(bad_pgo_body.contains("#define inline_truthy"));
    assert!(!bad_pgo_body.contains("_cse_hdr_0"));

    // Runtime parity + UBSan + GC-stress on both sharded selective and PGO binaries.
    let (exp, _) = run_interpreted(&ibc, false);
    let dir = TempDir::new("selective_pgo_large_mod");
    let rt = ensure_aot_rt_lib();
    for (name, emit_opts) in [("bin_sel_sharded", &sel_opts), ("bin_pgo", &pgo_opts)] {
        let bin = dir.path().join(name);
        compile_aot_binary_with_emit(
            &ibc,
            &bin,
            &CompileAotOptions {
                rt_lib_path: Some(rt.clone()),
                ubsan: true,
                ..CompileAotOptions::default()
            },
            emit_opts,
        )
        .expect("AOT UBSan compile failed");
        assert_eq!(run_aot_bin(&bin, false, None).0, exp);
        assert_eq!(run_aot_bin(&bin, true, None).0, exp);
    }
}

/// `let w0 = 0; ...` plus a sum keeping all of them alive: more than 48 registers, so `frame_backed`.
fn wide_locals() -> (String, String) {
    let decls = (0..52).map(|i| format!("let w{i} = {i};")).collect::<String>();
    let sum = (0..52).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" + ");
    (decls, sum)
}

#[test]
fn aot_shared_exits_keep_throw_pc_stack_fuel_and_gc() {
    // Every slow path leaves through one per-function exit that looks up the handler by `throw_pc`,
    // so each site throws inside its own `try` and the full stack is compared. The same body runs
    // frame-backed and with registers in C locals.
    let (decls, sum) = wide_locals();
    let body = r#"
  const log = [];
  let boxed = 0.5;
  const bump = (d) => { boxed += d; return boxed; };
  const run = (f) => { try { log.push(f()); } catch (e) { log.push(e.stack); } };
  for (let i = 0; i < 6; i++) {
    try { log.push(boom(i)); } catch (e) { log.push("call", e.stack); }
    try { log.push(new Ctor(3 - i).v); } catch (e) { log.push("new", e.stack); }
    try { log.push(list[i].p.q); } catch (e) { log.push("null", e.stack); }
    try { log.push(list[i](i)); } catch (e) { log.push("uncallable", e.stack); }
    try { log.push(Math.max(i, 2), Math.abs(-i), "ab".charAt(i), [3, 1, 2].sort().join("")); } catch (e) { log.push("native", e.stack); }
    try { log.push(JSON.parse(i === 4 ? "{" : "1")); } catch (e) { log.push("host", e.name); }
    boxed *= 1.25;
    log.push(bump(0.1), { k: i, d: boxed }.d, [i, boxed, "s"].length);
    run(() => boom(i + boxed));
    for (let j = 0; j < 20; j++) list[j & 7] = { p: j % 3 ? { q: j / 3 } : null };
  }
"#;
    let src = format!(
        r#"
"use strict";
function boom(x) {{ if (x === 3 || x > 5) throw new RangeError("boom " + x); return x; }}
function Ctor(v) {{ if (v < 0) throw new TypeError("ctor " + v); this.v = v; }}
const mk = () => [{{ p: null }}, {{ p: {{ q: 7 }} }}, null, boom, undefined, boom];
function wide(list) {{ {decls} {body} return log.join("\n") + ({sum}); }}
function narrow(list) {{ {body} return log.join("\n"); }}
console.log(wide(mk()));
console.log(narrow(mk()));
"#
    );
    verify_aot_parity("shared_exits", &src, 13);

    // Accessors that throw after their site is cached. The expected output is spelled out because
    // the interpreter currently misses the enclosing handler here.
    let src = format!(
        r#"
const traps = {{ get g() {{ throw new Error("get"); }}, set s(v) {{ throw new Error("set" + v); }} }};
function wide(o) {{
  {decls}
  let out = "";
  for (let i = 0; i < 3; i++) {{
    try {{ o.g; }} catch (e) {{ out += e.message; }}
    try {{ o.s = i; }} catch (e) {{ out += e.message; }}
  }}
  return out + ({sum});
}}
console.log(wide(traps));
"#
    );
    let dir = TempDir::new("cached_accessor_throw");
    let bin = dir.path().join("bin");
    let opts = CompileAotOptions { rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..CompileAotOptions::default() };
    compile_aot_binary_with_emit(&compile_js(&src), &bin, &opts, &EmitOptions::default()).expect("AOT compile failed");
    for gc_stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, gc_stress, None).0, "getset0getset1getset21326");
    }
}

#[test]
fn aot_machine_code_per_site_stays_small() {
    // L1-I and L2 misses, not instruction counts, limit large functions on CPUs without an L3, so
    // the code each call, property read, upvalue read and store adds is bounded here. Before these
    // were shared helper calls this statement took about 5 KB instead of about 1.1 KB (arm64).
    let text = |sites: usize| -> u64 {
        let (decls, sum) = wide_locals();
        let stmts = "s = o.m(s) + o.p + up; o.q = s; up = s;\n".repeat(sites);
        let ibc = compile_js(&format!(
            "let up = 1; up++; globalThis.f = function (o, s) {{ {decls} {stmts} return s + up + {sum}; }};"
        ));
        let opts = CompileAotOptions { no_cache: true, ..CompileAotOptions::default() };
        ibex_aot::measure_aot_object_text(&ibc, &opts, &EmitOptions::default())
            .expect("measure .text")
            .total_text_bytes
    };
    let per_stmt = (text(30) - text(10)) / 20;
    assert!(per_stmt < 2000, "{per_stmt} bytes of machine code per statement");
}
