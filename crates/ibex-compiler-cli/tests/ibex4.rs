//! @ref LLP 0037.000.000#4 — compare the linked machine code with the same
//! module and an empty native table. Set IBEX_AOT_CENSUS_LIB to an
//! ibex-aot-rt staticlib built with --features aot-census.
#![cfg(any(
    all(target_arch = "aarch64", target_os = "macos"),
    all(target_arch = "x86_64", target_os = "linux")
))]
#[path = "ibex4/cursor.rs"]
mod cursor;
#[path = "ibex4/effects.rs"]
mod effects;
#[path = "ibex4/metadata.rs"]
mod metadata;
#[path = "ibex4/probe.rs"]
mod probe;
use probe::check_entry;
#[path = "ibex4/primitives.rs"]
mod primitives;
#[path = "ibex4/private.rs"]
mod private;
#[path = "ibex4/relative.rs"]
mod relative;
#[path = "ibex4/restart.rs"]
mod restart;
#[path = "ibex4/windows.rs"]
mod windows;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const FIXTURE: &str = r#"
function score(row, visit, save) {
    const before = { x: row.x }
    row.visits += 1
    const weight = visit(row)
    if (weight === null) return save(before, before)
    return before.x * weight + row.y
}
function reduce(rows, visit, save) {
    let acc = 0
    for (let i = 0; i < rows.length; i++) acc += score(rows[i], visit, save)
    return acc
}
function save(a, b) {
    console.log("save", a === b, a.x)
    return a === b ? a.x : -1
}
function visitor(delta) {
    return function visit(r) {
        console.log("visit", r.visits, r.x, delta)
        r.x += 100
        r.y += delta
        if (r.mode === 1) throw "visit!"
        if (r.mode === 2) Object.defineProperty(r, "y", {
            get() { console.log("read y"); throw "y!" }
        })
        if (r.mode === 3) return {valueOf() { console.log("convert"); return 3 }}
        if (r.mode === 4) { delete r.y; Object.setPrototypeOf(r, { y: 11 }) }
        return r.visits === 1 ? 8 : null
    }
}
const a = visitor(2), b = visitor(-1)
const rows = [{ x:3, y:2, visits:0 }, { x:5, y:-1, visits:0 }]
console.log("sum", reduce(rows, a, save), reduce(rows, b, save))
console.log("string", reduce([{ x:"4", y:2, visits:0 }], a, save))
for (let i = 0; i < 5; i++) {
    const r = { x:3, y:2, visits:0, mode:i }
    try { console.log("ok", reduce([r], b, save)) }
    catch (e) { console.log("caught", e) }
    console.log("after", r.visits, r.x)
}
// Keep an arithmetic chain large enough to survive frontend inlining.
function twice(x, y, z) {
    let v = x + x
    v = v*y/z*y/z*y/z*y/z*y/z*y/z
    v = v*y/z*y/z*y/z*y/z*y/z*y/z
    v = v*y/z*y/z*y/z*y/z*y/z*y/z
    v = v*y/z*y/z*y/z*y/z*y/z*y/z
    return v
}
function number(x) { return 1 / twice(x, 2, 2) }
function call(fn, x) { return fn(x) }
console.log("numbers", call(number, -0), call(number, 0/0), call(number, 1e308), call(number, 5))
console.log("coerced", call(number, {valueOf() { console.log("coerce"); return 5 }}))
"#;

fn compile(dir: &Path, mode: &str) -> Value {
    let mut cmd = Command::new(dir.join("ibex3c"));
    let variant = primitives::configure(&mut cmd, mode);
    cmd.current_dir(dir)
        .args(["main.mjs", "--aot-report-json", "-o", mode]);
    let paths = matches!(
        variant,
        "portable"
            | "check-restart"
            | "check-search"
            | "check-private"
            | "check-cursor"
            | "check-collections"
            | "loops"
            | "bound"
            | "recheck"
            | "sites"
            | "slots"
            | "derived"
            | "audit"
            | "split"
            | "inspect"
            | "pinned"
            | "witness"
            | "live"
            | "validate"
            | "guarded"
            | "attest"
            | "grouped"
            | "trace-groups"
            | "integers"
            | "check-integers"
            | "carry"
            | "check-carry"
            | "headers"
            | "check-headers"
            | "extent"
            | "check-extent"
            | "disjoint"
            | "check-disjoint"
            | "shared"
            | "check-shared"
            | "steps"
            | "check-steps"
            | "check-borrows"
            | "check-getters"
            | "check-fixed"
            | "check-scalars"
            | "check-dense"
            | "check-index"
            | "check-stamp"
            | "check-primitives"
            | "check-change"
            | "check-separated"
    );
    let read = match mode {
        "reads" => Some("verify"),
        "pair" => Some("check-pair"),
        "props" | "check-common" | "check-shapes" => Some("check-props"),
        "resolve" | "check-primitives" | "check-change" => Some("check-resolve"),
        _ => None,
    };
    if paths || read.is_some() || matches!(mode, "ordinary" | "methods" | "scan" | "origins") {
        cmd.arg("--aot")
            .arg("--emit-c")
            .arg(format!("{mode}.c"))
            .env("IBEX_AOT_RT_LIB", dir.join("libibex_aot_rt.a"));
    } else {
        cmd.arg("--aot=ssa");
    }
    if paths || read.is_some() || mode == "methods" {
        cmd.args(["--aot-select", primitives::selection(dir)]);
    }
    if let Some(verify) = read {
        cmd.env("IBEX_AOT_IBEX4_READS", verify);
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_READS");
    }
    if mode == "empty" {
        cmd.env_remove("IBEX_AOT_IBEX4")
            .args(["--aot-select", "empty.json"]);
    } else if mode == "methods" {
        cmd.env_remove("IBEX_AOT_IBEX4")
            .args(["--aot-feedback", "predicted.pgo"]);
    } else if matches!(mode, "ordinary" | "scan" | "origins") {
        cmd.env_remove("IBEX_AOT_IBEX4");
    } else {
        if mode == "check-cursor" {
            cmd.env("IBEX_AOT_IBEX4", "check-change")
                .env("IBEX_AOT_IBEX4_CURSOR", "window");
        } else if mode == "check-collections" {
            cmd.env("IBEX_AOT_IBEX4", "check-change")
                .env("IBEX_AOT_IBEX4_MAPS", "collections");
        } else if mode == "check-private" {
            cmd.env("IBEX_AOT_IBEX4", "check-restart")
                .env("IBEX_AOT_IBEX4_EDGES", "ordinary.edges")
                .env("IBEX_AOT_IBEX4_PRIVATE", "private.edges")
                .env("IBEX_AOT_IBEX4_SETTERS", "leaf")
                .env("IBEX_AOT_IBEX4_QUERIES", "proof");
        } else if mode == "check-search" {
            cmd.env("IBEX_AOT_IBEX4", "check-restart")
                .env("IBEX_AOT_IBEX4_INDEX", "loops");
        } else {
            cmd.env("IBEX_AOT_IBEX4", variant);
        }
        if dir.join("predicted.pgo").is_file() {
            cmd.args(["--aot-feedback", "predicted.pgo"]);
        }
    }
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    status: i32,
    effects: String,
    events: Vec<String>,
}

struct Run {
    result: Observation,
    summary: Value,
    counts: Vec<Value>,
    collections: u32,
}

fn run(dir: &Path, mode: &str, stress: bool, limit: Option<(&str, u32)>) -> Run {
    let mut cmd = Command::new(dir.join(mode));
    cmd.args([
        "--print-fuel",
        "--stats",
        "--no-lockdown",
        "--max-heap-mb",
        "1",
    ])
    .env("IBEX_AOT_TRACE_PAUSES", "1")
    .env("IBEX_AOT_GC_STRESS", if stress { "1" } else { "0" });
    if let Some((flag, n)) = limit {
        cmd.arg(flag).arg(n.to_string());
    }
    let output = cmd.output().unwrap();
    let mut trial = Run {
        result: Observation {
            status: output.status.code().expect("crashed"),
            effects: String::from_utf8(output.stdout).unwrap(),
            events: vec![],
        },
        counts: vec![],
        summary: Value::Null,
        collections: 0,
    };
    for line in std::str::from_utf8(&output.stderr).unwrap().lines() {
        if let Some(row) = line.strip_prefix("IBEX_AOT_CENSUS ") {
            trial.counts.push(serde_json::from_str(row).unwrap());
        } else if let Some(row) = line.strip_prefix("IBEX_AOT_SUMMARY ") {
            trial.summary = serde_json::from_str(row).unwrap();
        } else if let Some(stats) = line.strip_prefix("stats: minor_gcs=") {
            trial.collections = stats.split_whitespace().next().unwrap().parse().unwrap();
        } else if !line.starts_with("IBEX_AOT_EXIT ") {
            trial.result.events.push(line.to_owned());
        }
    }
    assert!(!trial.summary.is_null(), "missing aot-census runtime");
    trial
}

fn workspace(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ibex4-{tag}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    // A concurrent fork can inherit the writable descriptor of a
    // compiler copy and briefly make exec return ETXTBSY on Linux.
    // Keep the local name so the linker finds the adjacent runtime.
    let compiler = env!("CARGO_BIN_EXE_ibex3c");
    let local = dir.join("ibex3c");
    if fs::hard_link(compiler, &local).is_err() {
        fs::copy(compiler, local).unwrap();
    }
    std::os::unix::fs::symlink(
        fs::canonicalize(std::env::var_os("IBEX_AOT_CENSUS_LIB").expect("IBEX_AOT_CENSUS_LIB"))
            .unwrap(),
        dir.join("libibex_aot_rt.a"),
    )
    .unwrap();
    fs::write(dir.join("empty.json"), "[]").unwrap();
    dir
}

#[cfg(target_arch = "aarch64")]
#[test]
#[ignore = "links the diagnostic runtime and runs a process per budget"]
fn linked_logical_stack() {
    let dir = workspace("linked");
    fs::write(dir.join("main.mjs"), FIXTURE).unwrap();
    let control = compile(&dir, "empty");
    let modes = [
        "frames", "private", "inline", "scalar", "verify", "regions", "linked", "dynamic", "joined",
    ];
    for mode in modes {
        let report = compile(&dir, mode);
        assert_eq!(report["ibcSha256"], control["ibcSha256"]);
        for name in ["reduce", "score", "number"] {
            let f = report["functions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["name"] == name)
                .unwrap();
            assert_eq!(f["nativeRegions"][0]["kind"], "ibex4");
            if matches!(mode, "inline" | "scalar" | "verify" | "linked" | "joined")
                && name == "reduce"
            {
                assert_eq!(f["inlinedCalls"].as_array().unwrap().len(), 1);
            }
            if mode == "private" && name != "score" {
                assert_eq!(f["program"]["privateCalls"][0]["numeric"], name == "number");
            }
            if matches!(mode, "scalar" | "verify") && name != "number" {
                assert_eq!(f["program"]["forwardedFields"], 1);
            }
            if name == "score" {
                assert!(f["inlinedCalls"].is_null());
            }
            assert!(f["program"]["checkpoints"].as_u64().unwrap() > 0);
        }
    }

    for stress in [false, true] {
        let reference = run(&dir, "empty", stress, None);
        assert_eq!(reference.summary["bound"], 0);
        assert_eq!(reference.result.status, 0);
        let log = &reference.result.effects;
        for expected in [
            "sum 69 208",
            "string 36",
            "save true 103",
            "save true 105",
            "caught visit!",
            "read y\ncaught y!",
            "convert\nok 10",
            "ok 35",
            "numbers -Infinity NaN 0 0.1",
            "coerce\ncoerce\ncoerced 0.1",
        ] {
            assert!(log.contains(expected), "{log}");
        }
        assert_eq!(log.matches("after 1 103").count(), 5);
        let ticks: u32 = reference
            .result
            .events
            .iter()
            .find_map(|s| s.strip_prefix("fuel_spent="))
            .unwrap()
            .parse()
            .unwrap();
        for mode in modes {
            let actual = run(&dir, mode, stress, None);
            assert_eq!(actual.result, reference.result);
            assert!(!stress || actual.collections > 0);
            assert!(
                actual
                    .counts
                    .iter()
                    .any(|r| r["completed"].as_u64().unwrap() > 0)
            );
            assert!(
                actual
                    .counts
                    .iter()
                    .any(|r| r["throws"].as_u64().unwrap() >= 2)
            );
        }
        let mut paused = vec![false; modes.len()];
        for flag in ["--step-fuel", "--fuel"] {
            for n in 1..=ticks + 1 {
                let budget = Some((flag, n));
                let expected = run(&dir, "empty", stress, budget);
                if flag == "--step-fuel" {
                    assert_eq!(expected.result.status, 0);
                    assert_eq!(expected.result.effects, reference.result.effects);
                    if n == 1 {
                        assert!(
                            expected
                                .result
                                .events
                                .iter()
                                .any(|s| s.starts_with("IBEX_AOT_PAUSE "))
                        );
                    }
                }
                for (i, mode) in modes.iter().enumerate() {
                    let actual = run(&dir, mode, stress, budget);
                    assert_eq!(
                        actual.result, expected.result,
                        "{mode} {flag} {n}, gc={stress}"
                    );
                    paused[i] |= flag == "--step-fuel"
                        && actual
                            .counts
                            .iter()
                            .any(|r| r["pauses"].as_u64().unwrap() > 0);
                }
            }
        }
        assert!(paused.into_iter().all(|p| p));
    }
    dynamic_reads(&dir);
    changed_method(&dir);
    fs::remove_dir_all(dir).unwrap();
}

fn predict(dir: &Path, caller_name: &str, target_name: &str, hits: u32) -> (u32, u32) {
    predict_call(dir, caller_name, target_name, hits, |_| true)
}

fn predict_call(
    dir: &Path,
    caller_name: &str,
    target_name: &str,
    hits: u32,
    select: impl Fn(&ibex_aot::program::CallSite) -> bool,
) -> (u32, u32) {
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let find = |name: &str| {
        graph
            .bodies
            .iter()
            .find(|b| view.string_to_rust(b.meta.name_str).as_deref() == Some(name))
            .unwrap()
            .fn_id
    };
    let caller = find(caller_name);
    let target = find(target_name);
    let edge = graph.functions[caller as usize]
        .calls
        .iter()
        .find(|call| select(&call.site))
        .unwrap();
    let call = &graph.bodies[caller as usize].insts[edge.index];
    let end = call.pc + call.len - 1;
    fs::write(
        dir.join("predicted.pgo"),
        format!(
            "# hash={:016x}\nfn {caller}\nfn {target}\ncall {caller} {end} {target} {hits}\n",
            graph.digest
        ),
    )
    .unwrap();
    (caller, target)
}

/// Supply a prediction for the first method. The same body gets another
/// environment, then a different function and finally a getter.
#[cfg(target_arch = "aarch64")]
fn changed_method(dir: &Path) {
    fs::write(
        dir.join("main.mjs"),
        r#"
function factory(delta) {
    return function add(x) { return this.base + delta + x }
}
function minus(x) { return this.base - x }
function invoke(obj, x) { return obj.add(x) }
const p = {base: 8, add: factory(1)}
console.log("first", invoke(p, 3), invoke(p, 4))
p.add = factory(5)
console.log("second", invoke(p, 7))
p.add = minus
console.log("third", invoke(p, 6))
Object.defineProperty(p, "add", { get() {console.log("resolve");return minus} })
console.log("fourth", invoke(p, 2))
"#,
    )
    .unwrap();
    let (caller, target) = predict(dir, "invoke", "add", 15);
    let control = compile(dir, "empty");
    let modes = ["inline", "private", "verify", "linked", "joined"];
    for mode in modes {
        let report = compile(dir, mode);
        assert_eq!(report["ibcSha256"], control["ibcSha256"]);
        let f = &report["functions"][caller as usize];
        if mode == "private" {
            assert_eq!(f["program"]["privateCalls"][0]["callee"], target);
        } else {
            assert_eq!(f["inlinedCalls"][0]["calleeFnId"], target);
        }
    }
    for grant in 0..=16 {
        let budget = (grant != 0).then_some(("--step-fuel", grant));
        let reference = run(dir, "empty", true, budget);
        assert_eq!(
            reference.result.effects,
            "first 12 13\nsecond 20\nthird 2\nresolve\nfourth 6\n"
        );
        for mode in modes {
            let actual = run(dir, mode, true, budget);
            assert_eq!(actual.result, reference.result, "{mode} grant {grant}");
            if grant == 0 {
                let row = actual.counts.iter().find(|r| r["fn_id"] == caller).unwrap();
                assert!(row["completed"].as_u64().unwrap() >= 2, "{row}");
                assert!(row["resumed"].as_u64().unwrap() >= 2, "{row}");
            }
        }
    }
}

/// Getter and native continuations need the same boundary as the VM.
/// A later unsupported operation may see committed effects only once.
#[cfg(target_arch = "aarch64")]
fn dynamic_reads(dir: &Path) {
    fs::write(
        dir.join("main.mjs"),
        r#"
function read(x) { return x.length }
function visit(f, x) {
    console.log(f(x), f(x), f(x))
}
const p = {get length() { console.log("get", this.n); return ++this.n }}
const r = Object.create(p)
r.n = 1
visit(read, r)
Object.defineProperty(p, "length", {
    get() { console.log("change", this.n); return this.n * 2 }, configurable:true
})
visit(read, r)
Object.defineProperty(r, "length", {
    get() { if (this.n++ === 6) throw "boom"; return this.n }, configurable:true
})
try { visit(read, r) } catch (e) { console.log("threw", e, r.n) }
Object.defineProperty(r, "length", {value:11})
visit(read, r)
visit(read, "abc")
visit(read, [0, 1])
function bits(x, i) {
    return [x << 0, x >>> 0, x >> 2, x << 33, x << i, x >> i, x >>> i,
            ~x, x & 65535, x | i, x ^ i, x & i].join(";")
}
function effect(x, y) {
    x.push(y)
    return x instanceof Array
}
const a = []
for (const x of [-1.25, 0/0, -1/0, 1e308, 9223372036854778000, -9223372036854778000]) {
    console.log("bits", bits(x, 36), effect(a, x), a.length)
}
"#,
    )
    .unwrap();
    let control = compile(dir, "empty");
    let modes = ["regions", "dynamic", "joined"];
    let mut reads = None;
    for mode in modes {
        let report = compile(dir, mode);
        assert_eq!(report["ibcSha256"], control["ibcSha256"]);
        reads = report["functions"]
            .as_array()
            .unwrap()
            .iter()
            .position(|r| r["name"] == "read");
        let row = &report["functions"][reads.unwrap()];
        assert_eq!(row["nativeRegions"][0]["kind"], "ibex4");
    }
    for stress in [false, true] {
        let reference = run(dir, "empty", stress, None);
        assert_eq!(reference.result.status, 0);
        let log = &reference.result.effects;
        assert!(log.contains("get 1\nget 2\nget 3\n2 3 4\n"), "{log}");
        assert!(
            log.contains("8 8 8\nthrew boom 7\n11 11 11\n3 3 3\n2 2 2\n"),
            "{log}"
        );
        assert_eq!(log.matches("bits ").count(), 6);
        assert!(log.ends_with("true 6\n"), "{log}");
        for mode in modes {
            let actual = run(dir, mode, stress, None);
            assert_eq!(actual.result, reference.result, "{mode}");
            let count = actual
                .counts
                .iter()
                .find(|r| r["fn_id"] == reads.unwrap())
                .unwrap();
            if mode != "regions" && !stress {
                assert!(count["completed"].as_u64().unwrap() > 6, "{count}");
                assert_eq!(count["throws"], 1);
            }
        }
        let ticks: u32 = reference
            .result
            .events
            .iter()
            .find_map(|s| s.strip_prefix("fuel_spent="))
            .unwrap()
            .parse()
            .unwrap();
        for flag in ["--fuel", "--step-fuel"] {
            for n in 1..=ticks + 1 {
                let budget = Some((flag, n));
                let expected = run(dir, "empty", stress, budget);
                for mode in modes {
                    let actual = run(dir, mode, stress, budget);
                    assert_eq!(
                        actual.result, expected.result,
                        "{mode} {flag} {n}, gc={stress}"
                    );
                }
            }
        }
    }
}

/// Two unpublished activations must survive a miss just after the deepest
/// one modifies a record. Keep the visit as an ordinary guest callback.
#[test]
#[ignore = "links the diagnostic C11 runtime and runs a process per budget"]
fn portable_logical_stack() {
    let dir = workspace("portable");
    let fixture = FIXTURE.replace("reduce([r], b, save)", "batch([[r]], b, save)");
    let nested = r#"
function batch(groups, visit, save) {
    let total = 0
    for (let i=0; i<groups.length; i++) total += reduce(groups[i], visit, save)
    return total
}
"#;
    fs::write(dir.join("main.mjs"), format!("{nested}{fixture}")).unwrap();
    predict(&dir, "batch", "reduce", 30_000);
    let control = compile(&dir, "empty");
    let modes = ["ordinary", "portable", "loops", "check-restart"];
    for mode in modes {
        let report = compile(&dir, mode);
        assert_eq!(report["ibcSha256"], control["ibcSha256"]);
        if matches!(mode, "portable" | "loops" | "bound" | "recheck") {
            let root = &report["functions"][0];
            assert_eq!(root["reason"], "portable_module_entry");
            assert_eq!(root["emitted"], false);
        }
    }
    let c = fs::read_to_string(dir.join("portable.c")).unwrap();
    assert!(c.contains("CallFrame *fp = base + 2;"), "no nested body");
    let root = fs::read_to_string(dir.join("loops.c")).unwrap();
    assert!(root.contains("ibex_aot_loop_path_"), "no loop region");
    check_entry(&dir, "portable");
    check_entry(&dir, "loops");
    compare_budgets(&dir, &modes, |log| {
        assert_eq!(log.matches("after 1 103").count(), 5);
        assert!(log.contains("read y\ncaught y!"));
        assert!(log.contains("convert\nok 10"));
    });
    fs::remove_dir_all(dir).unwrap();
}

fn compare_budgets(dir: &Path, modes: &[&str], check: impl Fn(&str)) {
    for stress in [false, true] {
        let reference = run(dir, "empty", stress, None);
        assert_eq!(reference.result.status, 0);
        check(&reference.result.effects);
        let ticks: u32 = reference
            .result
            .events
            .iter()
            .find_map(|s| s.strip_prefix("fuel_spent="))
            .unwrap()
            .parse()
            .unwrap();
        for &mode in modes {
            let native = run(dir, mode, stress, None);
            assert_eq!(native.result, reference.result);
            assert!(!stress || native.collections > 0);
            assert!(native.summary["bound"].as_u64().unwrap() > 0);
        }
        for flag in ["--step-fuel", "--fuel"] {
            for n in 1..=ticks + 1 {
                let budget = Some((flag, n));
                let expected = run(dir, "empty", stress, budget);
                if flag == "--step-fuel" {
                    assert_eq!(expected.result.status, 0);
                    assert_eq!(expected.result.effects, reference.result.effects);
                }
                for &mode in modes {
                    let native = run(dir, mode, stress, budget);
                    assert_eq!(
                        native.result, expected.result,
                        "{mode} {flag} {n}, stress={stress}"
                    );
                }
            }
        }
    }
}

/// @ref LLP 0037.000.000#4 — guard against an aliased receiver, changing
/// method and throwing getter. A callback can observe and then
/// invalidate the fields used by the next iteration.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn loop_locations() {
    let dir = workspace("layout");
    fs::write(
        dir.join("main.mjs"),
        r#"
function step(i, visit) {
    this.value += 1
    let prior=this.value
    if (i===1 && this.total===31) this.step=visit
    if (i===1 && this.total===41) visit.extra=31
    if (i===1 && this.total===51) this.value=-0
    if (i===2) visit(this)
    return prior+this.value
}
function sum(n, visit) {
    let answer=0
    for (let i=0;i<n;i++){
        answer+=this.step(i,visit)
        this.total+=1
        answer+=this.total
    }
    return answer
}
const x={value:0,total:0,step,sum}
function add(obj){ console.log("before",obj.value); obj.value+=10 }
console.log("run", x.sum(5,add),x.value,x.total)
try {
    x.sum(4,function(obj){
        Object.defineProperty(obj,"value",{get(){console.log("throw");throw "changed"}})
    })
} catch(e){console.log("caught",e,x.total)}
const y={value:0,total:0,step,sum}
console.log("after", y.sum(4, function(obj){
    obj.step=function(i){console.log("replaced",i);return 9}
}),y.total)
function next(i){console.log("swapped",i);return 8}
for (let t=0;t<2;t++){
    const obj={value:0,total:30,step,sum}
    console.log("own",obj.sum(3,next),obj.value,obj.total)
    const a={value:0,total:40,step,sum}
    console.log("alias",a.sum(2,a),a.extra,a.total)
    const z={value:0,total:50,step,sum}
    z.sum(2,add)
    console.log("zero",1/z.value)
}
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "sum", "step", 40_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for id in [caller, child] {
        for i in 0..view.function_meta(id).unwrap().num_ics {
            data.push_str(&format!("ic {id} {i} 1\n"));
        }
    }
    fs::write(&path, &data).unwrap();
    let control = compile(&dir, "empty");
    let modes = ["bound", "recheck", "slots", "witness", "validate"];
    for mode in modes {
        if mode == "recheck" {
            // Mislead the compiler even at a closure store and -0.
            use ibex_aot::analyze::{DecodedOp, analyze_function};
            for id in [caller, child] {
                for inst in analyze_function(&view, id).unwrap().insts {
                    let masks = match inst.op {
                        DecodedOp::GetById { .. } => 32u64 | (1u64 << 32),
                        DecodedOp::PutById { .. } => 32u64 | (1u64 << 16),
                        _ => continue,
                    };
                    data.push_str(&format!("values {id} {} {masks} 0 10000\n", inst.pc));
                }
            }
            fs::write(&path, &data).unwrap();
        }
        assert_eq!(compile(&dir, mode)["ibcSha256"], control["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        if mode == "slots" {
            assert!(c.contains("ib4_get_slot(cage,r"));
            assert!(c.contains("ib4_set_slot(vm,cage,r"));
            continue;
        }
        assert!(
            c.contains("=ib4_bind_field(vm,layout,"),
            "missing bound location"
        );
        assert!(
            c.contains("ib4_bind_method(vm,layout,"),
            "missing checked target"
        );
        assert!(c.contains("=field_"), "missing forwarded field");
        assert_eq!(
            c.contains("if(tmp!=field_"),
            matches!(mode, "recheck" | "witness" | "validate")
        );
        assert_eq!(
            c.contains("!ib4_pack(vm,c,place,"),
            matches!(mode, "recheck" | "witness" | "validate")
        );
    }
    check_entry(&dir, "recheck");
    compare_budgets(&dir, &modes, |log| {
        assert!(log.contains("before 3"));
        assert!(log.contains("throw\ncaught changed 7"));
        assert!(log.contains("replaced 3"));
        assert_eq!(log.matches("swapped 2\nown 110 2 33").count(), 2);
        assert_eq!(log.matches("alias 89 31 42").count(), 2);
        assert_eq!(log.matches("zero -Infinity").count(), 2);
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#132 — an observation does not establish the
/// identity of a builtin, the argument representation or an in-bounds read.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn observed_builtins() {
    let dir = workspace("sites");
    fs::write(
        dir.join("main.mjs"),
        r#"
function unit(s,i){ return s.charCodeAt(i) }
function minimum(f,a,b){ return f(a,b) }
function power(f,a,b){ return f(a,b) }
let min=Math.min
console.log("signed",1/minimum(min,0,-0),1/minimum(Math.max,-0,0))
console.log("nan",minimum(min,NaN,2),minimum(min,1,NaN))
console.log("square",power(Math.pow,-3,2),power(Math.pow,-3,3))
console.log("units",unit("a",0),unit("Ā",0.5),unit("",0),unit("hi",-0.5))
let obj={get charCodeAt(){console.log("lookup");return function(i){throw i}}}
try { unit(obj,42) } catch(e) { console.log("throw",e) }
let v={valueOf(){console.log("converted");return 3}}
console.log("coerced",minimum(min,5,v))
String.prototype.charCodeAt=function(i){return i+20}
console.log("replace",unit("a",0))
"#,
    )
    .unwrap();
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(&dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let mut data = format!("# hash={:016x}\n", graph.digest);
    for (name, bid) in [("unit", 73), ("minimum", 95), ("power", 98)] {
        let f = graph
            .bodies
            .iter()
            .find(|f| view.string_to_rust(f.meta.name_str).as_deref() == Some(name))
            .unwrap();
        let edge = &graph.functions[f.fn_id as usize].calls[0];
        let inst = &f.insts[edge.index];
        let end = inst.pc + inst.len - 1;
        data.push_str(&format!(
            "fn {}\nvalues {} {end} 0 {bid} 100000\n",
            f.fn_id, f.fn_id
        ));
    }
    fs::write(dir.join("predicted.pgo"), data).unwrap();
    let expected = compile(&dir, "empty");
    assert_eq!(expected["ibcSha256"], compile(&dir, "sites")["ibcSha256"]);
    let c = fs::read_to_string(dir.join("sites.c")).unwrap();
    for bid in [73, 95, 98] {
        assert!(
            c.contains(&format!(",{bid}u,(uint64_t[])")),
            "missing builtin {bid}"
        );
    }
    compare_budgets(&dir, &["sites"], |log| {
        for line in [
            "signed -Infinity Infinity",
            "nan NaN NaN",
            "square 9 -27",
            "units 97 256 NaN 104",
            "lookup\nthrow 42",
            "converted\ncoerced 3",
            "replace 20",
        ] {
            assert!(log.contains(line), "{line} in {log}");
        }
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#133 — miss an observed dense element on a hole,
/// a boxed payload, an indexed accessor or an unexpected property key.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn observed_elements() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("elements");
    fs::write(
        dir.join("main.mjs"),
        r#"
function at(a,k) { return a[0] + a[k] }
let reader=at
function read(a,k) { return reader(a,k) }
reader=at
let a=[1,2]
console.log("mutable",read(a,1),read(a,0))
a[1]=0.5
console.log("fraction",read(a,1))
delete a[0]
console.log("hole",read(a,1))
let b=[4,5]
Object.defineProperty(b,"0",{get(){console.log("getter");return 8}})
console.log("getter-value",read(b,1))
let key={toString(){console.log("key");throw "bad"}}
try {read(b,key)} catch(e){console.log("error",e)}
console.log("string",read(["a","b"],"1"))
"#,
    )
    .unwrap();
    let (_, child) = predict(&dir, "read", "at", 20_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for inst in analyze_function(&view, child).unwrap().insts {
        if matches!(
            inst.op,
            DecodedOp::GetByIdx { .. } | DecodedOp::GetByVal { .. }
        ) {
            let masks = 64u64 | (1u64 << 16) | (1u64 << 32);
            data.push_str(&format!("values {child} {} {masks} 0 10000\n", inst.pc));
        }
    }
    fs::write(path, data).unwrap();
    let expected = compile(&dir, "empty");
    assert_eq!(expected["ibcSha256"], compile(&dir, "slots")["ibcSha256"]);
    let c = fs::read_to_string(dir.join("slots.c")).unwrap();
    assert!(c.contains("ib4_element(cage,r") && c.contains("ib4_element_key(cage,r"));
    compare_budgets(&dir, &["slots"], |log| {
        for line in [
            "mutable 3 2",
            "fraction 1.5",
            "hole NaN",
            "getter\ngetter-value 13",
            "getter\nkey\nerror bad",
            "string ab",
        ] {
            assert!(log.contains(line), "{line} in {log}");
        }
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#134 — a field still has the same location when
/// it starts pointing at a different receiver. Neither a getter nor
/// a method can depend solely on the identity of the outer object.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn derived_locations() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("derived");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Cursor {
  constructor(x){ this.index=x }
  get length(){ return this.index+1 }
  advance(){ this.index+=1; return this.index }
}
function total(n,other) {
  let sum=0
  for(let i=0;i<n;i++){
    let c=this.cursor
    sum+=c.advance()
    sum+=c.length
    if (i===1) this.cursor=other
  }
  return sum
}
let c=new Cursor(0)
let o={cursor:c,total}
console.log("once",o.total(3,c))
console.log("again",o.total(4,c))
let d=new Cursor(10)
console.log("switched",o.total(3,d),c.index,d.index)
let e={advance(){console.log("another");return 1},get length(){throw "length"}}
try {o.total(3,e)} catch(err){console.log("threw",err,d.index)}
let z=new Cursor(268435454)
o.cursor=z
console.log("limit",o.total(1,z),z.index)
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "total", "advance", 20_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for id in [caller, child] {
        for i in 0..view.function_meta(id).unwrap().num_ics {
            data.push_str(&format!("ic {id} {i} 1\n"));
        }
        for inst in analyze_function(&view, id).unwrap().insts {
            let mask = match inst.op {
                DecodedOp::GetLength { .. } => 32u64 | (1u64 << 32),
                DecodedOp::GetById { .. } if id == child => 32u64 | (1u64 << 32),
                DecodedOp::PutById { .. } if id == child => 32u64 | (1u64 << 16),
                _ => continue,
            };
            data.push_str(&format!("values {id} {} {mask} 0 10000\n", inst.pc));
        }
    }
    fs::write(path, data).unwrap();
    let expected = compile(&dir, "empty");
    let modes = [
        "derived",
        "audit",
        "pinned",
        "witness",
        "live",
        "validate",
        "attest",
        "check-getters",
        "check-index",
    ];
    for mode in modes {
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(c.contains("ib4_derive(vm,data+1"));
        assert!(c.contains("ib4_method(vm,(layout+1)"));
        if mode == "check-index" {
            assert!(c.contains("ib4_same(data[1].index, offsets["));
        } else if mode == "check-getters" {
            assert!(c.contains("Ib4Slot idx=(layout+1)->index;"));
        } else {
            assert!(c.contains("ib4_bound_length(vm,base"));
        }
    }
    check_entry(&dir, "audit");
    check_entry(&dir, "check-getters");
    check_entry(&dir, "check-index");
    check_entry(&dir, "witness");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("once 15\nagain 48\nswitched 59 9 11\nanother\nthrew length 13\nlimit 536870911 268435455"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#135 — a checked view is a borrow of the
/// backing, not a value prediction. Change the bytes, view and method.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn borrowed_view() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("view");
    fs::write(
        dir.join("main.mjs"),
        r#"
function byte(i){return this.view.getUint8(i)}
function tally(n,other) {
    let answer=0
    for(let i=0;i<n;i++){
        answer+=this.byte(i)
        if(i===1) this.view=other
    }
    return answer
}
let b=new Uint8Array([19,1,2,3,4,5])
let x=new DataView(b.buffer,1,4)
let y=new DataView(b.buffer,0,4)
let obj={view:x,byte,tally}
console.log("sum",obj.tally(4,x),obj.tally(4,x))
b[1]=8
console.log("changed",obj.tally(4,y))
try {obj.tally(5,y)} catch(e){console.log("range")}
let z={get getUint8(){console.log("lookup");return function(i){throw i}}}
try {obj.tally(4,z)} catch(e){console.log("throw",e)}
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "tally", "byte", 30_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let byte = analyze_function(&view, child).unwrap();
    let ic = byte
        .insts
        .iter()
        .find_map(|i| match i.op {
            DecodedOp::GetById { ic, .. } => Some(ic),
            _ => None,
        })
        .unwrap();
    for inst in &byte.insts {
        if let DecodedOp::GetById { ic: slot, .. } = inst.op {
            let kind = if slot == ic { 1 } else { 4 };
            let mask = 32u64 | (16u64 << 32);
            data.push_str(&format!(
                "ic {child} {slot} {kind}\nvalues {child} {} {mask} 0 30000\n",
                inst.pc
            ));
        }
    }
    for i in 0..view.function_meta(caller).unwrap().num_ics {
        data.push_str(&format!("ic {caller} {i} 1\n"));
    }
    let ix = graph.functions[child as usize].calls[0].index;
    let call = &byte.insts[ix];
    let pc = call.pc + call.len - 1;
    data.push_str(&format!("values {child} {pc} 0 425 30000\n"));
    fs::write(path, data).unwrap();
    let expected = compile(&dir, "empty");
    let modes = [
        "split",
        "inspect",
        "validate",
        "attest",
        "check-carry",
        "check-fixed",
    ];
    for mode in modes {
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(c.contains("ib4_borrow(vm,data)"));
        if mode == "check-fixed" {
            assert!(c.contains("ib4_fixed(c,data+1,targets["));
        } else {
            assert!(c.contains("ib4_view(c,layout+"));
        }
    }
    check_entry(&dir, "inspect");
    check_entry(&dir, "check-fixed");
    check_entry(&dir, "check-carry");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("sum 10 10\nchanged 15\nrange\nlookup\nthrow 2"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#136 — exercise a cold site across more receivers
/// than the four inline entries, including an effectful accessor.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn common_reads() {
    let dir = workspace("common");
    fs::write(
        dir.join("main.mjs"),
        r#"
function name(o){return o.key}
let get=name
function read(o){return get(o)}
get=name
function present(obj,k){return obj.has(k)}
let a={key:1}, b={b:1,key:2}, c={c:2,key:3}, d={d:2,key:4}
let e={e:3,key:5}, f={f:4,key:6}, g={g:2}, h=Object.create(a)
let s=new Set([1]), m=new Map([[2,0]])
for (let i=0;i<2;i++) {
    console.log("data", read(a),read(b),read(c),read(d),read(e),read(f),read(g),read(h))
    console.log("collections",present(s,1),present(m,2))
    a.key=9
}
s.has=function(){console.log("own");return false}
console.log("replaced",present(s,1))
function go(o){return o.fn()}
let arr=[], fn=function(){}
arr.fn=function(){return this===arr}
fn.fn=function(){return 8}
for(let i=0;i<2;i++) console.log("methods",go(arr),go(fn))
fn.fn=function(){return 9}
arr.fn=function(){return 2}
console.log("changed",go(arr),go(fn))
Object.defineProperty(a,"key",{get(){console.log("called");throw 7}})
for(let i=0;i<3;i++) try{read(h)}catch(err){console.log("threw",err)}
Object.defineProperty(e,"key",{set(v){throw "write"}})
console.log("empty",read(e),read(e))
"#,
    )
    .unwrap();
    let (_, child) = predict(&dir, "read", "name", 30_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    data.push_str(&format!("ic {child} 0 0\n"));
    fs::write(path, data).unwrap();
    let expected = compile(&dir, "empty");
    let modes = ["reads", "pair", "resolve", "props"];
    for mode in modes {
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        check_entry(&dir, mode);
    }
    compare_budgets(&dir, &modes, |log| {
        for line in [
            "data 1 2 3 4 5 6 undefined 1",
            "data 9 2 3 4 5 6 undefined 9",
            "collections true true",
            "own\nreplaced false",
            "methods true 8",
            "changed 2 9",
            "called\nthrew 7\ncalled\nthrew 7\ncalled\nthrew 7",
            "empty undefined undefined",
        ] {
            assert!(log.contains(line), "{log}");
        }
        assert_eq!(log.matches("called").count(), 3);
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#138 — distinguish an inherited read from a
/// method prediction. Shadow the inherited property through an alias,
/// then replace it with an accessor that observes the preceding effects.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn inherited_data() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("inherited");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Row {
    constructor(){this.count=0}
    add(i,alias) {
        let data=this.shared
        this.count+=1
        if(i===2) alias.shared={value:9}
        return data.value
    }
    total(n,alias){
        let v=0
        for(let i=0;i<n;i++) v+=this.add(i,alias)
        return v
    }
}
Row.prototype.shared={value:3}
let a=new Row(),x={}
console.log("first",a.total(4,x),a.total(4,x),a.count)
console.log("own",a.total(4,a),a.count)
let b=new Row()
Object.defineProperty(Row.prototype,"shared",{get(){console.log("read",this.count);throw "stop"}})
try {b.total(4,b)} catch (e){console.log("caught",e,b.count)}
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "total", "add", 20_000);
    let file = dir.join("predicted.pgo");
    let mut rows = fs::read_to_string(&file).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for id in [caller, child] {
        let mut first = true;
        for inst in analyze_function(&view, id).unwrap().insts {
            let (ic, kind, mask) = match inst.op {
                DecodedOp::GetById { ic, .. } if first => {
                    first = false;
                    (ic, 4, 32u64 | (16u64 << 32))
                }
                DecodedOp::GetById { ic, .. } => (ic, 1, 32u64 | (1u64 << 32)),
                DecodedOp::PutById { ic, .. } => (ic, 1, 32u64 | (1u64 << 16)),
                _ => continue,
            };
            // Simulate a VM shortcut that observes the call every time
            // but samples only a small fraction of the child's fields.
            let hits = if id == child { 40 } else { 10_000 };
            rows.push_str(&format!(
                "ic {id} {ic} {kind}\nvalues {id} {} {mask} 0 {hits}\n",
                inst.pc
            ));
        }
    }
    fs::write(file, rows).unwrap();
    let expected = compile(&dir, "empty");
    let modes = ["guarded", "attest", "check-borrows"];
    for mode in modes {
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(c.contains("0u,NULL,targets+") && c.contains("if(!targets["));
        assert!(c.contains("ib4_expand(c,data,groups,full,"));
        if mode == "check-borrows" {
            assert!(c.contains("ib4_smi_load((const uint8_t *)(layout->raw+"));
        } else {
            assert!(c.contains("=layout->full["));
        }
    }
    check_entry(&dir, "attest");
    check_entry(&dir, "check-borrows");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("first 12 12 8\nown 18 12\nread 0\ncaught stop 0"),
            "{log}"
        )
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#139 — enable the same verified call on a second
/// target. A replaced method can mutate the position and throw.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn portable_runtime_calls() {
    let dir = workspace("methods");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Reader {
    read(){ let b=this.view.getUint8(this.pos); this.pos++; return b }
    take(){ return this.read() }
}
let bytes=new Uint8Array([3,5,7,9,11,13,15,17,19])
let o=new Reader()
o.view=new DataView(bytes.buffer)
o.pos=1
for(let i=0;i<6;i++) console.log("read",o.take(),o.pos)
o.pos=9
try{o.take()}catch(e){console.log("end",o.pos)}
o.pos=3
o.view.getUint8=function(i){o.pos=5;return i}
console.log("replaced",o.take(),o.pos)
Reader.prototype.read=function(){o.pos=1;throw "done"}
try{o.take()}catch(e){console.log("caught",e,o.pos)}
"#,
    )
    .unwrap();
    predict(&dir, "take", "read", 30_000);
    let reference = compile(&dir, "empty");
    assert_eq!(
        reference["ibcSha256"],
        compile(&dir, "methods")["ibcSha256"]
    );
    let code = fs::read_to_string(dir.join("methods.c")).unwrap();
    assert!(code.contains("ticks = ibex_aot_try_checked_method(vm,fp,"));
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64"))
        || std::env::var_os("IBEX_TEST_CHECKED_METHODS").is_some()
    {
        check_entry(&dir, "methods");
    }
    compare_budgets(&dir, &["methods"], |log| {
        assert!(
            log.contains("read 15 7\nend 9\nreplaced 3 6\ncaught done 1"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#140 — a fresh dynamic receiver on each backedge.
/// Recover a committed store before accessing a field with a getter.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn row_bindings() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("rows");
    fs::write(
        dir.join("main.mjs"),
        r#"
function pick(xs,i){return xs[i]}
function visit(xs){
    let total=0
    for(let i=0;i<xs.length;i++){
        let row=this.pick(xs,i)
        row.x+=1
        total+=row.x+row.y
    }
    return total
}
let scan={pick,visit}
function row(a){return {x:a,y:5}}
let a=row(2),b=row(5),c=row(8)
let rows=[a,b,c]
console.log("sum",scan.visit(rows),scan.visit(rows),scan.visit(rows))
let d=row(10)
Object.defineProperty(d,"y",{get(){console.log("getter",this.x);throw "halt"}})
try{scan.visit([b,d,c])} catch(e){console.log(e,b.x,d.x,c.x)}
console.log("changed",scan.visit([a,{skip:0,y:8,x:2},a]))
console.log("numbers",scan.visit([row(268435455)]),scan.visit([row(-0)]),scan.visit([row(0.25)]),scan.visit([row(-268435456)]))
function rec(x){return {x,y:4,pick,visit}}
let self=rec(2),second=rec(5)
console.log("alias",self.visit([self,second]),self.visit([self,second]),self.x,second.x)
"#,
    )
    .unwrap();
    let (caller, _) = predict(&dir, "visit", "pick", 60_000);
    let path = dir.join("predicted.pgo");
    let mut rows = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for inst in analyze_function(&view, caller).unwrap().insts {
        let (ic, mask) = match inst.op {
            DecodedOp::GetById { ic, .. } => (ic, 32u64 | (1u64 << 32)),
            DecodedOp::PutById { ic, .. } => (ic, 32u64 | (1u64 << 16)),
            _ => continue,
        };
        rows.push_str(&format!(
            "ic {caller} {ic} 1\nvalues {caller} {} {mask} 0 20000\n",
            inst.pc
        ));
    }
    fs::write(path, rows).unwrap();
    let reference = compile(&dir, "empty");
    let modes = [
        "grouped",
        "trace-groups",
        "integers",
        "check-integers",
        "headers",
        "check-headers",
        "check-disjoint",
    ];
    for mode in modes {
        assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        if mode.ends_with("headers") || mode.ends_with("disjoint") {
            assert!(c.contains("/* reuse row */"));
        } else {
            assert!(c.matches("layout->rows+0,").count() >= 3);
        }
    }
    check_entry(&dir, "trace-groups");
    check_entry(&dir, "check-headers");
    check_entry(&dir, "check-integers");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("sum 33 36 39\ngetter 11\nhalt 9 11 11\nchanged 34\nnumbers 268435461 6 6.25 -268435450\nalias 17 19 4 7"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000.000#3 — return negative integers and leave inside
/// the child before arithmetic that overflows the narrow representation.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn integer_arguments() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("carry");
    fs::write(
        dir.join("main.mjs"),
        r#"
function deduct(a,b){return a-b}
function apply(n){
    for(let i=0;i<n;i++) this.value=this.deduct(this.value,7)
    return this.value
}
let obj={value:10,deduct,apply}
console.log("first",obj.apply(3),obj.apply(3),obj.apply(3))
obj.value=-268435450
console.log("overflow",obj.apply(2))
obj.value=3.75
console.log("fraction",obj.apply(2))
obj.deduct=function(a,b){console.log("other",a,b);throw 17}
try{obj.apply(2)}catch(e){console.log("caught",e,obj.value)}
"#,
    )
    .unwrap();
    let (caller, _) = predict(&dir, "apply", "deduct", 30_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let f = analyze_function(&view, caller).unwrap();
    let field = f
        .insts
        .iter()
        .find_map(|i| match i.op {
            DecodedOp::PutById { atom, .. } => Some(atom),
            _ => None,
        })
        .unwrap();
    for inst in f.insts {
        let (ic, mask) = match inst.op {
            DecodedOp::GetById { ic, atom, .. } if atom != field => (ic, 32u64 | (16u64 << 32)),
            DecodedOp::GetById { ic, .. } => (ic, 32u64 | (1u64 << 32)),
            DecodedOp::PutById { ic, .. } => (ic, 32u64 | (1u64 << 16)),
            _ => continue,
        };
        data.push_str(&format!(
            "ic {caller} {ic} 1\nvalues {caller} {} {mask} 0 20000\n",
            inst.pc
        ));
    }
    fs::write(path, data).unwrap();
    let reference = compile(&dir, "empty");
    let modes = ["carry", "check-carry", "check-scalars"];
    for mode in modes {
        assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(c.contains("int32_t n0, int32_t n1,") && c.contains("integer_return=1"));
    }
    check_entry(&dir, "check-carry");
    check_entry(&dir, "check-scalars");
    compare_budgets(&dir, &modes, |log| {
        assert!(log.contains("first -11 -32 -53\noverflow -268435464\nfraction -10.25\nother -10.25 7\ncaught 17 -10.25"),"{log}");
    });
    fs::remove_dir_all(dir).unwrap();
}
