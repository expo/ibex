//! Soundness & regression tests for `LLP 0026.002` (Tier-1 prover idioms & opt-in `--fix-contracts`).

use crate::{
    apply_diagnostic_fixes, apply_diagnostic_fixes_with_contracts, check_and_certify,
};

#[test]
fn llp0026_002_sound_tier1_idioms_verify_clean() {
    let cases = [
        (
            "mid_shift.ibx.ts",
            r#"import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";
export function lowerBound(arr: In<Int32Array>, len: i32, target: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= arr.length && len <= 1073741824);
    let lo: i32 = 0;
    let hi: i32 = len;
    while (lo < hi) {
        invariant(lo >= 0 && hi <= len && lo <= hi);
        decreases(hi - lo);
        const mid: i32 = ((lo + hi) >>> 1) | 0;
        if (arr[mid] < target) lo = (mid + 1) | 0;
        else hi = mid;
    }
    return lo;
}"#,
        ),
        (
            "decreases_offset.ibx.ts",
            r#"import { certify, invariant, decreases, requires, type InOut, type i32 } from "@ibex/prelude";
export function partitionPivot(arr: InOut<Int32Array>, len: i32, pivot: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 1 && len <= arr.length);
    let lo: i32 = 0;
    let hi: i32 = (len - 1) | 0;
    while (lo <= hi) {
        invariant(lo >= 0 && hi >= -1 && hi < len && lo <= len);
        decreases(hi - lo + 1);
        if (arr[lo] < pivot) lo = (lo + 1) | 0;
        else {
            const tmp: i32 = arr[lo];
            arr[lo] = arr[hi];
            arr[hi] = tmp;
            hi = (hi - 1) | 0;
        }
    }
    return lo;
}"#,
        ),
        (
            "rle_farkas.ibx.ts",
            r#"import { certify, invariant, decreases, requires, type In, type Out, type i32 } from "@ibex/prelude";
export function rleDecode(src: In<Uint8Array>, srcLen: i32, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(srcLen >= 0 && srcLen <= src.length);
    requires(dstCap >= 0 && dstCap <= dst.length);
    let si: i32 = 0;
    let di: i32 = 0;
    while (si < srcLen - 1) {
        invariant(si >= 0 && si <= srcLen && di >= 0 && di <= dstCap);
        decreases(srcLen - si);
        const runLen: i32 = src[si];
        const val: i32 = src[si + 1];
        si = (si + 2) | 0;
        if (runLen > dstCap - di) return -1;
        for (let k: i32 = 0; k < runLen; k++) {
            dst[(di + k) | 0] = val;
        }
        di = (di + runLen) | 0;
    }
    return di;
}"#,
        ),
        (
            "utf8_farkas.ibx.ts",
            r#"import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";
export function countUtf8(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let i: i32 = 0;
    let cps: i32 = 0;
    while (i < len) {
        invariant(i >= 0 && i <= len);
        decreases(len - i);
        const lead: i32 = buf[i];
        let step: i32 = 1;
        if ((lead & 0xe0) === 0xc0) step = 2;
        else if ((lead & 0xf0) === 0xe0) step = 3;
        else if ((lead & 0xf8) === 0xf0) step = 4;
        if (step > len - i) i = len;
        else i = (i + step) | 0;
        cps = (cps + 1) | 0;
    }
    return cps;
}"#,
        ),
        (
            "step2_nonwrap.ibx.ts",
            r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function countAsciiPairs(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length && len <= 1073741824);
    let count: i32 = 0;
    for (let i: i32 = 0; i < len - 1; i = (i + 2) | 0) {
        if (buf[i] < 128 && buf[i + 1] === 0) count = (count + 1) | 0;
    }
    return count;
}"#,
        ),
    ];
    for (name, src) in cases {
        let res = check_and_certify(name, src, true);
        assert!(res.is_ok(), "{name} must certify cleanly, got: {:?}", res.err());
    }
}

#[test]
fn llp0026_002_adversarial_negative_cases_must_reject() {
    let negatives = [
        (
            "15_rle_overflow.ibx.ts",
            "IBX2013",
            r#"import { certify, invariant, decreases, requires, type In, type Out, type i32 } from "@ibex/prelude";
export function f(src: In<Uint8Array>, srcLen: i32, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(srcLen >= 0 && srcLen <= src.length);
    requires(dstCap >= 0 && dstCap <= dst.length);
    let si: i32 = 0;
    let di: i32 = 0;
    while (si + 1 < srcLen) {
        invariant(si >= 0 && si <= srcLen && di >= 0 && di <= dstCap);
        decreases(srcLen - si);
        const runLen: i32 = src[si];
        if (di + runLen > dstCap) return -1;
        di = (di + runLen) | 0;
        si = (si + 2) | 0;
    }
    return di;
}"#,
        ),
        (
            "16_utf8_overflow.ibx.ts",
            "IBX2013",
            r#"import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let i: i32 = 0;
    while (i < len) {
        invariant(i >= 0 && i <= len);
        decreases(len - i);
        const step: i32 = 2;
        if (i + step > len) i = len;
        else i = (i + step) | 0;
    }
    return i;
}"#,
        ),
        (
            "17_wrap_step_infinite.ibx.ts",
            "IBX2007",
            r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, n: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(n >= 0 && n <= buf.length);
    let acc: i32 = 0;
    for (let i: i32 = 0; i < n; i = (i + 2) | 0) acc = (acc + buf[i]) | 0;
    return acc;
}"#,
        ),
        (
            "18_mid_neg_lo.ibx.ts",
            "IBX2002",
            r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 1 && len <= arr.length && len <= 1073741824);
    const lo: i32 = -1;
    const hi: i32 = 0;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}"#,
        ),
        (
            "19_mid_checked_overflow.ibx.ts",
            "IBX2013",
            r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 2 && len <= arr.length);
    const lo: i32 = (len - 2) | 0;
    const hi: i32 = (len - 1) | 0;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}"#,
        ),
        (
            "20_mid_eq_no_bot.ibx.ts",
            "IBX2002",
            r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= arr.length && len <= 1073741823);
    const lo: i32 = len;
    const hi: i32 = len;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}"#,
        ),
        (
            "21_farkas_mutated_di.ibx.ts",
            "IBX2002",
            r#"import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";
export function f(src: In<Uint8Array>, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(src.length >= 1);
    requires(dstCap >= 0 && dstCap <= dst.length);
    let di: i32 = 0;
    const runLen: i32 = src[0];
    if (runLen > dstCap - di) return -1;
    for (let k: i32 = 0; k < runLen; k++) {
        di = (di + 1) | 0;
        dst[(di + k) | 0] = 1;
    }
    return di;
}"#,
        ),
    ];
    for (name, expected_code, src) in negatives {
        let errs = check_and_certify(name, src, true)
            .expect_err(&format!("{name} MUST reject (soundness gate!)"));
        assert!(
            errs.iter().any(|d| d.code == expected_code),
            "{name} expected {expected_code}, got: {errs:?}"
        );
    }
}

#[test]
fn llp0026_002_fix_contracts_is_strictly_opt_in_and_targeted() {
    let out_read = r#"import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, len: i32, outMeta: Out<Int32Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    requires(outMeta.length >= 2);
    let h: i32 = outMeta[1];
    outMeta[0] = h;
    return h;
}"#;
    let diags = check_and_certify("out_read.ibx.ts", out_read, true).unwrap_err();
    let (_, default_edits) = apply_diagnostic_fixes(out_read, &diags);
    assert_eq!(default_edits, 0, "default --fix MUST NOT mutate Out -> InOut");
    let (fixed, fc_edits) = apply_diagnostic_fixes_with_contracts(out_read, &diags, true);
    assert!(fc_edits >= 2, "expected Out->InOut + import edit, got {fc_edits}: {fixed}");
    assert!(check_and_certify("out_read_fixed.ibx.ts", &fixed, true).is_ok(), "{fixed}");

    let missing_req = r#"import { certify, type In, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    let acc: i32 = 0;
    for (let i: i32 = 0; i < len; i++) acc = (acc + buf[i]) | 0;
    return acc;
}"#;
    let diags2 = check_and_certify("missing_req.ibx.ts", missing_req, true).unwrap_err();
    assert_eq!(apply_diagnostic_fixes(missing_req, &diags2).1, 0);
    let (fixed2, fc_edits2) = apply_diagnostic_fixes_with_contracts(missing_req, &diags2, true);
    assert!(fc_edits2 >= 2, "{fixed2}");
    assert!(check_and_certify("missing_req_fixed.ibx.ts", &fixed2, true).is_ok(), "{fixed2}");

    // Must NOT fire on `i <= len` (`02`) or `buf[i + 1]` (`14`).
    let oob_le = r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let acc: i32 = 0;
    for (let i: i32 = 0; i <= len; i++) acc = (acc + buf[i]) | 0;
    return acc;
}"#;
    let diags3 = check_and_certify("oob_le.ibx.ts", oob_le, true).unwrap_err();
    assert_eq!(apply_diagnostic_fixes_with_contracts(oob_le, &diags3, true).1, 0);

    let lookahead = r#"import { certify, requires, type In, type i32 } from "@ibex/prelude";
export function f(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let acc: i32 = 0;
    for (let i: i32 = 0; i < len; i++) acc = (acc + buf[i + 1]) | 0;
    return acc;
}"#;
    let diags4 = check_and_certify("lookahead.ibx.ts", lookahead, true).unwrap_err();
    assert_eq!(apply_diagnostic_fixes_with_contracts(lookahead, &diags4, true).1, 0);
}
