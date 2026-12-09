//! CLI integration tests for `LLP 0020.027` (`--depfile`, clean `--emit-rs` `include!`)
//! and `LLP 0020.028` (`--init` package-manager safety + Stock Node, `--test` 3-arm runner).

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn ibex3c_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ibex3c"))
}

fn fresh_tmp(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ibx_cli_ergo_{}_{}_{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir tmp");
    dir
}

#[test]
fn cli_depfile_and_clean_emit_rs_outer_allow() {
    let dir = fresh_tmp("depfile");
    let helper = dir.join("helper.ibx.ts");
    let entry = dir.join("entry.ibx.ts");
    let out_rs = dir.join("entry_ffi.rs");
    let depfile = dir.join("entry.d");

    std::fs::write(
        &helper,
        r#"
import { certify, type i32 } from "@ibex/prelude";
export function addOne(x: i32): i32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    return (x + 1) | 0;
}
"#,
    )
    .unwrap();
    std::fs::write(
        &entry,
        r#"
import { certify, type i32 } from "@ibex/prelude";
import { addOne } from "./helper.ibx.ts";
export function run(x: i32): i32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    return addOne(x);
}
"#,
    )
    .unwrap();

    let out = Command::new(ibex3c_bin())
        .arg("--ibx")
        .arg(&entry)
        .arg("--emit-rs")
        .arg(&out_rs)
        .arg("--depfile")
        .arg(&depfile)
        .output()
        .expect("run ibex3c");
    assert!(
        out.status.success(),
        "ibex3c failed:\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );

    // 1. `--emit-rs` must use outer `#[allow(...)]` (zero inner `#![allow(...)]`) for clean `include!`.
    let rs = std::fs::read_to_string(&out_rs).unwrap();
    assert!(
        !rs.contains("#![allow("),
        "emitted Rust FFI must not contain inner `#![allow(...)]`:\n{rs}"
    );
    assert!(
        rs.contains("#[allow(dead_code, clippy::all)]"),
        "expected outer `#[allow(dead_code, clippy::all)]` wrapper"
    );

    // 2. `--depfile` must list canonical local `.ibx.ts` paths (entry + helper).
    let deps = std::fs::read_to_string(&depfile).unwrap();
    let lines: Vec<&str> = deps.lines().collect();
    assert!(
        lines.iter().any(|l| l.ends_with("entry.ibx.ts")),
        "depfile missing entry.ibx.ts: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.ends_with("helper.ibx.ts")),
        "depfile missing helper.ibx.ts: {lines:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_init_package_manager_safety_and_stock_node_execution() {
    // Case A: No `package.json` -> writes into `node_modules/@ibex/{prelude,std}` and runs in Stock Node!
    let dir_a = fresh_tmp("init_nm");
    let out_a = Command::new(ibex3c_bin())
        .args(["--ibx", "--init", "--json"])
        .arg(&dir_a)
        .output()
        .expect("run --init");
    assert!(
        out_a.status.success(),
        "--init failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    let stdout_a = String::from_utf8_lossy(&out_a.stdout);
    assert!(stdout_a.contains("\"mode\":\"node_modules\""), "got {stdout_a}");
    assert!(dir_a.join("node_modules/@ibex/prelude/index.d.ts").exists());
    assert!(dir_a.join("node_modules/@ibex/std/result.mjs").exists());
    assert!(dir_a.join("node_modules/@ibex/std/result.d.ts").exists());
    assert!(dir_a.join("node_modules/@ibex/std/crypto.mjs").exists());

    // Run real Stock Node importing `@ibex/prelude` + generic `@ibex/std/result` + `@ibex/std/crypto` + `@ibex/std/json`!
    if let Ok(ver) = Command::new("node").arg("-v").output()
        && ver.status.success()
    {
        let script = dir_a.join("check.ibx.ts");
        std::fs::write(
            &script,
            r#"
import { i32, u32 } from "@ibex/prelude";
import { some, unwrapOr, type Option } from "@ibex/std/result";
import { sha256 } from "@ibex/std/crypto";
import { JsonTokenKind, jsonScanString } from "@ibex/std/json";

const opt: Option<i32> = some(i32(42));
const v: i32 = unwrapOr(opt, i32(0));
const msg = new Uint8Array([97, 98, 99]);
const dig = new Uint8Array(32);
const n = sha256(msg, dig, i32(0));
const js = new Uint8Array([34, 65, 34]);
const tok = jsonScanString(js, i32(0), i32(3));
console.log(`${v},${n},${dig[0].toString(16)},${tok.kind === JsonTokenKind.String},${u32(1)}`);
"#,
        )
        .unwrap();
        let node_out = Command::new("node")
            .current_dir(&dir_a)
            .args(["--no-warnings", "--experimental-strip-types", "check.ibx.ts"])
            .output()
            .expect("run node");
        assert!(
            node_out.status.success(),
            "Stock Node failed after --init:\nstderr: {}\nstdout: {}",
            String::from_utf8_lossy(&node_out.stderr),
            String::from_utf8_lossy(&node_out.stdout)
        );
        assert_eq!(
            String::from_utf8_lossy(&node_out.stdout).trim(),
            "42,32,ba,true,1"
        );
    }

    // Case B: Existing `package.json` -> writes into `.ibex/packages/@ibex/` (does NOT touch `node_modules/`)!
    let dir_b = fresh_tmp("init_pkg");
    std::fs::write(dir_b.join("package.json"), r#"{"name":"demo","type":"module"}"#).unwrap();
    let out_b = Command::new(ibex3c_bin())
        .args(["--ibx", "--init"])
        .arg(&dir_b)
        .output()
        .expect("run --init with package.json");
    assert!(out_b.status.success());
    let stdout_b = String::from_utf8_lossy(&out_b.stdout);
    assert!(stdout_b.contains("file:.ibex/packages/@ibex/prelude"), "got {stdout_b}");
    assert!(dir_b.join(".ibex/packages/@ibex/prelude/index.d.ts").exists());
    assert!(!dir_b.join("node_modules/@ibex").exists());

    // Case C: `--node-modules` overrides package.json safety when explicitly requested.
    let out_c = Command::new(ibex3c_bin())
        .args(["--ibx", "--init", "--node-modules"])
        .arg(&dir_b)
        .output()
        .expect("run --init --node-modules");
    assert!(out_c.status.success());
    assert!(dir_b.join("node_modules/@ibex/prelude/index.d.ts").exists());

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn cli_test_three_arms_pass_fail_trap_filter_and_json() {
    let dir = fresh_tmp("test_runner");
    let ok_file = dir.join("ok.ibx.ts");
    std::fs::write(
        &ok_file,
        r#"
import { certify, type i32 } from "@ibex/prelude";
import { some, unwrapOr } from "@ibex/std/result";

export function testBoolPass(): boolean {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    return unwrapOr(some(7), 0) === 7;
}

export function testI32Pass(): i32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    return 0;
}

export function testVoidPass(): void {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
}
"#,
    )
    .unwrap();

    // 1. All 3 passing tests + `--json`
    let out_ok = Command::new(ibex3c_bin())
        .args(["--ibx", "--test", "--fast", "--json"])
        .arg(&ok_file)
        .output()
        .expect("run --test ok");
    assert!(
        out_ok.status.success(),
        "--test ok failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out_ok.stdout),
        String::from_utf8_lossy(&out_ok.stderr)
    );
    let s_ok = String::from_utf8_lossy(&out_ok.stdout);
    assert!(s_ok.contains("\"ok\":true"), "got {s_ok}");
    assert!(s_ok.contains("\"passed\":3"), "got {s_ok}");
    assert!(s_ok.contains("\"parityMismatches\":0"), "got {s_ok}");

    // 2. `--filter` + `--no-node`
    let out_flt = Command::new(ibex3c_bin())
        .args(["--ibx", "--test", "--fast", "--no-node", "--filter", "I32", "--json"])
        .arg(&ok_file)
        .output()
        .expect("run --test filter");
    assert!(out_flt.status.success());
    let s_flt = String::from_utf8_lossy(&out_flt.stdout);
    assert!(s_flt.contains("\"passed\":1"), "got {s_flt}");
    assert!(s_flt.contains("\"status\":\"skipped\""), "got {s_flt}");

    // 3. Failing & trapping tests (all 3 arms agree -> FAIL, NOT parity mismatch!)
    let bad_file = dir.join("fail_and_trap.ibx.ts");
    std::fs::write(
        &bad_file,
        r#"
import { fail, type i32 } from "@ibex/prelude";

export function testReturnsFalse(): boolean {
    return false;
}

export function testTrapsAllArms(): i32 {
    fail(1, "intentional trap");
}
"#,
    )
    .unwrap();
    let out_bad = Command::new(ibex3c_bin())
        .args(["--ibx", "--test", "--fast", "--json"])
        .arg(&bad_file)
        .output()
        .expect("run --test bad");
    assert!(!out_bad.status.success(), "failing/trapping suite must exit non-zero");
    let s_bad = String::from_utf8_lossy(&out_bad.stdout);
    assert!(s_bad.contains("\"ok\":false"), "got {s_bad}");
    assert!(s_bad.contains("\"failed\":2"), "got {s_bad}");
    assert!(
        s_bad.contains("\"parityMismatches\":0"),
        "expected 0 parity mismatches when all 3 arms agree on fail/trap, got {s_bad}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
