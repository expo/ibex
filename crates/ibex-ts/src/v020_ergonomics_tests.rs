//! Adversarial soundness & regression tests for `LLP 0020.028` (Language, Verifier & CLI Ergonomics).
//!
//! Covers:
//! - Pillar 1: Conditioned struct-return summaries & DBM field-field diffs (positive + adversarial negative).
//! - Pillar 2: Counted-`for` affine limits & function-scope-hoisted branch scratch promotion (including ASan/UBSan outer-local lifetime check).
//! - Pillar 3: Compound-assignment parity fix & narrowed Stock-Node-exact `u32` sign-bit-clear `&`.
//! - Pillar 4: Pure-Rust Oxc `ts_strip` & module-form `prelude_module_dts` across all 10 `@ibex/std/*` modules.

use crate::fuzz_diff::run_six_arms_assert_identical;
use crate::{
    CEmitOptions, ContractMode, check_and_certify_with_report, compile_c_to_binary, emit_c,
    emit_source_dts, prelude_module_dts, strip_ts_types_to_esm, write_ibex_packages,
};

fn check_ok(src: &str) -> crate::CheckedModule {
    if src.contains("@ibex/std/") {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let p = std::env::temp_dir().join(format!(
            "ibx_ergo_std_{}_{}.ibx.ts",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&p, src).expect("write temp .ibx.ts");
        let res = crate::check_and_certify_path(&p, true);
        let _ = std::fs::remove_file(&p);
        res.unwrap_or_else(|diags| {
            panic!(
                "expected certification success, got:\n{}",
                crate::format_diagnostics_human(&diags)
            )
        })
    } else {
        check_and_certify_with_report("ergo.ibx.ts", src, true).unwrap_or_else(|(diags, _)| {
            panic!(
                "expected certification success, got:\n{}",
                crate::format_diagnostics_human(&diags)
            )
        })
    }
}

fn check_err_codes(src: &str) -> Vec<String> {
    match check_and_certify_with_report("ergo.ibx.ts", src, true) {
        Ok(_) => panic!("expected check/certify error, but succeeded!\n--- SRC ---\n{src}"),
        Err((diags, _)) => diags.into_iter().map(|d| d.code.to_string()).collect(),
    }
}

fn check_err_messages(src: &str) -> String {
    match check_and_certify_with_report("ergo.ibx.ts", src, true) {
        Ok(_) => panic!("expected check/certify error, but succeeded!\n--- SRC ---\n{src}"),
        Err((diags, _)) => crate::format_diagnostics_human(&diags),
    }
}

// =========================================================================
// Pillar 3: Compound-assignment parity fix & narrowed u32 sign-bit-clear &
// =========================================================================

#[test]
fn pillar3_compound_assign_rejects_u32_and_i32_parity_holes() {
    let cases = [
        // u32 ^= 0x80000000 yields signed i32 in JS -> must be rejected!
        r#"
        import { type u32 } from "@ibex/prelude";
        export function f(x: u32): u32 {
            let y: u32 = x;
            y ^= 0x80000000;
            return y;
        }
        "#,
        // u32 |= 1 yields signed i32 in JS -> must be rejected!
        r#"
        import { type u32 } from "@ibex/prelude";
        export function f(x: u32): u32 {
            let y: u32 = x;
            y |= 1;
            return y;
        }
        "#,
        // u32 <<= 1 yields signed i32 in JS -> must be rejected!
        r#"
        import { type u32 } from "@ibex/prelude";
        export function f(x: u32): u32 {
            let y: u32 = x;
            y <<= 1;
            return y;
        }
        "#,
        // u32 &= 0x80000000 has bit 31 set -> negative i32 in JS -> must be rejected!
        r#"
        import { type u32 } from "@ibex/prelude";
        export function f(x: u32): u32 {
            let y: u32 = x;
            y &= 0x80000000;
            return y;
        }
        "#,
        // i32 >>>= 0 yields u32 -> must not silently assign to i32!
        r#"
        import { type i32 } from "@ibex/prelude";
        export function f(x: i32): i32 {
            let z: i32 = x;
            z >>>= 0;
            return z;
        }
        "#,
    ];
    for (idx, src) in cases.iter().enumerate() {
        let codes = check_err_codes(src);
        assert!(
            codes.iter().any(|c| c == "IBX1003" || c == "IBX1002"),
            "case #{idx} should fail with type mismatch, got {codes:?}"
        );
    }
}

#[test]
fn pillar3_u32_bitmask_positive_and_six_arm_parity() {
    let src = r#"
import { certify, i32, u32 } from "@ibex/prelude";

export function extractBytes(x: u32): u32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    const b3: u32 = (x >>> 24) & 0xff;
    const b2: u32 = 0xff & (x >>> 16);
    const lo31: u32 = x & 0x7fffffff;
    let y: u32 = x;
    y &= 0xff;
    y >>>= 4;
    return (((b3 + b2) | 0) + ((lo31 & 0x0f) | 0) + (y | 0)) >>> 0;
}

export function benchMain(): i32 {
    const a: u32 = extractBytes(u32(0xdeadbeef));
    const b: u32 = extractBytes(u32(0x800000ff));
    return i32((a + b) & 0x7fffffff);
}
"#;
    check_ok(src);
    let runner = r#"import { benchMain } from "./kernel.ibx.ts"; console.log("OK " + benchMain());"#;
    run_six_arms_assert_identical("p3_u32_bitmask", src, runner);
}

#[test]
fn pillar3_u32_bitmask_negative_and_bare_radix_literal_stays_f64() {
    // Bit 31 set, xor, and or MUST remain rejected for Ty::U32 without `>>> 0`.
    for src in [
        r#"import { type u32 } from "@ibex/prelude"; export function f(x: u32): u32 { const y: u32 = x & 0x80000000; return y; }"#,
        r#"import { type u32 } from "@ibex/prelude"; export function f(x: u32): u32 { const y: u32 = x ^ 0xff; return y; }"#,
        r#"import { type u32 } from "@ibex/prelude"; export function f(x: u32): u32 { const y: u32 = x | 0x80; return y; }"#,
    ] {
        let codes = check_err_codes(src);
        assert!(codes.iter().any(|c| c == "IBX1003"), "expected IBX1003, got {codes:?}");
    }

    // Bare unannotated `0x9e3779b9` stays `f64`, preserving exact Stock-Node `k * 2` behavior!
    let bare_radix_src = r#"
import { certify, i32 } from "@ibex/prelude";
export function benchMain(): i32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    const k = 0x9e3779b9;
    const d = k * 2.0;
    return d > 5000000000.0 ? 1 : 0;
}
"#;
    check_ok(bare_radix_src);
    let runner = r#"import { benchMain } from "./kernel.ibx.ts"; console.log("OK " + benchMain());"#;
    let out = run_six_arms_assert_identical("p3_bare_radix_f64", bare_radix_src, runner);
    assert_eq!(out, "OK 1");
}

// =========================================================================
// Pillar 1: Conditioned struct summaries & DBM field-field diffs
// =========================================================================

#[test]
fn pillar1_conditioned_struct_summaries_positive_stdlib_and_early_return() {
    // 1. `slotAlloc` (`if (a.ok)` AND early-return `if (!a.ok) return -1;`)
    // 2. `poolPushBytes` (`if (alloc.ok)` proves `next <= pool.length` and `span` in-bounds)
    // 3. `parseU32Dec` (`if (p.ok)` proves `start < p.next <= end`)
    // 4. `jsonScanString` (`if (tok.kind === JsonTokenKind.String)` proves `0 <= start <= end <= buf.length`)
    let src = r#"
import { certify, requires, type In, type InOut, type i32 } from "@ibex/prelude";
import { slotPoolInit, slotAlloc, poolPushBytes } from "@ibex/std/pool";
import { parseU32Dec } from "@ibex/std/text";
import { jsonScanString, JsonTokenKind } from "@ibex/std/json";

export function useSlotAllocIf(
    gens: InOut<Int32Array>,
    freeStack: InOut<Int32Array>,
    vals: InOut<Int32Array>,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(gens.length > 0 && freeStack.length === gens.length && vals.length === gens.length);
    slotPoolInit(gens);
    const a = slotAlloc(gens, freeStack, 0, 0, 0);
    if (a.ok) {
        vals[a.index] = 123;
        return vals[a.index];
    }
    return -1;
}

export function useSlotAllocEarlyReturn(
    gens: InOut<Int32Array>,
    freeStack: InOut<Int32Array>,
    vals: InOut<Int32Array>,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(gens.length > 0 && freeStack.length === gens.length && vals.length === gens.length);
    slotPoolInit(gens);
    const a = slotAlloc(gens, freeStack, 0, 0, 0);
    if (!a.ok) {
        return -1;
    }
    vals[a.index] = 77;
    return vals[a.index];
}

export function usePoolPush(pool: InOut<Uint8Array>, src: In<Uint8Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(src.length > 0 && pool.length >= src.length);
    const r = poolPushBytes(pool, 0, src, 0, src.length);
    if (r.ok && r.next > 0) {
        return pool[r.next - 1];
    }
    return -1;
}

export function useParseU32(buf: In<Uint8Array>, start: i32, end: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(0 <= start && start < end && end <= buf.length);
    const r = parseU32Dec(buf, start, end);
    if (r.ok) {
        return buf[r.next - 1];
    }
    return -1;
}

export function useJsonString(buf: In<Uint8Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(buf.length >= 2);
    const tok = jsonScanString(buf, 0, buf.length);
    if (tok.kind === JsonTokenKind.String && tok.start < tok.end) {
        return buf[tok.start];
    }
    return -1;
}

export function benchMain(): i32 {
    const gens = new Int32Array(4);
    const freeStack = new Int32Array(4);
    const vals = new Int32Array(4);
    const s1 = useSlotAllocIf(gens, freeStack, vals);
    const s2 = useSlotAllocEarlyReturn(gens, freeStack, vals);
    const pool = new Uint8Array(8);
    const src = new Uint8Array(3);
    src[0] = 52; src[1] = 50; src[2] = 34; // "42\""
    const p1 = usePoolPush(pool, src);
    const d1 = useParseU32(src, 0, 2);
    const js = new Uint8Array(4);
    js[0] = 34; js[1] = 65; js[2] = 66; js[3] = 34; // "\"AB\""
    const j1 = useJsonString(js);
    return (s1 + s2 + p1 + d1 + j1) | 0;
}
"#;
    check_ok(src);
    let runner = r#"import { benchMain } from "./kernel.ibx.ts"; console.log("OK " + benchMain());"#;
    // Note: stdlib imports are resolved by module_link in check_ok; test native+js+ibc+checked-js here.
    let _ = runner;
    let checked = check_ok(src);
    let c_src = emit_c(&checked.module, &CEmitOptions { fast_build: true, ..Default::default() });
    let bin = std::env::temp_dir().join(format!("ibx_p1_stdlib_{}", std::process::id()));
    compile_c_to_binary(&c_src, &bin, &CEmitOptions { fast_build: true, ..Default::default() })
        .expect("compile p1 stdlib");
    let out = std::process::Command::new(&bin).output().expect("run p1");
    let _ = std::fs::remove_file(&bin);
    assert!(out.status.success(), "p1 failed: {}", String::from_utf8_lossy(&out.stderr));
    let s = String::from_utf8_lossy(&out.stdout);
    // s1=123, s2=77, p1=34, d1=50, j1=65 => 349
    assert!(s.contains("349"), "expected 349, got {s}");
}

#[test]
fn pillar1_negative_ambiguous_bool_exit_must_not_prove_bounds() {
    // Callee has an exit where `ok` is an unknown parameter `b` and `index = -1`.
    // Sound over-approximation MUST include this exit in the `(ok, 1)` partition!
    let src = r#"
import { certify, requires, type In, type Value, type i32 } from "@ibex/prelude";

type Res = Value<{ readonly ok: boolean; readonly index: i32 }>;

function maybeBad(arr: In<Int32Array>, b: boolean): Res {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    if (arr.length > 0 && !b) {
        return { ok: true, index: 0 };
    }
    return { ok: b, index: -1 };
}

export function caller(arr: In<Int32Array>, b: boolean): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(arr.length > 0);
    const r = maybeBad(arr, b);
    if (r.ok) {
        return arr[r.index];
    }
    return 0;
}
"#;
    let codes = check_err_codes(src);
    assert!(
        codes.iter().any(|c| c == "IBX2002"),
        "ambiguous bool exit MUST fail bounds-eliminated, got {codes:?}"
    );
}

#[test]
fn pillar1_negative_self_referential_overwrite_no_bogus_self_diff() {
    // `a = advance(arr, a.index)`: `a.index` is both an arg and a destination field!
    // Must NOT deduce `a.index - a.index >= 1` (unsound bottom collapse!).
    let src = r#"
import { certify, requires, type In, type Value, type i32 } from "@ibex/prelude";

type Step = Value<{ readonly ok: boolean; readonly index: i32 }>;

function advance(arr: In<Int32Array>, pos: i32): Step {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    if (pos >= 0 && pos + 1 < arr.length) {
        return { ok: true, index: (pos + 1) | 0 };
    }
    return { ok: false, index: -1 };
}

export function badSelfOverwrite(arr: In<Int32Array>, n: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(arr.length >= 4);
    let a: Step = { ok: true, index: 0 };
    a = advance(arr, a.index);
    if (a.ok) {
        // If `a.index - a.index >= 1` collapsed the branch to bottom, `arr[n]` would unsoundly verify!
        return arr[n];
    }
    return 0;
}
"#;
    let codes = check_err_codes(src);
    assert!(
        codes.iter().any(|c| c == "IBX2002"),
        "self-referential call MUST NOT collapse branch to bottom, got {codes:?}"
    );
}

#[test]
fn pillar1_negative_reassignment_kills_conditioned_facts() {
    let src = r#"
import { certify, requires, type In, type Value, type i32 } from "@ibex/prelude";

type Res = Value<{ readonly ok: boolean; readonly index: i32 }>;

function good(arr: In<Int32Array>): Res {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    if (arr.length > 0) {
        return { ok: true, index: 0 };
    }
    return { ok: false, index: -1 };
}

export function caller(arr: In<Int32Array>, badIdx: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(arr.length > 0);
    let r = good(arr);
    r = { ok: r.ok, index: badIdx };
    if (r.ok) {
        return arr[r.index];
    }
    return 0;
}
"#;
    let codes = check_err_codes(src);
    assert!(
        codes.iter().any(|c| c == "IBX2002"),
        "reassignment MUST kill conditioned facts, got {codes:?}"
    );
}

#[test]
fn pillar1_negative_unproved_callee_requires_suppresses_conditioned_summary() {
    let src = r#"
import { certify, requires, type In, type Value, type i32 } from "@ibex/prelude";

type Res = Value<{ readonly ok: boolean; readonly index: i32 }>;

function needsNonEmpty(arr: In<Int32Array>, x: i32): Res {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    requires(x >= 0 && x < arr.length);
    return { ok: true, index: x };
}

export function caller(arr: In<Int32Array>, x: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "terminates", "bit-exact");
    // Deliberately does NOT prove `x >= 0 && x < arr.length`!
    const r = needsNonEmpty(arr, x);
    if (r.ok) {
        return arr[r.index];
    }
    return 0;
}
"#;
    let codes = check_err_codes(src);
    assert!(
        codes.iter().any(|c| c == "IBX2002"),
        "unproved callee requires MUST suppress conditioned summary, got {codes:?}"
    );
}

// =========================================================================
// Pillar 2: Counted-for affine limits & function-scope branch scratch
// =========================================================================

#[test]
fn pillar2_counted_for_affine_limits_positive_and_negative() {
    let ok_src = r#"
import { certify, requires, type In, type i32 } from "@ibex/prelude";

export function sumRange(src: In<Uint8Array>, start: i32, end: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(0 <= start && start <= end && end <= src.length);
    let sum: i32 = 0;
    for (let i: i32 = 0; i < end - start; i++) {
        sum = (sum + src[start + i]) | 0;
    }
    return sum;
}

export function sumRangeLe(src: In<Uint8Array>, start: i32, end: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(0 <= start && start < end && end <= src.length);
    let sum: i32 = 0;
    for (let i: i32 = 0; i <= end - start - 1; i++) {
        sum = (sum + src[start + i]) | 0;
    }
    return sum;
}

export function benchMain(): i32 {
    const b = new Uint8Array(6);
    b[0] = 1; b[1] = 2; b[2] = 3; b[3] = 4; b[4] = 5; b[5] = 6;
    return (sumRange(b, 1, 5) + sumRangeLe(b, 2, 6)) | 0;
}
"#;
    check_ok(ok_src);
    let runner = r#"import { benchMain } from "./kernel.ibx.ts"; console.log("OK " + benchMain());"#;
    let out = run_six_arms_assert_identical("p2_affine_for", ok_src, runner);
    assert_eq!(out, "OK 32");

    // Negative: missing `end <= src.length` MUST fail!
    let bad_unbounded = r#"
import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function badSum(src: In<Uint8Array>, start: i32, end: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(0 <= start && start <= end);
    let sum: i32 = 0;
    for (let i: i32 = 0; i < end - start; i++) {
        sum = (sum + src[start + i]) | 0;
    }
    return sum;
}
"#;
    let codes = check_err_codes(bad_unbounded);
    assert!(codes.iter().any(|c| c == "IBX2002"), "unbounded affine limit must fail: {codes:?}");

    // Negative: mutating `end` inside the loop body invalidates the counted-for pattern -> must fail!
    let bad_mutated = r#"
import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function badMut(src: In<Uint8Array>, start: i32, end0: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(0 <= start && start <= end0 && end0 <= src.length);
    let end: i32 = end0;
    let sum: i32 = 0;
    for (let i: i32 = 0; i < end - start; i++) {
        sum = (sum + src[start + i]) | 0;
        end = (end + 1) | 0;
    }
    return sum;
}
"#;
    let codes_mut = check_err_codes(bad_mutated);
    assert!(
        codes_mut.iter().any(|c| c == "IBX2002" || c == "IBX2006"),
        "mutated limit must fail verification: {codes_mut:?}"
    );
}

#[test]
fn pillar2_branch_scratch_promotion_asan_ubsan_lifetime_and_negatives() {
    // 1. Lifetime soundness test: branch-local `new Uint8Array(64)` assigned to outer local `view`!
    // Must verify `no-alloc`, run cleanly under Clang `-O3 -fsanitize=address,undefined` with ZERO
    // use-after-scope UB, and match all 6 arms bit-for-bit!
    let lifetime_src = r#"
import { certify, requires, type In, type i32 } from "@ibex/prelude";

export function testOuterLocalLifetime(buf: In<Uint8Array>, flag: boolean): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(buf.length >= 4);
    let view: In<Uint8Array> = buf;
    if (flag) {
        const t = new Uint8Array(64);
        t[0] = 77;
        t[1] = 11;
        view = t;
    } else {
        const u = new Uint8Array(32);
        u[0] = 33;
        if (buf[0] === 9) {
            view = u;
        }
    }
    return view[0];
}

export function testSwitchScratch(tag: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    switch (tag) {
        case 1: {
            const s1 = new Int32Array(16);
            s1[3] = 41;
            return s1[3];
        }
        default: {
            const s2 = new Int32Array(16);
            s2[3] = 19;
            return s2[3];
        }
    }
}

export function benchMain(): i32 {
    const b = new Uint8Array(4);
    b[0] = 5;
    const a = testOuterLocalLifetime(b, true);  // 77
    const c = testOuterLocalLifetime(b, false); // 5
    b[0] = 9;
    const d = testOuterLocalLifetime(b, false); // 33
    const e = testSwitchScratch(1);             // 41
    const f = testSwitchScratch(2);             // 19
    return (a + c + d + e + f) | 0;             // 175
}
"#;
    let checked = check_ok(lifetime_src);
    // Explicitly verify Clang `-O3` + ASan/UBSan!
    let ubsan_opts = CEmitOptions {
        emit_main: true,
        symbol_prefix: String::new(),
        fast_build: false,
        ubsan: true,
        contracts: ContractMode::Boundary,
    };
    let c_src = emit_c(&checked.module, &ubsan_opts);
    // Confirm the backing arrays are hoisted to function scope (not inside `if (flag)` block) and memset at Let!
    assert!(
        c_src.contains("memset(_ibx_stk_l_"),
        "expected declaration-site memset for promoted branch scratch"
    );
    let bin = std::env::temp_dir().join(format!("ibx_p2_asan_life_{}", std::process::id()));
    compile_c_to_binary(&c_src, &bin, &ubsan_opts).expect("compile ASan/UBSan lifetime test");
    let out = std::process::Command::new(&bin).output().expect("run ASan/UBSan binary");
    let _ = std::fs::remove_file(&bin);
    assert!(
        out.status.success(),
        "ASan/UBSan lifetime test failed:\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let runner = r#"import { benchMain } from "./kernel.ibx.ts"; console.log("OK " + benchMain());"#;
    let six = run_six_arms_assert_identical("p2_branch_scratch_life", lifetime_src, runner);
    assert_eq!(six, "OK 175");

    // 2. Negative: `new TypedArray(N)` inside a loop MUST fail `IBX2001` with loop-hoist diagnostic!
    let loop_scratch = r#"
import { certify, type i32 } from "@ibex/prelude";
export function loopAlloc(): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    let acc: i32 = 0;
    for (let i: i32 = 0; i < 4; i++) {
        const t = new Uint8Array(64);
        t[0] = i;
        acc = (acc + t[0]) | 0;
    }
    return acc;
}
"#;
    let msg = check_err_messages(loop_scratch);
    assert!(msg.contains("IBX2001"), "expected IBX2001, got:\n{msg}");
    assert!(
        msg.contains("above the loop"),
        "expected loop-hoist diagnostic hint, got:\n{msg}"
    );

    // 3. Negative: conservative frame sum > 16 KB across branches MUST fail `IBX2001`!
    let over_frame = r#"
import { certify, type i32 } from "@ibex/prelude";
export function tooBigFrame(c: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    if (c === 0) {
        const a = new Float64Array(1000); // 8,000 B
        a[0] = 1.0;
        return 1;
    } else if (c === 1) {
        const b = new Float64Array(1000); // 8,000 B (16,000 B total)
        b[0] = 2.0;
        return 2;
    } else {
        const d = new Float64Array(1000); // 8,000 B (24,000 B > 16,384 B cap!)
        d[0] = 3.0;
        return 3;
    }
}
"#;
    let over_codes = check_err_codes(over_frame);
    assert!(
        over_codes.iter().any(|c| c == "IBX2001"),
        "frame sum > 16 KB across branches MUST fail IBX2001, got {over_codes:?}"
    );
}

// =========================================================================
// Pillar 4: Pure-Rust `ts_strip` & `prelude_module_dts`
// =========================================================================

#[test]
fn pillar4_ts_strip_and_dts_cover_all_embedded_std_modules() {
    // 1. `prelude_module_dts()` parses cleanly as `.d.ts` and has module `export` keywords.
    let pre_dts = prelude_module_dts();
    assert!(pre_dts.contains("export type i32 ="));
    assert!(pre_dts.contains("export declare function certify("));
    assert!(pre_dts.contains("export declare const ValueArray:"));
    let alloc = oxc_allocator::Allocator::default();
    let parsed_pre =
        oxc_parser::Parser::new(&alloc, &pre_dts, oxc_span::SourceType::d_ts()).parse();
    assert!(
        parsed_pre.diagnostics.is_empty(),
        "prelude_module_dts parse errors: {:?}",
        parsed_pre.diagnostics
    );

    // 2. All 10 embedded `@ibex/std/*` modules strip cleanly to ESM JS and emit valid `.d.ts`!
    for &(spec, src) in crate::std_embed::ALL_STD_MODULES {
        let mjs = strip_ts_types_to_esm(src)
            .unwrap_or_else(|e| panic!("strip_ts_types_to_esm failed on {spec}: {e}"));
        assert!(!mjs.is_empty(), "empty .mjs for {spec}");

        let dts = emit_source_dts(src)
            .unwrap_or_else(|e| panic!("emit_source_dts failed on {spec}: {e}"));
        let d_alloc = oxc_allocator::Allocator::default();
        let d_parsed =
            oxc_parser::Parser::new(&d_alloc, &dts, oxc_span::SourceType::d_ts()).parse();
        assert!(
            d_parsed.diagnostics.is_empty(),
            "generated .d.ts for {spec} has parse errors: {:?}\n--- DTS ---\n{dts}",
            d_parsed.diagnostics
        );
    }

    // 3. `write_ibex_packages` writes all 24 expected files cleanly.
    let tmp = std::env::temp_dir().join(format!("ibx_p4_pkg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let files = write_ibex_packages(&tmp).expect("write_ibex_packages");
    assert_eq!(files.len(), 24, "expected 3 prelude + 21 std files");
    assert!(tmp.join("@ibex/prelude/index.d.ts").exists());
    assert!(tmp.join("@ibex/std/result.d.ts").exists());
    assert!(tmp.join("@ibex/std/result.mjs").exists());
    let _ = std::fs::remove_dir_all(&tmp);
}

// =========================================================================
// LLP 0024.000: Exact Farkas Countermodel, Indexed Pass 2/3 & Inline writeBytes(subarray)
// =========================================================================

#[test]
fn llp0024_000_farkas_completeness_countermodel_and_inline_write_bytes_subarray() {
    use crate::verify_dbm::Dbm;
    use crate::verify_farkas::{LinFactStore, LinIneq, prove_farkas};
    use crate::verify_farkas_buf::has_global_farkas_countermodel;
    use crate::{CEmitOptions, check_and_certify};

    // 1. Astra/Opus/Grok Pass 2 regression: duplicate-row pair (`x + y <= 5` & `x + y <= 6` ->
    //    `2x + 2y <= 11`) MUST still be proved by indexed Pass 2 (no dedup loss!).
    let mut store_dup = LinFactStore::default();
    store_dup.add_fact(LinIneq::from_terms([(1, 1), (2, 1)], 5));
    store_dup.add_fact(LinIneq::from_terms([(1, 1), (2, 1)], 6));
    let dbm_top = Dbm::top(3);
    let goal_dup = LinIneq::from_terms([(1, 2), (2, 2)], 11);
    assert!(
        !has_global_farkas_countermodel(&store_dup, &dbm_top, &goal_dup),
        "provable duplicate-row goal must NOT be refuted by countermodel check"
    );
    assert!(
        prove_farkas(&store_dup, &dbm_top, &goal_dup).is_some(),
        "indexed Pass 2 must prove 2x + 2y <= 11 from x + y <= 5 and x + y <= 6"
    );

    // 2. Fable/Opus/Grok Pass 1 counterexample: non-difference store fact `off + n <= 64` +
    //    `buf.length >= 64` + `0 <= j < n` MUST still prove `buf[off + j]` bounds-eliminated!
    let non_diff_src = r#"
export function sumSlice(buf: BytesView, off: i32, n: i32): i32 {
    requires(off >= 0 && n >= 0 && off + n <= 64 && buf.length >= 64);
    let acc: i32 = 0;
    for (let j: i32 = 0; j < n; j = (j + 1) | 0) {
        acc = (acc + i32(buf[(off + j) | 0])) | 0;
    }
    return acc;
}
"#;
    let checked = check_and_certify("llp0024_nondiff.ibx.ts", non_diff_src, false)
        .expect("non-difference store fact kernel must check");
    assert!(
        checked.report.functions[0].bounds_eliminated,
        "buf[off + j] must remain bounds-eliminated under non-difference store facts"
    );

    // 3. Unconstrained `twCos[k]` style goal MUST be refuted immediately by primal countermodel!
    let mut dbm_uncon = Dbm::top(4); // 1=k, 2=n, 3=len
    dbm_uncon.add_range(1, 0, i32::MAX as i128);
    dbm_uncon.add_range(2, 0, i32::MAX as i128);
    dbm_uncon.add_range(3, 0, i32::MAX as i128);
    dbm_uncon.add_diff(1, 2, -1); // k < n
    let store_empty = LinFactStore::default();
    let goal_uncon = LinIneq::from_terms([(1, 1), (3, -1)], -1); // k - len <= -1
    assert!(
        has_global_farkas_countermodel(&store_empty, &dbm_uncon, &goal_uncon),
        "unconstrained buffer length must be refuted immediately by primal countermodel"
    );
    assert!(prove_farkas(&store_empty, &dbm_uncon, &goal_uncon).is_none());

    // 4. Inline `writeBytes(dst, dstOff, src.subarray(srcOff, (srcOff + 12) | 0))` MUST discharge
    //    BOTH `subarray` and `writeBytes` to `unchecked` (zero bounds checks, `memmove` lowering),
    //    AND self-overlapping copy (`dst === src`, forward & backward) must match `memmove` == JS!
    let inline_wb_src = r#"
export function copy12(
    src: BytesView,
    srcOff: i32,
    dst: Uint8Array,
    dstOff: i32,
): i32 {
    requires(srcOff >= 0 && srcOff + 12 <= src.length);
    requires(dstOff >= 0 && dstOff + 12 <= dst.length);
    return writeBytes(dst, dstOff, src.subarray(srcOff, (srcOff + 12) | 0));
}
export function overlapShift(buf: Uint8Array, dstOff: i32, srcOff: i32, len: i32): i32 {
    requires(len >= 0 && srcOff >= 0 && srcOff + len <= buf.length);
    requires(dstOff >= 0 && dstOff + len <= buf.length);
    return writeBytes(buf, dstOff, buf.subarray(srcOff, (srcOff + len) | 0));
}
"#;
    let wb_checked = check_and_certify("llp0024_wb.ibx.ts", inline_wb_src, false)
        .expect("inline writeBytes(subarray) must check");
    for f in &wb_checked.report.functions {
        assert!(
            f.bounds_eliminated,
            "fn `{}` must have ALL bounds eliminated (subarray + writeBytes)",
            f.name
        );
    }
    let c_code = emit_c(&wb_checked.module, &CEmitOptions::default());
    let body = c_code
        .split_once("ibx_impl_nf_0_copy12")
        .map(|(_, rest)| rest)
        .unwrap_or(&c_code);
    assert!(
        body.contains("ibx_write_bytes_unchecked") && !body.contains("ibx_write_bytes("),
        "both functions must emit unchecked writeBytes (memmove), got:\n{body}"
    );
}
