//! AOT parity, CSE alias soundness, GC-stress, fuel-determinism, and UBSan tests for
//! pre-sized constructors, inline `PIC_ADD_INLINE` init chains, `CopyDataProperties`,
//! `Object.assign`, and `ObjectRest`.

use ibex_aot::{CompileAotOptions, compile_aot_binary};
use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{RunOutcome, Vm, VmConfig};
use std::env::consts::EXE_EXTENSION;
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
        let dir = std::env::temp_dir().join(format!(
            "ibex-aot-obj-spread-{}-{tag}-{id}",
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

fn run_interpreted(ibc: &[u8], gc_stress: bool, lockdown: bool) -> (String, u64) {
    let mut vm = Vm::new(VmConfig {
        lockdown,
        ..VmConfig::default()
    })
    .unwrap();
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
    (buf.lock().unwrap().trim().to_owned(), vm.fuel_spent())
}

fn run_step_fuel_interp(ibc: &[u8], slice: u64, lockdown: bool) -> (String, u64) {
    let mut vm = Vm::new(VmConfig {
        fuel_budget: slice,
        lockdown,
        ..VmConfig::default()
    })
    .unwrap();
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

fn run_aot_bin(
    bin: &Path,
    gc_stress: bool,
    step_fuel: Option<u64>,
    lockdown: bool,
) -> (String, u64) {
    let mut cmd = Command::new(bin);
    cmd.arg("--print-fuel");
    if !lockdown {
        cmd.arg("--no-lockdown");
    }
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
        .find_map(|l| {
            l.strip_prefix("fuel_spent=")
                .and_then(|v| v.trim().parse::<u64>().ok())
        })
        .unwrap_or_else(|| panic!("missing fuel_spent= in stderr: {stderr}"));
    (String::from_utf8_lossy(&out.stdout).trim().to_owned(), fuel)
}

#[test]
fn aot_ctor_presize_cse_aliasing_spread_assign_rest_ubsan_and_fuel_parity() {
    let src = r#"
function Ctor20(v) {
    this.a0 = v; this.a1 = v + 1; this.a2 = v + 2; this.a3 = v + 3;
    this.a4 = v + 4; this.a5 = v + 5; this.a6 = v + 6; this.a7 = v + 7;
    this.a8 = v + 8; this.a9 = v + 9; this.a10 = v + 10; this.a11 = v + 11;
    this.a12 = v + 12; this.a13 = v + 13; this.a14 = v + 14; this.a15 = v + 15;
    this.a16 = v + 16; this.a17 = v + 17; this.a18 = v + 18; this.a19 = v + 19;
}

// Explicit AOT CSE aliasing check: `alias` and `o` refer to the same object while
// `PIC_ADD_INLINE` transitions `o`'s shape in a `NewObject` factory.
function aliasInitCheck(x) {
    const o = {};
    const alias = o;
    o.p0 = x;
    const before = alias.p1;
    o.p1 = x + 10;
    const after = alias.p1;
    o.p2 = x + 20;
    alias.p3 = x + 30;
    return (before === undefined ? 1 : 0) + after + o.p3;
}

let sum = 0;
for (let i = 0; i < 40; i++) {
    const n = new Ctor20(i);
    const sp = { ...n, a0: i * 2 };
    const asEmpty = Object.assign({}, n);
    const asMerge = Object.assign({ a0: -1, pre: 3 }, n);
    const { a0, a1, a2, a3, ...rest16 } = n;
    sum += sp.a19 + asEmpty.a18 + asMerge.pre + asMerge.a0 + rest16.a19 + a0 + a1 + a2 + a3 + aliasInitCheck(i);
}

// __proto__ isolation between spread and Object.assign in AOT.
const customProto = { tag: 55 };
const protoSrc = {};
Object.defineProperty(protoSrc, "__proto__", {
    value: customProto,
    enumerable: true,
    writable: true,
    configurable: true,
});
protoSrc.v = 9;
let protoOk = true;
for (let i = 0; i < 6; i++) {
    const sp = { ...protoSrc };
    const asObj = Object.assign({}, protoSrc);
    if (Object.getPrototypeOf(sp) !== Object.prototype) protoOk = false;
    if (Object.getOwnPropertyDescriptor(sp, "__proto__").value !== customProto) protoOk = false;
    if (Object.getPrototypeOf(asObj) !== customProto || asObj.tag !== 55) protoOk = false;
}

// Array-index key order and setter vs CreateDataProperty.
const idxSrc = { b: 1, "2": 2, "0": 3, a: 4, "10": 5 };
const spIdx = { ...idxSrc };
const asIdx = Object.assign({}, idxSrc);
let setHit = 0;
const setterTarget = { set a(v) { setHit += v; } };
Object.assign(setterTarget, idxSrc);

// Object.prototype setter invalidation after warming assign_cache.
const warm = { k0: 1, k1: 2, k2: 3, k3: 4, k4: 5, k5: 6, k6: 7, k7: 8, k8: 9, k9: 10 };
for (let i = 0; i < 5; i++) Object.assign({}, warm);
let protoSetterHit = 0;
Object.defineProperty(Object.prototype, "k4", {
    set(v) { protoSetterHit += v; },
    configurable: true,
});
const aAfter = Object.assign({}, warm);
const sAfter = { ...warm };
delete Object.prototype.k4;

print([
    sum,
    protoOk,
    Object.keys(spIdx).join(":"),
    Object.keys(asIdx).join(":"),
    setHit,
    protoSetterHit,
    Object.prototype.hasOwnProperty.call(aAfter, "k4"),
    sAfter.k4,
].join(","));
"#;

    let ibc = compile_js(src);
    let (interp_out, interp_fuel) = run_interpreted(&ibc, false, false);
    let (interp_gc_out, interp_gc_fuel) = run_interpreted(&ibc, true, false);
    let (interp_step_out, interp_step_fuel) = run_step_fuel_interp(&ibc, 61, false);
    assert_eq!(interp_gc_out, interp_out, "interp gc_stress mismatch");
    assert_eq!(interp_step_out, interp_out, "interp step_fuel mismatch");
    assert_eq!(
        interp_step_fuel, interp_fuel,
        "interp step_fuel fuel mismatch"
    );

    let rt = ensure_aot_rt_lib();
    let dir = TempDir::new("all");
    for ubsan in [false, true] {
        let bin = dir
            .path()
            .join(if ubsan { "obj_ubsan" } else { "obj_o2" })
            .with_extension(EXE_EXTENSION);
        compile_aot_binary(
            &ibc,
            &bin,
            &CompileAotOptions {
                rt_lib_path: Some(rt.clone()),
                ubsan,
                ..Default::default()
            },
        )
        .expect("compile_aot_binary failed");

        let (aot_out, aot_fuel) = run_aot_bin(&bin, false, None, false);
        assert_eq!(aot_out, interp_out, "aot ubsan={ubsan} output mismatch");
        assert_eq!(aot_fuel, interp_fuel, "aot ubsan={ubsan} fuel mismatch");

        let (aot_gc_out, aot_gc_fuel) = run_aot_bin(&bin, true, None, false);
        assert_eq!(
            aot_gc_out, interp_out,
            "aot ubsan={ubsan} gc_stress output mismatch"
        );
        assert_eq!(
            aot_gc_fuel, interp_gc_fuel,
            "aot ubsan={ubsan} gc_stress fuel mismatch"
        );

        let (aot_step_out, aot_step_fuel) = run_aot_bin(&bin, false, Some(61), false);
        assert_eq!(
            aot_step_out, interp_out,
            "aot ubsan={ubsan} step_fuel output mismatch"
        );
        assert_eq!(
            aot_step_fuel, interp_fuel,
            "aot ubsan={ubsan} step_fuel fuel mismatch"
        );
    }
}

#[test]
fn aot_fast_ctor_array_and_rollback_alloc_parity_guards_oom() {
    // Exercises zero-arg built-in `new Array()` / `Array()` and numeric `NewArrayWithBuffer`
    // (`[]`, `[1, 2.5]`) in fast_ctor and fast_leaf, plus nursery rollback on late bailout,
    // non-dict late global transition, dict-shaped global `mega_get` own-data hits (after delete
    // and >160 extra globals), lexical shadowing, global Array replacement, global getter
    // redefinition, deleted global, exact fuel parity, GC stress, UBSan, and OOM containment.
    let src = r#"
class Bag {
  constructor(tag) {
    this.tag = tag;
    this.a = new Array();
    this.b = Array();
    this.c = [];
    this.d = [1, 2.5];
    this.m = {};
    this.m.k = tag + 1;
  }
}
function LateBail(x) {
  this.items = new Array();
  this.extra = [];
  this.val = x + 1;
}
function makeLeafRow() { return []; }
function makeLeafArray() { return new Array(); }

let out = [];
// 1. Warm & run fast_ctor + fast_leaf allocations (including boxed doubles and overflow globals).
let acc = 0;
for (let i = 0; i < 32; i++) {
  let b = new Bag(i + 0.25);
  b.a.push(i);
  b.b.push(i + 1);
  b.c.push(i + 2);
  let r1 = makeLeafRow();
  let r2 = makeLeafArray();
  acc += b.a[0] + b.b[0] + b.c[0] + b.d[1] + b.m.k + r1.length + r2.length;
}
out.push(acc);

// 2. Non-dict global shape transition (late global property addition) re-warms monomorphic PIC.
globalThis.lateAddedProp = 123;
let bLate = new Bag(2);
let bLate2 = new Bag(4);
out.push(bLate.tag + ":" + bLate2.tag + ":" + Array.isArray(bLate2.a));

// 3. Dict-shaped global (delete + >160 extra globals) hits own-data mega_get in fast_ctor/leaf.
globalThis.tmpDel = 1;
delete globalThis.tmpDel;
for (let k = 0; k < 180; k++) globalThis["extra_g_" + k] = k;
let dictAcc = 0;
for (let i = 0; i < 16; i++) {
  let bd = new Bag(i);
  dictAcc += bd.a.length + bd.b.length + bd.c.length + bd.d.length + makeLeafArray().length + bd.tag;
}
out.push(dictAcc);

// 4. Late bailout inside fast_ctor (string addition + prototype setter) must roll back nursery
//    allocations cleanly with zero duplicate side effects.
let setHits = 0;
for (let i = 0; i < 8; i++) new LateBail(i);
let lbStr = new LateBail("hi");
out.push(lbStr.val + ":" + Array.isArray(lbStr.items) + ":" + Array.isArray(lbStr.extra));
Object.defineProperty(LateBail.prototype, "val", {
  set(v) { setHits++; this._v = v * 2; },
  get() { return this._v; },
  configurable: true,
});
let lbSet = new LateBail(10);
out.push(lbSet.val + ":" + setHits + ":" + Array.isArray(lbSet.items));

// 5. Lexical shadowing of Array must invoke the shadowing constructor.
function makeShadowed() {
  function Array() { this.shadowed = 99; }
  return function ShadowBag() { this.elms = new Array(); };
}
let ShadowBag = makeShadowed();
out.push(new ShadowBag().elms.shadowed);

// 6. Global replacement of Array must bail and call the replacement.
const OrigArray = globalThis.Array;
let repCalls = 0;
globalThis.Array = function FakeArray() { repCalls++; return { fake: repCalls }; };
let bRep = new Bag(5);
out.push(bRep.a.fake + ":" + bRep.b.fake + ":" + OrigArray.isArray(bRep.c) + ":" + repCalls);

// 7. Global Array redefined as an accessor getter (on dict global) must bail and invoke getter.
let getHits = 0;
Object.defineProperty(globalThis, "Array", {
  configurable: true,
  get() { getHits++; return OrigArray; },
});
let bGet = new Bag(7);
out.push(OrigArray.isArray(bGet.a) + ":" + OrigArray.isArray(bGet.b) + ":" + getHits);

// 8. Deleted global Array must bail and throw ReferenceError; inherited getter on
//    Object.prototype must bail and invoke the prototype getter; restoring resumes dict mega_get.
delete globalThis.Array;
let delErr = "none";
try { new Bag(1); } catch (e) { delErr = e.name; }
let protoGetHits = 0;
Object.defineProperty(Object.prototype, "Array", {
  configurable: true,
  get() { protoGetHits++; return OrigArray; },
});
let bProto = new Bag(8);
delete Object.prototype.Array;
globalThis.Array = OrigArray;
let bOk = new Bag(3);
let bOk2 = new Bag(6);
out.push(delErr + ":" + OrigArray.isArray(bProto.a) + ":" + protoGetHits + ":" + OrigArray.isArray(bOk.a) + ":" + OrigArray.isArray(bOk2.a) + ":" + bOk.d[0]);

print(out.join("|"));
"#;

    let ibc = compile_js(src);
    let c_src = ibex_aot::emit_c_module(&ibc).expect("emit_c_module failed");
    let extract_helper_body = |prefix: &str| -> String {
        let start = c_src
            .find(prefix)
            .unwrap_or_else(|| panic!("missing emitted helper matching {prefix}"));
        let rest = &c_src[start..];
        let end = rest.find("#undef FL_BAIL").expect("missing #undef FL_BAIL");
        rest[..end].to_owned()
    };
    let view = ibex_bc::verify_module_header(&ibc).expect("verify");
    let find_fn = |name: &str| -> u32 {
        (0..view.header.num_functions)
            .find(|&id| {
                let meta = view.function_meta(id).unwrap();
                view.string_entry(meta.name_str)
                    .is_some_and(|se| !se.is_two_byte && se.raw == name.as_bytes())
            })
            .unwrap_or_else(|| panic!("function {name} not found"))
    };
    let bag_body = extract_helper_body(&format!("int ibex_aot_fast_ctor_{}(", find_fn("Bag")));
    assert!(
        bag_body.contains("vm->array_ctor")
            && bag_body.contains("inline_try_array_ctor_fast(vm, cage, NULL, 0u, &r")
            && bag_body.contains("inline_new_array_buf_fast(vm, cage, ")
            && bag_body.contains("vm->mega_get["),
        "expected rollback-safe array alloc + dict mega_get inside Bag fast_ctor body:\n{bag_body}"
    );
    let leaf_row_body = extract_helper_body(&format!(
        "int ibex_aot_fast_leaf_{}(",
        find_fn("makeLeafRow")
    ));
    assert!(
        leaf_row_body.contains("inline_new_array_buf_fast(vm, cage, "),
        "expected inline_new_array_buf_fast inside makeLeafRow fast_leaf body"
    );
    let leaf_arr_body = extract_helper_body(&format!(
        "int ibex_aot_fast_leaf_{}(",
        find_fn("makeLeafArray")
    ));
    assert!(
        leaf_arr_body.contains("inline_try_array_ctor_fast(vm, cage, NULL, 0u, &r"),
        "expected inline_try_array_ctor_fast inside makeLeafArray fast_leaf body"
    );

    let (interp_out, interp_fuel) = run_interpreted(&ibc, false, false);
    let (interp_gc_out, interp_gc_fuel) = run_interpreted(&ibc, true, false);
    let (interp_step_out, interp_step_fuel) = run_step_fuel_interp(&ibc, 11, false);
    assert_eq!(interp_gc_out, interp_out, "interp gc_stress mismatch");
    assert_eq!(interp_step_out, interp_out, "interp step_fuel mismatch");
    assert_eq!(
        interp_step_fuel, interp_fuel,
        "interp step_fuel fuel mismatch"
    );

    let rt = ensure_aot_rt_lib();
    let dir = TempDir::new("fast_ctor_array_rollback");
    for ubsan in [false, true] {
        let bin = dir
            .path()
            .join(if ubsan { "arr_ubsan" } else { "arr_o2" })
            .with_extension(EXE_EXTENSION);
        compile_aot_binary(
            &ibc,
            &bin,
            &CompileAotOptions {
                rt_lib_path: Some(rt.clone()),
                ubsan,
                ..Default::default()
            },
        )
        .expect("compile_aot_binary failed");

        let (aot_out, aot_fuel) = run_aot_bin(&bin, false, None, false);
        assert_eq!(aot_out, interp_out, "aot ubsan={ubsan} output mismatch");
        assert_eq!(aot_fuel, interp_fuel, "aot ubsan={ubsan} fuel mismatch");

        let (aot_gc_out, aot_gc_fuel) = run_aot_bin(&bin, true, None, false);
        assert_eq!(
            aot_gc_out, interp_out,
            "aot ubsan={ubsan} gc_stress output mismatch"
        );
        assert_eq!(
            aot_gc_fuel, interp_gc_fuel,
            "aot ubsan={ubsan} gc_stress fuel mismatch"
        );

        let (aot_step_out, aot_step_fuel) = run_aot_bin(&bin, false, Some(11), false);
        assert_eq!(
            aot_step_out, interp_out,
            "aot ubsan={ubsan} step_fuel output mismatch"
        );
        assert_eq!(
            aot_step_fuel, interp_fuel,
            "aot ubsan={ubsan} step_fuel fuel mismatch"
        );
    }

    // 9. Tight-heap OOM containment: allocating inside fast_ctor under a small heap cap must bail
    //    to the slow path and exit cleanly with code 1 + OOM diagnostic (never crash or UB).
    let oom_src = r#"
function Node(i) { this.i = i; this.elms = new Array(); this.buf = [1, 2]; }
let keep = [];
for (let i = 0; i < 200000; i++) keep.push(new Node(i));
print(keep.length);
"#;
    let oom_ibc = compile_js(oom_src);
    let oom_bin = dir.path().join("arr_oom_ub").with_extension(EXE_EXTENSION);
    compile_aot_binary(
        &oom_ibc,
        &oom_bin,
        &CompileAotOptions {
            rt_lib_path: Some(rt),
            ubsan: true,
            ..Default::default()
        },
    )
    .expect("OOM AOT UBSan compile failed");
    let oom_out = Command::new(&oom_bin)
        .args(["--max-heap-mb", "4"])
        .output()
        .expect("run OOM AOT bin");
    let stderr = String::from_utf8_lossy(&oom_out.stderr);
    assert_eq!(
        oom_out.status.code(),
        Some(1),
        "expected exit code 1 on OOM, got {:?}; stderr: {stderr}",
        oom_out.status
    );
    assert!(
        stderr.contains("ibex3-aot: out of memory"),
        "expected explicit OOM diagnostic in stderr, got: {stderr}"
    );
    assert!(
        !stderr.contains("runtime error:"),
        "UBSan error during fast_ctor OOM: {stderr}"
    );
}

#[test]
fn projected_pair_preserves_getters_escape_and_fuel() {
    let ibc = compile_js(
        r#"
function probe(a,k) {
  const v = a[k];
  if (typeof v === 'object') return v;
  if (typeof v === 'function') return {left:v,right:undefined};
  return {left:a.left,right:a.right};
}
function changed(a,k) { return {right:a.left,left:a.right} }
function project(fn,a,k) {
  const {right,left} = fn(a,k);
  if (typeof left === 'function') return left();
  return (Object.is(left,-0)?'-0':left)+','+right;
}
function escape(fn,a,k) {
  const pair=fn(a,k);
  const {right,left}=pair;
  pair.saved=left+right;
  return pair;
}
const row={left:1,right:2}, out=[];
let calls=0;
for (let i=0;i<64;i++) out.push(project(probe,row,'missing'));
out.push(project(changed,row,'missing'));
out.push(project(probe,{left:-0,right:2.5},'missing'));
out.push(project(probe,{k(){return 33}},'k'));
out.push(project(probe,[row],0));
out.push(project(probe,{get k(){calls++;return 3},
  get left(){calls++;this.right=91;return 12},right:7},'k'));
try { project(probe,{get right(){calls++;throw 41}},'missing') }
catch(e) { out.push(e) }
out.push(calls,escape(probe,row,'missing').saved);
print(out.join('|'));
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let find = |name: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                let meta = view.function_meta(id).unwrap();
                view.string_to_rust(meta.name_str).as_deref() == Some(name)
            })
            .unwrap()
    };
    let mut data = format!("# hash={:x}\n", ibex_aot::fnv1a64(&ibc));
    for caller in [find("project"), find("escape")] {
        let fa = ibex_aot::analyze::analyze_function(&view, caller).unwrap();
        let call = fa
            .insts
            .iter()
            .find(|op| matches!(op.op, ibex_bc::DecodedOp::Call2 { .. }))
            .unwrap();
        data.push_str(&format!(
            "call {caller} {} {} 64\n",
            call.pc + call.len - 1,
            find("probe")
        ));
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(
            ibex_aot::pgo_feedback::parse_pgo_feedback(&data).unwrap(),
        )),
        ..Default::default()
    };
    let c = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert_eq!(c.matches("goto L_pair_after_").count(), 2);
    let expected = run_interpreted(&ibc, false, false);
    assert!(expected.0.ends_with("|2,1|-0,2.5|33|1,2|12,91|41|3|3"));
    let dir = TempDir::new("pair");
    let bin = dir.path().join("pair").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    for (stress, step) in [
        (false, None),
        (true, None),
        (false, Some(1)),
        (false, Some(17)),
    ] {
        assert_eq!(run_aot_bin(&bin, stress, step, false), expected);
    }
}

#[test]
fn checked_rest_apply_rechecks_live_methods_before_eliding_the_array() {
    // @ref LLP 0037.000#42 — recover at entry before any getter or application.
    let ibc = compile_js(
        r#"
function check() {
    "use strict";
    function read(i) { return this[i < 0 ? this.length + i : i] }
    const choices = [read];
    function select() {
        if (Array.isArray(this) || typeof this === "string") return choices[0];
    }
    const bind = (name, pick) => (flag, owner, ...args) =>
        flag | 1 && owner == null ? undefined : (pick.call(owner) ?? owner[name]).apply(owner, args);
    const fn = bind("at", select), xs = [2, 5, 7], results = [];
    for (let k = 0; k < 64; k++) if (fn(0,xs,-1) !== 7) throw 1;
    results.push(fn(0,xs,0));
    read.apply = function(owner, args) { return args[0] + args.length };
    results.push(fn(0,xs,8));
    delete read.apply;
    const saved = Array.isArray;
    Array.isArray = () => false;
    xs.at = () => 11;
    results.push(fn(0,xs,0));
    Array.isArray = saved;
    choices[0] = function() { return 13 };
    results.push(fn(0,xs,-1));
    choices[0] = read;
    xs[-1] = 17;
    results.push(fn(0,xs,-4));
    let calls = 0;
    Object.defineProperty(xs, "2", {get() { ++calls; throw 19 }});
    try { fn(0,xs,-1) } catch (e) { results.push(e) }
    results.push(calls);
    console.log(results.join(","));
}
check();
"#,
    );
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains("if (ibex_aot_try_forward_rest("));
    let dir = TempDir::new("forward");
    let bin = dir.path().join("forward").with_extension(EXE_EXTENSION);
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
    )
    .unwrap();
    let expected = run_interpreted(&ibc, false, false);
    assert!(expected.0.ends_with("2,9,11,13,17,19,1"));
    for (stress, step) in [
        (false, None),
        (true, None),
        (false, Some(1)),
        (false, Some(17)),
    ] {
        assert_eq!(run_aot_bin(&bin, stress, step, false), expected);
    }
}

// @ref LLP 0037.000#45 — an uncommitted path must not consume fuel or replay the getter.
#[test]
fn profiled_subgraph_rechecks_descendants_and_commits_cursor_once() {
    use ibex_bc::DecodedOp::*;
    let ibc = compile_js(
        r#"
function first(row) { return row.kind === 'yes'; }
function both(row) { return first(row) || Array.isArray(row); }
function classify(fn, row) { return fn(row); }
let token = -1;
class Cursor {
    constructor() {
        this.a=1; this.b=2; this.c=3; this.d=4; this.e=5; this.f=6;
        this.pos=0; this.cached=token; this.view=new DataView(new ArrayBuffer(8));
    }
    check(n) { const end=this.pos+n; if(this.view.byteLength < end) this.grow(end); }
    grow(end) { throw end; }
    write(x) { this.check(1); this.view.setUint8(this.pos,x); this.pos++; }
    read() { const b=this.view.getUint8(this.pos); this.pos++; return b; }
    peek() { if (this.cached === token) this.cached=this.read(); return this.cached; }
}
function store(c,n) { c.write(n); }
function look(c) { return c.peek(); }
const c=new Cursor(), result=[];
let calls=0, score=0;
for (let i=0; i<32; i++) {
    if (classify(both,{kind:'yes'})) score++;
    if (classify(both,[])) score++;
    c.pos=0;
    store(c,i);
    c.pos=0; c.cached=token;
    if (look(c)!==i || look(c)!==i || c.pos!==1) throw 111;
}
result.push(score);
for (let i=0;i<50;i++) {
    const t=new Cursor();
    t.view.setUint8(0,209);
    if(look(t)!==209 || look(t)!==209 || t.pos!==1) throw 112;
}
const probe=new Cursor();
probe.pos=8;
try { look(probe); } catch(e) { result.push(probe.pos,probe.cached); }
probe.pos=0;
let reads=0;
const readByte=DataView.prototype.getUint8;
DataView.prototype.getUint8=function(i){reads++;return 77;};
result.push(look(probe),probe.pos,reads);
DataView.prototype.getUint8=readByte;
probe.cached=token;
Object.defineProperty(probe,'pos',{get(){reads++;throw 88;}});
try {look(probe);}catch(e){result.push(e,reads,probe.cached);}
result.push(classify(both,{get kind() {calls++; return 'yes'}}));
try { classify(both,{get kind() {calls++; throw 73}}) } catch(e) {result.push(e)}
result.push(classify(x=>false,{}));
const saved=Array.isArray;
Array.isArray=x=>{calls++;return true};
result.push(classify(both,{kind:'no'}));
Array.isArray=saved;
first=x=>{calls++;return true};
result.push(classify(both,{kind:'no'}));
c.pos=8;
try {store(c,88)} catch(e){result.push(e,c.pos)}
token=-7; c.pos=0; c.cached=token;
c.read=()=>{calls++;return 55};
result.push(look(c),c.pos,calls);
c.check=()=>{calls++; throw 61};
try {store(c,99)} catch(e){result.push(e,c.pos,c.view.getUint8(0),calls)}
print(result.join(','));
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let find = |s: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(s)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::pgo_feedback::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for (caller, callee) in [
        ("classify", "both"),
        ("both", "first"),
        ("look", "peek"),
        ("store", "write"),
    ] {
        let id = find(caller);
        let fa = ibex_aot::analyze::analyze_function(&view, id).unwrap();
        let inst = fa
            .insts
            .iter()
            .find(|i| {
                matches!(
                    i.op,
                    Call1 { .. } | CallProp0 { .. } | CallProp1 { .. } | CallThis1 { .. }
                )
            })
            .unwrap();
        fb.mono_calls
            .insert((id, (inst.pc + inst.len - 1) as u32), (find(callee), 1000));
    }
    // @ref LLP 0037.000#72 — force the overflow profile. The live
    // layouts, writable slots, sentinel and nested method still decide.
    for ic in [0, 2] {
        fb.ic_kinds
            .insert((find("peek"), ic), ibex_aot::IcFeedbackKind::MonoOwnOverflow);
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains("ticks = ibex_memo_read_byte("));
    assert!(code.contains(&format!("ibex_aot_region_{}(vm,cage,cv", find("first"))));
    assert!(code.contains(&format!("ibex_aot_region_{}(vm,cage,r", find("both"))));
    assert_eq!(
        code.matches("ticks = ibex_aot_try_checked_method(").count(),
        2
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "64,8,-1,77,1,1,88,2,-1,true,73,false,true,true,9,8,55,0,5,61,0,31,6"
    );
    let dir = TempDir::new("subgraph");
    let bin = dir.path().join("subgraph").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 5, 17, 67] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}

// @ref LLP 0037.000#48 — worklist exits must not repeat callback or prototype effects.
#[test]
fn aot_virtual_worklist_rolls_back_before_observable_effects() {
    use ibex_aot::analyze::DecodedOp::Call1;
    let ibc = compile_js(
        r#"
let log='', hits=0;
function descend(x) { return Array.isArray(x); }
function visit(root, fn) {
    const todo = [root];
    while (todo.length > 0) {
        const x = todo.pop();
        if (fn(x)) {
            for (let j = x.length - 1; j >= 0; --j) todo.push(x[j]);
        }
    }
}
function escapes(root,fn) {
    const todo=[root];
    while (todo.length > 0) {
        const x=todo.pop();
        if (fn(todo)) todo.push(x[0]);
    }
}
function second(root,fn) {
    const todo=[root];
    while (todo.length > 0) {
        const x=todo.pop();
        if (fn(x)) todo.push(x[0]);
    }
}
function extra(root,fn) {
    const todo=[root];
    while (todo.length > 0) {
        const x=todo.pop();
        if (fn(x)) todo.push(root[0]);
        else return [x];
    }
}
function iterate(root,fn) {
    const todo=[root];
    while (todo.length > 0) {
        const x=todo.pop();
        if (fn(x)) for (const child of x) todo.push(child[0]);
    }
}
const tree = [['a','b'], ['c'], []];
for (let i=0; i<30; ++i) visit(tree,descend);
let wide = []; for (let i=0; i<600; i++) wide.push('x');
visit(wide,descend);
visit(tree,x=>{hits++;return Array.isArray(x)});
try { visit(tree,x=>{hits++; if(x==='c') throw 13; return Array.isArray(x)}) } catch(e) {log+=e}
const a=[1,2,3];
Object.defineProperty(a,1,{get(){hits++;throw 17}});
try { visit(a,descend) } catch(e) {log+=e}
const saved=Array.isArray;
Array.isArray=x=>{hits++;return false};
visit(tree,descend);
Array.isArray=saved;
const push=Array.prototype.push, pop=Array.prototype.pop;
Array.prototype.push=function(x){ hits++; throw 23 };
try {visit(tree,descend)} catch(e){log+=e}
Array.prototype.push=push;
Array.prototype.pop=function(){ hits++; throw 29 };
try {visit(tree,descend)} catch(e){log+=e}
Array.prototype.pop=pop;
const hole = new Array(3);
Object.defineProperty(Array.prototype,2,{get(){hits++;throw 31},configurable:true});
try {visit(hole,descend)} catch(e){log+=e}
delete Array.prototype[2];
Object.defineProperty(Array.prototype,1,{set(x){hits++;throw 37},configurable:true});
try {visit(tree,descend)} catch(e){log+=e}
delete Array.prototype[1];
visit(tree,descend);
print(log,hits);
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let find = |s: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(s)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for caller in ["visit", "escapes", "extra", "iterate", "second"] {
        let id = find(caller);
        let fa = ibex_aot::analyze::analyze_function(&view, id).unwrap();
        let inst = fa
            .insts
            .iter()
            .find(|i| matches!(i.op, Call1 { .. }))
            .unwrap();
        fb.mono_calls.insert(
            (id, (inst.pc + inst.len - 1) as u32),
            (find("descend"), 1000),
        );
    }
    let mut unknown = fb.clone();
    for (id, _) in unknown.mono_calls.values_mut() {
        *id = u32::MAX;
    }
    let invalid = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(unknown)),
        ..Default::default()
    };
    let cold = ibex_aot::emit_c_module_with_options(&ibc, &invalid).unwrap();
    assert!(!cold.contains("wl_run_"));
    assert!(!cold.contains("ibex_aot_fn_4294967295"));
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("wl_run_{}(vm", find("visit"))));
    assert!(code.contains(&format!("wl_run_{}(vm", find("second"))));
    for caller in ["escapes", "extra", "iterate"] {
        assert!(!code.contains(&format!("wl_run_{}(vm", find(caller))));
    }
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "131723293137 19");
    let dir = TempDir::new("worklist");
    let bin = dir.path().join("worklist").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    // Hard limits can fail midway through the virtual traversal or while
    // recovering at its entry. Compare with the same runtime's empty table.
    let baseline = dir.path().join("empty").with_extension(EXE_EXTENSION);
    let empty = ibex_aot::EmitOptions {
        compile_mask: Some(vec![false; view.header.num_functions as usize]),
        ..Default::default()
    };
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &baseline,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
        &empty,
    )
    .unwrap();
    for limit in [19, 133, 1500, expected.1 - 1, expected.1 + 1] {
        let execute = |exe: &Path| {
            let result = Command::new(exe)
                .args([
                    "--no-lockdown",
                    "--print-fuel",
                    "--fuel",
                    &limit.to_string(),
                ])
                .output()
                .unwrap();
            (result.status.code(), result.stdout, result.stderr)
        };
        assert_eq!(execute(&bin), execute(&baseline), "fuel {limit}");
    }
    for grant in [3, 37, 512] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}

// @ref LLP 0037.000#54 — a cached relative getter still observes the current target.
#[test]
fn aot_relative_getter_keeps_live_captures_and_hooks() {
    let ibc = compile_js(
        r#"
function probe() {
  "use strict";
  function read(i) { return this[i < 0 ? this.length + i : i] }
  const choices = [read], log = [];
  function choose() {
    if (Array.isArray(this) || typeof this === "string") return choices[0];
  }
  const bind = (key, select) => (flag, value, ...args) =>
      flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args);
  let fn = bind("at", choose);
  class Row { get last() { return fn(0, this.data, -1) } }
  const row = new Row();
  const xs = row.data = [1, 2];
  for (let k=0; k<40; k++) { xs[1]=k; if(row.last !== k) throw 1 }
  log.push(row.last);
  const saved = Array.isArray;
  Array.isArray = function(){ log.push(3); return true };
  log.push(row.last);
  Array.isArray = saved;
  choices[0] = i => i + 5;
  log.push(row.last);
  choices[0] = read;
  read.apply = function() { return 6 };
  log.push(row.last);
  delete read.apply;
  choose.call = function(){ return () => 7 };
  log.push(row.last);
  delete choose.call;
  Object.defineProperty(xs, "1", { get() {log.push(8); throw 9} });
  try { log.push(row.last) } catch(e){log.push(e)}
  fn = (a,b,c) => 10;
  log.push(row.last);
  print(log.join(','));
}
probe();
"#,
    );
    let dir = TempDir::new("relative-parent");
    let bin = dir.path().join("relative").with_extension(EXE_EXTENSION);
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
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "39,3,39,4,6,7,8,9,10");
    for stress in [true, false] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 2, 3, 4, 5, 18, 67] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}

// @ref LLP 0037.000#55 — a slow second write cannot repeat the first or lose the next input.
fn packed_rows_binary(driver: &str) -> (Vec<u8>, TempDir, PathBuf) {
    let source = r#"
function split(row,k) {
  const v=row[k];
  if (typeof v==='object') return v;
  return {one:row.one,two:row.two};
}
function mapRows(xs,a,b,fn,k) {
  let seen=false;
  for(let i=0; i<xs.length; ++i) {
    const {one,two}=fn(xs[i],k);
    seen ||= one!=null || two!=null;
    a[i]=one;
    b[i]=two;
  }
  return seen;
}
"#;
    let ibc = compile_js(&[source, driver].concat());
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let find = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let id = find("mapRows");
    let f = ibex_aot::analyze::analyze_function(&view, id).unwrap();
    let inst = f
        .insts
        .iter()
        .find(|i| matches!(i.op, ibex_bc::DecodedOp::Call2 { .. }))
        .unwrap();
    let mut fb = ibex_aot::pgo_feedback::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    fb.mono_calls
        .insert((id, (inst.pc + inst.len - 1) as u32), (find("split"), 512));
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(
        code.contains("row_store(vm,cage,") && code.contains("row_absent(vm,shape,"),
        "{:?}",
        f.insts.iter().map(|x| x.op).collect::<Vec<_>>()
    );
    let dir = TempDir::new("packed-rows");
    let bin = dir.path().join("rows").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    (ibc, dir, bin)
}

#[test]
fn aot_packed_rows_remember_young_values_across_recovery() {
    let (ibc, _dir, bin) = packed_rows_binary(
        r#"
// Fill enough arrays to outlive the 4 MiB nursery without GC stress,
// which would disable the optimized loop.
function churn() {
  let scratch;
  for(let i=0; i<2048; ++i) scratch=new Array(1024).fill(i);
  return scratch[5];
}
const a=[null,null], b=[null,null];
function exercise() {
  const warm=[{one:1,two:2},{one:3,two:4}];
  for(let i=0;i<20;i++) mapRows(warm,a,b,split,'key');
  churn();
  const shared={value:42};
  const xs=[{one:shared,two:shared},{get key(){throw 97}}];
  try { mapRows(xs,a,b,split,'key') } catch(e) { if(e!==97) throw e }
}
exercise();
churn();
print([a[0]===b[0],a[0].value,b[0].value,a[1],b[1]].join(','));
"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "true,42,42,3,4");
    assert_eq!(run_aot_bin(&bin, false, None, false), expected);
}

#[test]
fn aot_packed_rows_commit_at_the_original_backedge() {
    let (ibc, _dir, bin) = packed_rows_binary(
        r#"
const xs = new Array(4), log=[];
for(let i=0;i<4;i++)xs[i]={one:i+1,two:i+11};
const a=[null,null,null,null], b=[null,null,null,null];
for(let j=0;j<20;j++)if(!mapRows(xs,a,b,split,'key'))throw 11;
log.push(a.join(''),b.join(''));
const alias=xs.slice();
mapRows(alias,alias,alias,split,'key');
log.push(alias.join(''));
mapRows(xs,a,b,(x,k)=>({one:x.two,two:x.one}),'key');
log.push(b.join(''));
xs[1]={one:8,two:9,get key(){log.push(a[0]);return 0}};
mapRows(xs,a,b,split,'key');
log.push(b[1]);
xs[1]=xs[0];
xs[2].key={get one() { log.push(42);return 4 },two:5};
mapRows(xs,a,b,split,'key');
delete xs[2].key;
Object.defineProperty(b,'2',{set(v){log.push(a[2],v);throw 31}});
try {mapRows(xs,a,b,split,'key')} catch(e){log.push(e)}
log.push(a[2],a[3]);
print(log.join(','));
"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "1234,11121314,11121314,1234,1,9,42,3,13,31,3,4");
    for stress in [true, false] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 4, 5, 7, 16, 91] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}

// @ref LLP 0037.000#52 — exercise ordinary reads, a read nested inside
// a speculative caller, and a later miss after the first getter succeeds.
#[test]
fn aot_cached_length_getter_in_profiled_call_tree() {
    use ibex_aot::analyze::DecodedOp::*;
    let ibc = compile_js(
        r#"
class Box {
    get length() { return this.n + 1; }
    top() { return this.value; }
}
function probe(box) {
    if (box.length > 0) return box.top();
    return false;
}
function invoke(box) { return probe(box); }
const got = [], box = new Box();
box.value = 4;
let reads = 0, total = 0;
for (let i = 0; i < 12; i++) {
    box.n = i;
    total += box.length + invoke(box);
}
got.push(total);
Object.defineProperty(box, 'top', {get() { reads++; return () => 9; }});
got.push(invoke(box), reads);
box.n = { valueOf() { reads++; return -1; } };
got.push(invoke(box), reads);
Object.defineProperty(Box.prototype, 'length', { get() { reads++; throw 31; } });
try { invoke(box); } catch (e) { got.push(e, reads); }
Object.defineProperty(box, 'length', {value: 0});
got.push(invoke(box), reads);
print(got.join(','));
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let find = |name: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::pgo_feedback::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for (caller, callee) in [("invoke", "probe"), ("probe", "top")] {
        let id = find(caller);
        let fa = ibex_aot::analyze::analyze_function(&view, id).unwrap();
        let call = fa
            .insts
            .iter()
            .find(|i| matches!(i.op, Call1 { .. } | CallProp0 { .. }))
            .unwrap();
        fb.mono_calls
            .insert((id, (call.pc + call.len - 1) as u32), (find(callee), 100));
    }
    let options = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options).unwrap();
    assert!(code.contains("_length_getter(vm,cage,"));
    assert!(code.contains("left,&lv)"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "126,9,1,false,2,31,3,false,3");
    let dir = TempDir::new("cached-length");
    let bin = dir
        .path()
        .join("cached-length")
        .with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &options,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 7, 37] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}

#[path = "aot_object_alloc_spread/records.rs"]
mod records;

#[path = "aot_object_alloc_spread/effects.rs"]
mod effects;
#[path = "aot_object_alloc_spread/materialize.rs"]
mod materialize;
#[path = "aot_object_alloc_spread/single_map.rs"]
mod single_map;
#[path = "aot_object_alloc_spread/empty_pair.rs"]
mod empty_pair;
#[path = "aot_object_alloc_spread/encode_region.rs"]
mod encode_region;
#[path = "aot_object_alloc_spread/pop.rs"]
mod pop;
#[path = "aot_object_alloc_spread/reverse.rs"]
mod reverse;


// @ref LLP 0037.000#63 — pay only the byte comparisons that take the loop backedge.
#[test]
fn aot_byte_comparison_respects_view_bounds_and_early_exit() {
    let ibc = compile_js(
        r#"
class Index {
  find(records, bytes, offset, length) {
    outer: for (const record of records) {
      const key = record.bytes;
      for (let j = 0; j < length; j++) {
        if (key[j] !== bytes[offset + j]) continue outer;
      }
      return record.name;
    }
    return "-";
  }
}
const index = new Index(), got = [];
const data = new Uint8Array([91,92,93,10,20,30,40,94]);
const input = data.subarray(2,7);
const first = {name:"first", bytes:new Uint8Array([11,20,30,40])};
const last = {name:"last", bytes:new Uint8Array([10,20,30,41])};
const same = {name:"same", bytes:new Uint8ClampedArray([55,10,20,30,40,66]).subarray(1,5)};
const alias = {name:"alias", bytes:data.subarray(3,7)};
got.push(index.find([first,last], input, 1, 4));
got.push(index.find([first,last,same], input, 1, 4));
got.push(index.find([alias], input, 1, 4));
got.push(index.find([last], input, 1, 3));
// The omitted last byte still matches in the backing store.
got.push(index.find([same], input.subarray(0,4), 1, 4));
got.push(index.find([same], new Uint16Array([0,10,20,30,40]), 1, 4));
got.push(index.find([{name:"signed", bytes:new Int8Array([-1])}], new Uint8Array([255]), 0, 1));
let reads = 0;
Object.defineProperty(alias, "bytes", {get() {
  ++reads;
  return {get 0() { ++reads; return 10; }, get 1() { ++reads; return 21; },
          get 2() { throw 42; }};
}});
got.push(index.find([alias,same], input, 1, 4), reads);
function firstDifference(key, bytes, off, start, n) {
    let i = start;
    for (; i < n; i++) {
        if (key[i] !== bytes[off+i]) break;
    }
    return i;
}
const base = data.subarray(3,7);
got.push(1/firstDifference(first.bytes,base,0,-0,4));
got.push(firstDifference(last.bytes,base,0,1,4));
print(got.join(","));
"#,
    );
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("budget <= end - start"));
    let dir = TempDir::new("byte-comparison");
    let bin = dir.path().join("scan").with_extension(EXE_EXTENSION);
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
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "-,same,alias,last,-,same,-,same,3,-Infinity,3");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 4, 5, 7, 19] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false),
            "step {step}"
        );
    }
}

// @ref LLP 0037.000#67 — a pair of missing fields may gain a getter
// between traversals, including one that throws after a committed row.
#[test]
fn aot_packed_rows_recheck_missing_fields() {
    let (ibc, _dir, bin) = packed_rows_binary(
        r#"
const proto={}, xs=[], log=[];
for (let i=0;i<8;++i) xs.push(Object.create(proto));
const a=Array(8).fill(null), b=Array(8).fill(null);
for (let j=0;j<8;++j) if(mapRows(xs,a,b,split,"key"))throw 1;
log.push(a[0]===undefined,b[7]===undefined);
proto.one=4;
xs[1].two=5;
mapRows(xs,a,b,split,"key");
log.push(a[0],b[1]);
delete proto.one;
delete xs[1].two;
mapRows(xs,a,b,split,"key");
let n=0;
Object.defineProperty(proto,"two",{get(){if(++n===2)throw 9;return 6;}});
try {mapRows(xs,a,b,split,"key")} catch(e){log.push(e)}
log.push(n,b[0],b[1]===undefined);
print(log.join(","));
"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "true,true,4,5,9,2,6,true");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 3, 11, 97] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}

#[path = "aot_object_alloc_spread/search.rs"]
mod search;
#[path = "aot_object_alloc_spread/virtual_rest.rs"]
mod virtual_rest;
#[path = "aot_object_alloc_spread/virtual_frames.rs"]
mod virtual_frames;
#[path = "aot_object_alloc_spread/transactions.rs"]
mod transactions;
#[path = "aot_object_alloc_spread/activation.rs"]
mod activation;
#[path = "aot_object_alloc_spread/cached_query.rs"]
mod cached_query;
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[path = "aot_object_alloc_spread/relative.rs"]
mod relative;
#[path = "aot_object_alloc_spread/sparse.rs"]
mod sparse;
#[path = "aot_object_alloc_spread/strings.rs"]
mod strings;
