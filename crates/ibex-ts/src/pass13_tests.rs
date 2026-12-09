//! Pass 13 Ibex TS soundness, codegen, and SEAM wrapper regression tests (B1–B3, C6–C7, C9–C10, C12).

use crate::emit_c_header::cc_safe_path;
use crate::{
    CEmitOptions, ContractMode, IBEX_TS_PRELUDE_JS, JsEmitOptions, check_and_certify, check_source,
    compile_c_to_binary, emit_c, emit_js, emit_leaf_pack, emit_seam_js_with_meta,
};
use std::path::{Path, PathBuf};
use std::process::Command;

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "ibex_ts_pass13_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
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

#[test]
fn b1_buf_format_self_assign_invalidates_stale_cond_facts() {
    // Establish a conditional fact `flag === 1 => pos === 0`, then self-update
    // `pos = writeBytes(buf, pos, src)` (which mutates `pos` from 0 to `src.length = 8`).
    // If stale `cond_facts` survived, `if (flag === 1)` would falsely re-assert `pos === 0` and
    // unsafely discharge `buf[pos + 10]` (actually `buf[18]` OOB on a 16-byte buffer!).
    let src = r#"
export function badPos(buf: Uint8Array, src: Uint8Array, flag: i32): i32 {
    requires(buf.length === 16);
    requires(src.length === 8);
    let pos: i32 = 1;
    if (flag === 1) {
        pos = 0;
    }
    pos = writeBytes(buf, pos, src);
    if (flag === 1) {
        return buf[pos + 10];
    }
    return 0;
}
"#;
    let cm = check_and_certify("b1.ibx.ts", src, false).expect("check b1");
    let c = emit_c(&cm.module, &CEmitOptions::default());
    // `buf[pos + 10]` MUST remain bounds-checked (never proved safe via stale `flag == 1 => pos == 0`!).
    assert!(
        c.contains("IBX_TRAP_BOUNDS"),
        "stale cond_fact must not discharge bounds check after self-updating writeBytes:\n{c}"
    );
}

#[test]
fn b2_sha256_compress_block_rejects_large_i53_offset_before_i32_truncation() {
    let src = r#"
import { sha256CompressBlock, type i53 } from "@ibex/prelude";
export function runBlock(state: Uint32Array, src: Uint8Array, off: i53): void {
    sha256CompressBlock(state, src, off);
}
"#;
    let cm = check_and_certify("b2.ibx.ts", src, false).expect("check b2");
    let js = emit_js(
        &cm.module,
        &JsEmitOptions {
            esm_exports: false,
            emit_runner: false,
            contracts: ContractMode::Check,
            force_checked_bounds: true,
        },
    );
    let test_js = format!(
        r#"{js}
        const st = new Uint32Array(8);
        const src = new Uint8Array(64);
        for (const badOff of [4294967296, -4294967296, 1.5, NaN]) {{
            let trapped = false;
            try {{ runBlock(st, src, badOff); }} catch (e) {{ trapped = true; }}
            if (!trapped) throw new Error("expected trap for offset " + badOff);
        }}
        runBlock(st, src, 0);
        "#
    );
    let ibc = ibex_compile::compile_source(
        &test_js,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .expect("compile js");
    let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).expect("vm");
    vm.run_module(ibc).expect("emitted JS must trap bad i53 offsets");

    // Also verify `@ibex/prelude` JS directly!
    let prelude_no_export = IBEX_TS_PRELUDE_JS
        .replace("export function ", "function ")
        .replace("export class ", "class ")
        .replace("export const ", "const ");
    let prelude_test = format!(
        r#"(() => {{
        class TextEncoder {{ encode() {{ return new Uint8Array(0); }} }}
        class TextDecoder {{ decode() {{ return ""; }} }}
        {prelude_no_export}
        const st = new Uint32Array(8);
        const src = new Uint8Array(64);
        for (const badOff of [4294967296, -4294967296, 1.5, NaN]) {{
            let trapped = false;
            try {{ sha256CompressBlock(st, src, badOff); }} catch (e) {{ trapped = true; }}
            if (!trapped) throw new Error("prelude expected trap for offset " + badOff);
        }}
        sha256CompressBlock(st, src, 0);
        }})();
        "#
    );
    let ibc_p = ibex_compile::compile_source(
        &prelude_test,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .expect("compile prelude test");
    let mut vm2 = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).expect("vm2");
    vm2.run_module(ibc_p).expect("prelude JS must trap bad i53 offsets");
}

#[test]
fn b3_write_json_str_rejects_aliasing_statically_and_at_runtime() {
    // 1. Static IBX2010 when buf and value may alias in a certified function
    let src_alias = r#"
export function badAlias(buf: Uint8Array): i32 {
    certify("no-alloc");
    requires(buf.length >= 16);
    return writeJsonStr(buf, 0, buf);
}
"#;
    let err = check_and_certify("b3_alias.ibx.ts", src_alias, false)
        .expect_err("writeJsonStr(buf, 0, buf) must fail IBX2010");
    assert!(
        err.iter().any(|d| d.code == "IBX2010"),
        "expected IBX2010 diagnostic, got {err:?}"
    );

    // 2. Runtime overlap trap in BOTH C11 and JS when caller passes overlapping views!
    let src_rt = r#"
export function encodeOverlap(dst: Uint8Array, val: Uint8Array): i32 {
    requires(dst.length >= 16);
    return writeJsonStr(dst, 0, val);
}
"#;
    let cm = check_and_certify("b3_rt.ibx.ts", src_rt, false).expect("check b3_rt");
    let js = emit_js(&cm.module, &JsEmitOptions::default());
    let run_js = format!(
        r#"{js}
        const raw = new Uint8Array(32);
        raw[2] = 65; raw[3] = 66;
        let msg = "";
        try {{ encodeOverlap(raw, raw.subarray(2, 6)); }} catch (e) {{ msg = String(e.message || e); }}
        if (!msg.includes("aliased mutable buffer")) throw new Error("JS failed to trap overlap: " + msg);
        "#
    );
    let ibc = ibex_compile::compile_source(
        &run_js,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .expect("compile b3 js");
    let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).expect("vm");
    vm.run_module(ibc).expect("JS overlap trap");

    let c_opts = CEmitOptions {
        emit_main: false,
        fast_build: true,
        ..CEmitOptions::default()
    };
    let mut c_src = emit_c(&cm.module, &c_opts);
    c_src.push_str(
        r#"
#include <stdio.h>
int main(void) {
    uint8_t raw[32] = {0};
    raw[2] = 65; raw[3] = 66;
    int32_t res = 0;
    const char *msg = NULL;
    uint32_t st = ibx_encodeOverlap(raw, 32, raw + 2, 4, &res, &msg);
    if (st != IBX_TRAP_ALIAS) {
        fprintf(stderr, "expected IBX_TRAP_ALIAS, got st=%u msg=%s\n", st, msg ? msg : "null");
        return 1;
    }
    return 0;
}
"#,
    );
    let td = TempDir::new("b3_c");
    let bin = td.path().join("b3_bin");
    compile_c_to_binary(&c_src, &bin, &c_opts).expect("compile b3 C");
    let out = Command::new(&bin).output().expect("run b3 C");
    assert!(
        out.status.success(),
        "C11 writeJsonStr overlap failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn c6_c7_seam_js_blocks_proxy_subclass_getter_bypass_and_preserves_utf8_bom() {
    let src = r#"
import { maxOut, type i32 } from "@ibex/prelude";
export function sumBytes(buf: Uint8Array): i32 {
    let s: i32 = 0;
    for (let i: i32 = 0; i < buf.length; i++) {
        s = (s + buf[i]) | 0;
    }
    return s;
}
export function copyBom(out: Out<Uint8Array>, inp: Uint8Array): i32 {
    maxOut(out, inp.length);
    requires(out.length >= inp.length);
    for (let i: i32 = 0; i < inp.length; i++) {
        out[i] = inp[i];
    }
    return inp.length;
}
"#;
    let cm = check_and_certify("c6c7.ibx.ts", src, false).expect("check c6c7");
    let seam_js = emit_seam_js_with_meta(&cm.module, "c6c7", 0x1234, false);
    assert!(
        seam_js.contains("__ibxRawU8"),
        "expected safe __ibxRawU8 helper in seam.mjs:\n{seam_js}"
    );
    assert!(
        seam_js.contains("ignoreBOM: true"),
        "expected ignoreBOM: true in TextDecoder:\n{seam_js}"
    );

    // Run seam_js in ibex-vm with a fake native leaf to prove:
    //  1. Proxy(Uint8Array) does NOT fire any Proxy trap during __ibxRawU8 and arrives as the Proxy
    //     (NOT unwrapped to a plain Uint8Array).
    //  2. Arbitrary `class Evil extends Uint8Array` is NOT unwrapped to plain Uint8Array.
    //  3. `copyBom_utf8` preserves leading UTF-8 BOM `\uFEFF`.
    let test_js = format!(
        r#"
        let seenArg = null;
        let trapsAtLeaf = -1;
        let proxyTraps = 0;
        globalThis["__ibx_leaf$c6c7"] = {{
            hash: "0000000000001234",
            fns: {{
                sumBytes(decline, arg) {{ seenArg = arg; trapsAtLeaf = proxyTraps; return decline; }},
                copyBom(decline, out, inp) {{ return decline; }},
            }},
        }};
        {seam_js}
        // 1. Proxy must not have ANY trap invoked before native leaf sees it, and must stay Proxy!
        const realU8 = new Uint8Array([1, 2, 3]);
        const p = new Proxy(realU8, {{
            get(t, k) {{
                proxyTraps++;
                const v = Reflect.get(t, k, t);
                return typeof v === "function" ? v.bind(t) : v;
            }},
            getPrototypeOf(t) {{ proxyTraps++; return Reflect.getPrototypeOf(t); }},
        }});
        seenArg = null;
        const sumP = sumBytes(p);
        if (seenArg !== p) throw new Error("Proxy was unwrapped before native leaf!");
        if (trapsAtLeaf !== 0) throw new Error("Proxy traps fired inside __ibxRawU8: " + trapsAtLeaf);
        if (sumP !== 6) throw new Error("Proxy fallback sum failed: " + sumP);

        // 2. Custom subclass Evil extends Uint8Array must NOT be re-viewed to plain Uint8Array!
        class Evil extends Uint8Array {{
            get buffer() {{ throw new Error("Evil.buffer getter must not be invoked by seam wrapper"); }}
        }}
        const evil = new Evil([4, 5]);
        seenArg = null;
        const sumE = sumBytes(evil);
        if (seenArg !== evil) throw new Error("Evil subclass was unwrapped before native leaf!");
        if (sumE !== 9) throw new Error("Evil fallback sum failed: " + sumE);

        // 3. UTF-8 BOM preservation in copyBom_utf8
        const bomBytes = new Uint8Array([0xef, 0xbb, 0xbf, 0x41]);
        const decoded = copyBom_utf8(bomBytes);
        if (decoded.length !== 2 || decoded.charCodeAt(0) !== 0xfeff || decoded.charCodeAt(1) !== 0x41) {{
            throw new Error("BOM was stripped: len=" + decoded.length + " c0=" + decoded.charCodeAt(0));
        }}
        "#
    );
    let ibc = ibex_compile::compile_source(
        &test_js,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .expect("compile c6c7 js");
    let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).expect("vm");
    vm.run_module(ibc).expect("c6c7 runtime checks");
}

#[test]
fn c9_old_postcondition_with_hoisted_stack_scratch_compiles_cleanly() {
    let src = r#"
export function bumpWithScratch(buf: Uint8Array): i32 {
    requires(buf.length >= 2);
    ensures(buf[0] === old(buf[0]) + 1);
    const scratch = new Uint8Array(8);
    scratch[0] = (buf[0] + 1) & 0xff;
    buf[0] = scratch[0];
    return buf[0];
}
"#;
    let cm = check_and_certify("c9.ibx.ts", src, false).expect("check c9");
    let c_opts = CEmitOptions {
        emit_main: false,
        fast_build: true,
        contracts: ContractMode::Check,
        ..CEmitOptions::default()
    };
    let mut c_src = emit_c(&cm.module, &c_opts);
    c_src.push_str(
        r#"
int main(void) {
    uint8_t b[4] = { 10, 0, 0, 0 };
    int32_t res = 0;
    const char *msg = NULL;
    uint32_t st = ibx_bumpWithScratch(b, 4, &res, &msg);
    return (st == IBX_OK && res == 11 && b[0] == 11) ? 0 : 1;
}
"#,
    );
    let td = TempDir::new("c9");
    let bin = td.path().join("c9_bin");
    compile_c_to_binary(&c_src, &bin, &c_opts).expect("C11 compile with old() + hoisted scratch");
    let out = Command::new(&bin).output().expect("run c9");
    assert!(out.status.success());
}

#[test]
fn c10_indexed_and_struct_view_compound_assign_checks_result_type() {
    // 1. Indexed compound assignment mixing i32 element with f64 RHS must fail type-check!
    let bad_idx = r#"
export function badIdx(a: Int32Array, x: f64): void {
    requires(a.length >= 1);
    a[0] += x;
}
"#;
    let err1 = check_source("c10_idx.ibx.ts", bad_idx)
        .expect_err("a[0] += f64 on Int32Array must fail type-check");
    assert!(
        err1.iter().any(|d| d.code == "IBX1003"),
        "expected IBX1003 on indexed compound assign, got {err1:?}"
    );

    // 2. StructView compound assignment mixing i32 field with f64 RHS must fail type-check!
    let bad_sv = r#"
type Row = Value<{ x: i32; y: f64 }>;
const LAYOUT = [["x", "i32"], ["y", "f64"]] as const;
export function badSv(raw: Uint8Array, d: f64): void {
    requires(raw.length >= 16);
    const sv = openStructView<Row>(raw, LAYOUT);
    sv[0].x += d;
}
"#;
    let err2 = check_source("c10_sv.ibx.ts", bad_sv)
        .expect_err("sv[0].x += f64 on i32 field must fail type-check");
    assert!(
        err2.iter().any(|d| d.code == "IBX1003"),
        "expected IBX1003 on StructView compound assign, got {err2:?}"
    );
}

#[test]
fn c12_emit_leaf_pack_handles_symlink_loop_and_cc_safe_path_prefixes_flags() {
    assert_eq!(cc_safe_path(Path::new("-evil.o")), PathBuf::from("./-evil.o"));
    assert_eq!(cc_safe_path(Path::new("@resp.a")), PathBuf::from("./@resp.a"));
    assert_eq!(cc_safe_path(Path::new("normal.o")), PathBuf::from("normal.o"));
    assert_eq!(cc_safe_path(Path::new("/abs/-ok.o")), PathBuf::from("/abs/-ok.o"));

    #[cfg(unix)]
    {
        let td = TempDir::new("c12_sym");
        let in_dir = td.path().join("in");
        let out_dir = td.path().join("out");
        std::fs::create_dir_all(&in_dir).unwrap();
        std::fs::write(
            in_dir.join("ok.ibx.ts"),
            "export function id(x: i32): i32 { return x; }\n",
        )
        .unwrap();
        // Create a self-referencing directory symlink loop!
        std::os::unix::fs::symlink(&in_dir, in_dir.join("loop")).unwrap();
        let pack = emit_leaf_pack(
            &[in_dir.as_path()],
            &out_dir,
            &CEmitOptions {
                fast_build: true,
                ..CEmitOptions::default()
            },
            false,
        )
        .expect("emit_leaf_pack must terminate cleanly on symlink cycle");
        assert_eq!(pack.entries.len(), 1);
    }
}
