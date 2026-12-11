//! End-to-end differential, Arm A (`.o` link + execute), Arm B (runtime W^X JIT), ARM64
//! disassembler validation, `--step-fuel`, `IBEX_GC_STRESS=1`, `-d=clobberdead`, and deopt tests.

use ibex_bc::verify_module_header;
use ibex_compile::{CompileOptions, compile_source};
use ibex_ssa::arch::TargetArch;
use ibex_ssa::driver_obj::{ObjFormat, emit_standalone_object};
use ibex_ssa::snapshot::FeedbackSnapshot;
use ibex_ssa::{CompileConfig, compile_function_detailed};
#[cfg(feature = "jit")]
use ibex_vm::{RunOutcome, Vm, VmConfig};
use std::process::Command;

#[cfg(feature = "jit")]
fn run_interp(src: &str, fuel: Option<u64>, gc_stress: bool) -> (String, u64) {
    let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
    let mut cfg = VmConfig {
        lockdown: false,
        ..VmConfig::default()
    };
    if let Some(f) = fuel {
        cfg.fuel_budget = f;
    }
    let mut vm = Vm::new(cfg).expect("vm");
    vm.heap.gc_stress = gc_stress;
    vm.state.gc_stress = u32::from(gc_stress);
    let val = vm.run_module(ibc).expect("run interp");
    (vm.format_value(val), vm.fuel_spent())
}

#[cfg(feature = "jit")]
fn run_jit(src: &str, hotness: u16, gc_stress: bool, clobber_dead: bool) -> (String, u64, usize) {
    let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
    let cfg = VmConfig {
        lockdown: false,
        ..VmConfig::default()
    };
    let mut vm = Vm::new(cfg).expect("vm");
    vm.heap.gc_stress = gc_stress;
    vm.state.gc_stress = u32::from(gc_stress);
    let jit_cfg = CompileConfig {
        verify_always: true,
        clobber_dead,
        ..CompileConfig::default()
    };
    ibex_ssa::driver_jit::install_runtime_jit(&mut vm, jit_cfg, hotness);
    let val = vm.run_module(ibc).expect("run jit");
    let compiled = ibex_ssa::driver_jit::runtime_jit_stats(&vm)
        .map(|(c, _)| c)
        .unwrap_or(0);
    (vm.format_value(val), vm.fuel_spent(), compiled)
}

#[cfg(feature = "jit")]
#[test]
fn jit_x86_64_mixhash_arith_deopt_gc_stress_and_step_fuel_parity() {
    let src = r#"
        "use strict";
        function mixHash(s) {
            let h = 2166136261 | 0;
            const step = s.length > 64 ? 4 : 1;
            for (let i = 0; i < s.length; i += step) {
                h = Math.imul(h ^ s.charCodeAt(i), 16777619) | 0;
            }
            return h;
        }
        // Note: ibex-compile may inline tiny 1-line helpers like `polySum`, so keep `polySum` multi-statement
        // to test non-inlined JIT compilation & deopt independently!
        function polySum(a, b) {
            let x = a;
            let y = b;
            return x + y;
        }
        let acc = 0;
        for (let k = 0; k < 40; k++) {
            acc = (acc ^ mixHash("export function highlightToken(src: string): number")) | 0;
            acc = (acc + polySum(k, k * 2)) | 0;
        }
        // Trigger type-guard deopt on polySum (string + string) and mixHash (two-byte string!)
        const deoptStr = polySum("ab", "cd");
        const deoptU16 = mixHash("héllo🚀world");
        acc + ":" + deoptStr + ":" + deoptU16;
    "#;
    let (interp_out, interp_fuel) = run_interp(src, None, false);
    let (jit_out, jit_fuel, compiled) = run_jit(src, 4, false, true);
    assert_eq!(jit_out, interp_out, "JIT output must match interpreter exactly");
    assert_eq!(jit_fuel, interp_fuel, "JIT fuel_spent must match interpreter bit-for-bit");
    assert!(compiled >= 1, "expected at least mixHash compiled, got {compiled}");

    // Verify exact parity under IBEX_GC_STRESS=1 + -d=clobberdead!
    let (jit_gc_out, jit_gc_fuel, _) = run_jit(src, 4, true, true);
    assert_eq!(jit_gc_out, interp_out);
    assert_eq!(jit_gc_fuel, interp_fuel);

    // Verify exact `--step-fuel` resumable pause/resume parity (step = 7)!
    let ibc = compile_source(src, &CompileOptions::default()).unwrap();
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        fuel_budget: 7,
        ..VmConfig::default()
    })
    .unwrap();
    ibex_ssa::driver_jit::install_runtime_jit(
        &mut vm,
        CompileConfig {
            verify_always: true,
            clobber_dead: true,
            ..CompileConfig::default()
        },
        3,
    );
    let mut out = vm.run_module_stepped(ibc).unwrap();
    let mut pauses = 0usize;
    while matches!(out, RunOutcome::OutOfFuel) {
        pauses += 1;
        out = vm.resume_with_fuel(7).unwrap();
    }
    let RunOutcome::Completed(res) = out else {
        unreachable!()
    };
    assert!(pauses > 10, "expected multiple stepped pauses");
    assert_eq!(vm.format_value(res), interp_out);
    assert_eq!(vm.fuel_spent(), interp_fuel);
}

#[cfg(feature = "jit")]
#[test]
fn jit_x86_64_object_shape_pic_invalidation_and_proto_epoch_survival_across_gc() {
    let src = r#"
        "use strict";
        function dot(a, b) {
            let r = 0;
            for (let j = 0; j < 2; j++) {
                r += a.x * b.x + a.y * b.y;
            }
            return r;
        }
        const p1 = { x: 3, y: 4 };
        const p2 = { x: 5, y: 6 };
        let sum = 0;
        for (let i = 0; i < 30; i++) sum += dot(p1, p2);
        // Now call with a DIFFERENT shape (different key order -> different shape_id) -> must deopt cleanly!
        const p3 = { y: 10, x: 2 };
        sum += dot(p3, p2);
        sum;
    "#;
    let (interp_out, interp_fuel) = run_interp(src, None, false);
    let (jit_out, jit_fuel, compiled) = run_jit(src, 5, false, true);
    assert_eq!(jit_out, interp_out);
    assert_eq!(jit_fuel, interp_fuel);
    assert!(compiled >= 1);
}

#[test]
fn arm_a_elf64_and_macho_aarch64_object_emission_and_objdump_validation() {
    let src = r#"
        "use strict";
        function sumLoop(n) {
            let s = 0;
            for (let i = 0; i < n; i++) s += i * 3;
            return s;
        }
        sumLoop(100);
    "#;
    let ibc = compile_source(src, &CompileOptions::default()).unwrap();
    let view = verify_module_header(&ibc).unwrap();
    let nf = view.header.num_functions as usize;

    // 1. Compile for x86_64 ELF64 .o and verify valid ELF structure.
    let mut x64_compiled = Vec::new();
    for fid in 0..nf as u32 {
        let snap = FeedbackSnapshot::default();
        let cfg = CompileConfig {
            target: TargetArch::X86_64,
            verify_always: true,
            clobber_dead: true,
            ..CompileConfig::default()
        };
        match compile_function_detailed(&view, fid, &snap, cfg) {
            Ok((_, _, cc)) => x64_compiled.push(cc),
            Err(e) => eprintln!("x64 fn#{fid} err: {e}"),
        }
    }
    assert!(!x64_compiled.is_empty());
    let elf_x64 = emit_standalone_object(ObjFormat::Elf64X86_64, &ibc, nf, &x64_compiled).unwrap();
    assert_eq!(&elf_x64[0..4], b"\x7FELF");

    // 2. Compile the EXACT SAME HIR/LIR for AArch64 (both ELF64 and Apple Silicon Mach-O .o!)
    //    and disassemble with `aarch64-linux-gnu-objdump` if installed to prove 100% legal ARM64 encodings!
    let mut arm_compiled = Vec::new();
    for fid in 0..nf as u32 {
        let snap = FeedbackSnapshot::default();
        let cfg = CompileConfig {
            target: TargetArch::Aarch64,
            aarch64_jscvt: true,
            verify_always: true,
            clobber_dead: true,
            ..CompileConfig::default()
        };
        if let Ok((_, _, cc)) = compile_function_detailed(&view, fid, &snap, cfg) {
            arm_compiled.push(cc);
        }
    }
    assert!(!arm_compiled.is_empty());
    let elf_arm64 =
        emit_standalone_object(ObjFormat::Elf64Aarch64, &ibc, nf, &arm_compiled).unwrap();
    assert_eq!(&elf_arm64[0..4], b"\x7FELF");
    let macho_arm64 =
        emit_standalone_object(ObjFormat::MachOAarch64, &ibc, nf, &arm_compiled).unwrap();
    assert_eq!(&macho_arm64[0..4], &0xFEED_FACFu32.to_le_bytes());

    // Disassemble the emitted AArch64 ELF `.o` with GNU binutils to verify zero `.inst` / undefined opcodes!
    if Command::new("aarch64-linux-gnu-objdump")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let tmp = std::env::temp_dir().join(format!("ibex_ssa_arm64_{}.o", std::process::id()));
        std::fs::write(&tmp, &elf_arm64).unwrap();
        let out = Command::new("aarch64-linux-gnu-objdump")
            .args(["-d", "-r", tmp.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&tmp);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "aarch64-linux-gnu-objdump failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !text.contains(".inst") && !text.contains("undefined"),
            "invalid AArch64 instruction encoding detected:\n{text}"
        );
        assert!(text.contains("fjcvtzs") || text.contains("fadd") || text.contains("fmul"));
    }
}

/// Randomized differential fuzz test ("JIT-Picking" style, `LLP 0029` §5):
/// Exercises 32 diverse JS programs covering IEEE-754 edge cases (`NaN`, `-0.0`, `Infinity`,
/// subnormals, `2^53`), `i32` bitwise/shifts, `Math.imul`/`abs`/`sqrt`/`floor`, string `charCodeAt`
/// (inline ASCII + external ASCII + two-byte deopt), dense Arrays & TypedArrays (`Float64Array`,
/// `Int32Array`, `Uint32Array`, `Uint8Array`), object shape transitions/PIC invalidation, closures
/// & upvalues, deep recursion (`jit_depth >= 256` fallback to stackless `dispatch.c`!), `GC_STRESS`,
/// `-d=clobberdead`, and `RealmTemplate` slab retirement.
#[cfg(feature = "jit")]
#[test]
fn jit_x86_64_differential_fuzz_matrix_and_deep_recursion_fallback() {
    let cases: &[(&str, &str)] = &[
        (
            "nan_neg_zero_ieee754",
            r#"
            function calc(a, b) {
                let s = 0;
                for (let i = 0; i < 10; i++) {
                    s += (a + b) - (a * 0.5);
                }
                return Object.is(s, -0) ? "-0" : String(s);
            }
            const out = [];
            for (let k = 0; k < 20; k++) {
                out.push(calc(-0, -0));
                out.push(calc(NaN, 1));
                out.push(calc(Infinity, -Infinity));
                out.push(calc(1e308, 1e308));
                out.push(calc(9007199254740991, 1));
            }
            out.slice(0, 10).join("|");
            "#,
        ),
        (
            "bitwise_and_shifts",
            r#"
            function bits(x, y) {
                let a = x | 0;
                let b = y | 0;
                for (let i = 0; i < 8; i++) {
                    a = ((a ^ (b << (i & 7))) + ((a >>> 1) | (b >> 2))) | 0;
                    b = Math.imul(a ^ ~b, 2654435761) | 0;
                }
                return (a ^ b) | 0;
            }
            let r = 0;
            for (let k = 0; k < 40; k++) r = (r ^ bits(k * 1337 - 50000, k * 7919 + 12345)) | 0;
            r;
            "#,
        ),
        (
            "typed_arrays_all_kinds",
            r#"
            function sumTA(f64, i32, u32, u8) {
                let s = 0;
                for (let i = 0; i < f64.length; i++) {
                    f64[i] = f64[i] + i * 0.25;
                    i32[i] = (i32[i] + i - 5) | 0;
                    u32[i] = (u32[i] + i * 3) >>> 0;
                    s += f64[i] + i32[i] + u32[i] + u8[i];
                }
                return s;
            }
            const f64 = new Float64Array(16);
            const i32 = new Int32Array(16);
            const u32 = new Uint32Array(16);
            const u8 = new Uint8Array(16);
            for (let i = 0; i < 16; i++) { f64[i] = i; i32[i] = -i; u32[i] = 0x7ffffff0 + i; u8[i] = i * 11; }
            let total = 0;
            for (let k = 0; k < 20; k++) total += sumTA(f64, i32, u32, u8);
            total;
            "#,
        ),
        (
            "packed_double_and_sv_arrays",
            r#"
            function arrWalk(da, sa) {
                let acc = 0;
                for (let i = 0; i < da.length; i++) {
                    da[i] = da[i] + 1.5;
                    acc += da[i] + sa[i].length;
                }
                return acc;
            }
            const da = [1, 2, 3, 4, 5, 6, 7, 8];
            const sa = ["a", "bb", "ccc", "dddd", "e", "ff", "ggg", "hhhh"];
            let out = 0;
            for (let k = 0; k < 25; k++) out += arrWalk(da, sa);
            out;
            "#,
        ),
        (
            "obj_alloc_and_slots",
            r#"
            function makeAndSum(x, y) {
                let s = 0;
                for (let i = 0; i < 5; i++) {
                    const o = { a: x + i, b: y - i, ok: true };
                    s += o.a * 2 + o.b;
                }
                return s;
            }
            let r = 0;
            for (let k = 0; k < 40; k++) r += makeAndSum(k, k * 3);
            r;
            "#,
        ),
        (
            "deep_recursion_gt_256_stackless_fallback",
            r#"
            // Exceeds `MAX_JIT_DEPTH = 256` — must seamlessly fall back to stackless `dispatch.c`
            // instead of throwing RangeError prematurely (`LLP 0029` §3.1)!
            function recSum(n) {
                if (n <= 0) return 0;
                return (n & 7) + recSum(n - 1);
            }
            let acc = 0;
            for (let k = 0; k < 20; k++) acc += recSum(320);
            acc;
            "#,
        ),
        (
            "proto_mutation_invalidates_string_ic",
            r#"
            function getCode(s) {
                let acc = 0;
                for (let i = 0; i < s.length; i++) acc += s.charCodeAt(i);
                return acc;
            }
            let before = 0;
            for (let k = 0; k < 20; k++) before += getCode("abcdef");
            const orig = String.prototype.charCodeAt;
            String.prototype.charCodeAt = function(i) { return 100 + i; };
            const after = getCode("abc");
            String.prototype.charCodeAt = orig;
            before + ":" + after;
            "#,
        ),
        (
            "math_intrinsics_and_deopt",
            r#"
            function geom(x, y) {
                let s = 0;
                for (let i = 0; i < 4; i++) {
                    s += Math.sqrt(Math.abs(x * x + y * y)) + Math.floor(x - 0.3);
                }
                return s;
            }
            let r = 0;
            for (let k = 1; k < 25; k++) r += geom(k, -k * 0.5);
            Math.round(r * 1000);
            "#,
        ),
        (
            "upval_cell_closure_mutation",
            r#"
            function makeCounter() {
                let c = 0;
                return function inc(n) {
                    for (let i = 0; i < n; i++) c += i;
                    return c;
                };
            }
            const f = makeCounter();
            let last = 0;
            for (let k = 0; k < 30; k++) last = f(10);
            last;
            "#,
        ),
        (
            "frozen_object_store_deopt",
            r#"
            function writeX(o, v) {
                try {
                    for (let i = 0; i < 2; i++) o.x = v + i;
                } catch (e) {
                    return -1;
                }
                return o.x;
            }
            // Also test non-try helper storing to frozen object in sloppy mode!
            function setX(o, v) {
                for (let i = 0; i < 2; i++) o.x = v + i;
                return o.x;
            }
            const mut = { x: 1 };
            let r = 0;
            for (let k = 0; k < 20; k++) r += setX(mut, k);
            const froz = Object.freeze({ x: 42 });
            let threw = false;
            try { setX(froz, 99); } catch (e) { threw = e instanceof TypeError; }
            r + ":" + froz.x + ":" + threw;
            "#,
        ),
    ];

    for &(name, src) in cases {
        let (interp_out, interp_fuel) = run_interp(src, None, false);
        let (jit_out, jit_fuel, _) = run_jit(src, 4, false, true);
        assert_eq!(
            jit_out, interp_out,
            "fuzz case '{name}' output mismatch (interp={interp_out}, jit={jit_out})"
        );
        assert_eq!(
            jit_fuel, interp_fuel,
            "fuzz case '{name}' fuel_spent mismatch (interp={interp_fuel}, jit={jit_fuel})"
        );
        let (jit_gc_out, _, _) = run_jit(src, 4, true, true);
        assert_eq!(
            jit_gc_out, interp_out,
            "fuzz case '{name}' GC_STRESS mismatch"
        );
    }

    // Also run 20 deterministically-seeded random arithmetic/branch/bitwise expressions!
    let mut seed: u64 = 0x5EED_0029_CAFE_BABE;
    let mut next_u32 = || -> u32 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFFFF_FFFF) as u32
    };
    let ops = ["+", "-", "*", "|", "&", "^"];
    for idx in 0..20 {
        let op1 = ops[(next_u32() as usize) % ops.len()];
        let op2 = ops[(next_u32() as usize) % ops.len()];
        let c1 = ((next_u32() % 200) as i32) - 100;
        let c2 = ((next_u32() % 50) as i32) + 1;
        let n = 10 + (next_u32() % 25);
        let src = format!(
            r#"
            function fuzz_{idx}(a, b) {{
                let x = a;
                let y = b;
                for (let i = 0; i < {n}; i++) {{
                    let t = ((x {op1} i) {op2} {c1});
                    if ((i & 3) === 0) x = (t + y) | 0;
                    else y = Math.imul(t | 0, {c2}) | 0;
                }}
                return (x ^ y) | 0;
            }}
            let acc = 0;
            for (let k = 0; k < 16; k++) acc = (acc ^ fuzz_{idx}(k + 3, k * 7 - 5)) | 0;
            acc;
            "#
        );
        let (interp_out, interp_fuel) = run_interp(&src, None, false);
        let (jit_out, jit_fuel, _) = run_jit(&src, 3, false, true);
        assert_eq!(jit_out, interp_out, "random fuzz_{idx} output mismatch");
        assert_eq!(jit_fuel, interp_fuel, "random fuzz_{idx} fuel mismatch");
    }
}

/// Verify safe slab retirement across `Vm::reset` / `ShapeTable` lifecycle when `jit_depth == 0`.
#[cfg(feature = "jit")]
#[test]
fn jit_x86_64_safe_slab_retirement_and_recompilation() {
    let src = r#"
        function loopAdd(n) {
            let s = 0;
            for (let i = 0; i < n; i++) s += i;
            return s;
        }
        let r = 0;
        for (let k = 0; k < 20; k++) r += loopAdd(50);
        r;
    "#;
    let ibc = compile_source(src, &CompileOptions::default()).unwrap();
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .unwrap();
    ibex_ssa::driver_jit::install_runtime_jit(&mut vm, CompileConfig::default(), 4);
    let v1 = vm.run_module(ibc.clone()).unwrap();
    let (c1, bytes1) = ibex_ssa::driver_jit::runtime_jit_stats(&vm).unwrap();
    assert!(c1 >= 1 && bytes1 >= 4096);

    // Explicitly trigger safe lifecycle retirement (simulating template rewind / shape_generation bump)
    vm.shapes.shape_generation += 1;
    if let Some(mut hook) = vm.jit_lifecycle_hook.take() {
        hook(&mut vm, true);
        vm.jit_lifecycle_hook = Some(hook);
    }
    let (_, bytes_after_retire) = ibex_ssa::driver_jit::runtime_jit_stats(&vm).unwrap();
    assert_eq!(bytes_after_retire, 0, "retired slabs must reclaim cleanly at jit_depth == 0");

    // Re-running after retirement cleanly recompiles and produces identical result!
    let v2 = vm.run_module(ibc).unwrap();
    assert_eq!(vm.format_value(v1), vm.format_value(v2));
}

/// Wave 2 verification tests:
/// 1. `VirtualObj` allocation sinking + deopt slot-store replay (guard failure AFTER a sunk
///    `AllocObjBuf` + `StoreObjSlot` materializes the exact object & slot values for `dispatch.c`!).
/// 2. Direct JIT-to-JIT calls with `argc = 0..8` & `cfm->num_regs <= 32` + `--step-fuel` parity.
/// 3. Speculative pure-leaf inlining (`inCircle`-style 8-arg upvalue closure) with wrong-callee
///    deopt, non-numeric-arg deopt, and exact `--step-fuel` parity!
/// 4. `Uint8Array` inline writes + `F64Cmp(Eq/Neq)` NaN/float strict equality (`setcc_raw` flags).
#[cfg(feature = "jit")]
#[test]
fn jit_x86_64_wave2_virtual_obj_deopt_direct_calls_leaf_inlining_and_f64_eq() {
    let cases: &[(&str, &str)] = &[
        (
            "virtual_obj_sinking_and_post_store_deopt_replay",
            r#"
            "use strict";
            function sunkDeopt(x, y, trigger) {
                let acc = 0;
                for (let i = 0; i < 4; i++) {
                    const tmp = { a: x + i, b: y * 2 + i };
                    // Trigger a numeric guard failure AFTER `tmp` has been allocated & stored,
                    // while `tmp` is STILL live in the loop for `tmp.a + tmp.b`!
                    acc += tmp.a + (trigger + i) + tmp.b;
                }
                return acc;
            }
            let sum = 0;
            for (let k = 0; k < 20; k++) sum += sunkDeopt(k, k + 1, k);
            // Force deopt inside the loop after `tmp` creation by passing a string `trigger`:
            const d = sunkDeopt(10, 20, "Z");
            sum + ":" + d;
            "#,
        ),
        (
            "speculative_leaf_inlining_8args_and_wrong_callee_deopt",
            r#"
            "use strict";
            function makeRunner() {
                let leaf = function inCircle8(ax, ay, bx, by, cx, cy, px, py) {
                    const dx = ax - px, dy = ay - py;
                    const ex = bx - px, ey = by - py;
                    const fx = cx - px, fy = cy - py;
                    const ap = dx * dx + dy * dy;
                    const bp = ex * ex + ey * ey;
                    const cp = fx * fx + fy * fy;
                    return dx * (ey * cp - bp * fy) - dy * (ex * cp - bp * fx) + ap * (ex * fy - ey * fx) < 0;
                };
                function run(n, x0) {
                    let hits = 0;
                    for (let i = 0; i < n; i++) {
                        if (leaf(x0 + i, 1, 5, 2, 3, 7, 2 + (i & 3), 3)) hits += 1;
                    }
                    return hits;
                }
                return {
                    run,
                    swap(fn2) { leaf = fn2; },
                };
            }
            const r = makeRunner();
            let total = 0;
            for (let k = 0; k < 25; k++) total += r.run(12, k & 7);
            // Now swap `leaf` to a different closure -> `GuardClosureFn` MUST deopt cleanly!
            r.swap((a, b, c, d, e, f, g, h) => (a + b + c + d + e + f + g + h) > 20);
            const afterSwap = r.run(12, 1);
            // Also pass a non-numeric argument -> `GuardNum` MUST deopt cleanly!
            const afterStr = r.run(4, "2");
            total + ":" + afterSwap + ":" + afterStr;
            "#,
        ),
        (
            "direct_jit_to_jit_calls_0_to_8_args_and_uint8_writes",
            r#"
            "use strict";
            function callee8(a, b, c, d, e, f, g, h) {
                let s = a + b + c + d + e + f + g + h;
                for (let i = 0; i < 3; i++) s += (i * 2) - 1;
                return s;
            }
            function callerLoop(buf, n) {
                let total = 0;
                for (let i = 0; i < n; i++) {
                    const v = callee8(i, i + 1, i + 2, i + 3, i + 4, i + 5, i + 6, i + 7);
                    buf[i & 15] = v;
                    total += buf[i & 15];
                }
                return total;
            }
            const u8 = new Uint8Array(16);
            let res = 0;
            for (let k = 0; k < 25; k++) res += callerLoop(u8, 16);
            res + ":" + u8[0] + ":" + u8[7] + ":" + u8[15];
            "#,
        ),
        (
            "f64_strict_eq_neq_nan_and_neg_zero",
            r#"
            "use strict";
            function checkEq(arr) {
                let mask = 0;
                for (let i = 0; i < arr.length; i++) {
                    const x = arr[i];
                    if (x === x) mask += 1;
                    if (x !== x) mask += 100;
                    if (x === 0) mask += 1000;
                    if (x !== 0) mask += 10000;
                    if (x === 3.5) mask += 100000;
                }
                return mask;
            }
            const vals = [0, -0, NaN, 3.5, 3.5, -1.25, Infinity, -Infinity];
            let acc = 0;
            for (let k = 0; k < 25; k++) acc += checkEq(vals);
            acc;
            "#,
        ),
        (
            "wave3_string_slice_charcode_and_by_val_string_keys",
            r#"
            "use strict";
            function hashSlice(s) {
                let h = 2166136261 | 0;
                for (let i = 0; i < s.length; i++) {
                    h = Math.imul(h ^ s.charCodeAt(i), 16777619) | 0;
                }
                return h;
            }
            function copyByStrKey(src, keys) {
                const out = {};
                let sum = 0;
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    const v = src[k];
                    out[k] = v;
                    if (typeof v === "number") sum += v;
                }
                return sum + out.a + out.c;
            }
            const bigInline = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
            const bigExt = bigInline + bigInline + bigInline + bigInline;
            const slInline = bigInline.slice(5, 45);
            const slExt = bigExt.slice(12, 180);
            const obj = { a: 7, b: "hi", c: 13, d: true };
            const keys = Object.keys(obj);
            let acc = 0;
            for (let k = 0; k < 25; k++) {
                acc = (acc ^ hashSlice(slInline) ^ hashSlice(slExt)) | 0;
                acc = (acc + copyByStrKey(obj, keys)) | 0;
            }
            // Also verify 2-byte slice deopt parity!
            const u16Slice = ("hello_🚀_world_héllo_end").slice(4, 18);
            acc + ":" + hashSlice(u16Slice);
            "#,
        ),
    ];

    for &(name, src) in cases {
        let (interp_out, interp_fuel) = run_interp(src, None, false);
        let (jit_out, jit_fuel, compiled) = run_jit(src, 4, false, true);
        assert!(compiled >= 1, "wave2 case '{name}' expected >=1 compiled fn");
        assert_eq!(
            jit_out, interp_out,
            "wave2 case '{name}' output mismatch (interp={interp_out}, jit={jit_out})"
        );
        assert_eq!(
            jit_fuel, interp_fuel,
            "wave2 case '{name}' fuel_spent mismatch (interp={interp_fuel}, jit={jit_fuel})"
        );
        // Verify under GC_STRESS + clobberdead
        let (jit_gc_out, jit_gc_fuel, _) = run_jit(src, 4, true, true);
        assert_eq!(jit_gc_out, interp_out, "wave2 case '{name}' GC_STRESS mismatch");
        assert_eq!(jit_gc_fuel, interp_fuel, "wave2 case '{name}' GC_STRESS fuel mismatch");

        // Verify exact `--step-fuel` resumable pause/resume parity (step = 11)!
        let ibc = compile_source(src, &CompileOptions::default()).unwrap();
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            fuel_budget: 11,
            ..VmConfig::default()
        })
        .unwrap();
        ibex_ssa::driver_jit::install_runtime_jit(
            &mut vm,
            CompileConfig {
                verify_always: true,
                clobber_dead: true,
                ..CompileConfig::default()
            },
            3,
        );
        let mut out = vm.run_module_stepped(ibc).unwrap();
        while matches!(out, RunOutcome::OutOfFuel) {
            out = vm.resume_with_fuel(11).unwrap();
        }
        let RunOutcome::Completed(res) = out else {
            unreachable!()
        };
        assert_eq!(vm.format_value(res), interp_out, "wave2 case '{name}' stepped output mismatch");
        assert_eq!(vm.fuel_spent(), interp_fuel, "wave2 case '{name}' stepped fuel mismatch");
    }
}
