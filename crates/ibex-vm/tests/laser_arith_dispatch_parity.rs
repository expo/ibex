//! Phase 9 Step 9.1 handler-level parity test for Laser A3 (`laser-arith-dispatch`, 11/11 Lean).
//!
//! Runs under BOTH default hand-written C dispatch and `--features laser-arith-dispatch` (including
//! on `expo/ibex`'s `macos-arm64` CI job where Apple Silicon `fjcvtzs` executes natively!), and
//! verifies via `ibex_vm::vm::laser_arith_dispatch_active()` that the active C dispatch path
//! matches the compiled feature flag (zero silent fallback).

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};
use std::sync::{Arc, Mutex};

fn run_js(src: &str) -> String {
    let ibc = compile_source(
        src,
        &CompileOptions {
            is_typescript: false,
            ..Default::default()
        },
    )
    .expect("compile_source failed");
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_cb = Arc::clone(&logs);
    vm.print_sink = Some(Box::new(move |line| {
        logs_cb.lock().unwrap().push(line.to_owned());
    }));
    vm.run_module(ibc).expect("run_module failed");
    logs.lock().unwrap().join("\n")
}

#[test]
fn step_91_a3_active_probe_matches_feature_flag() {
    let expected = cfg!(feature = "laser-arith-dispatch");
    assert_eq!(
        ibex_vm::vm::laser_arith_dispatch_active(),
        expected,
        "ibex_vm::vm::laser_arith_dispatch_active() disagreed with cfg!(feature = \"laser-arith-dispatch\")"
    );
}

#[test]
fn step_91_a3_handlers_toint32_edges_incdec_negzero_immediates_and_fallbacks() {
    let src = r#"
        "use strict";
        // 1. Nonzero ToInt32 slow-path edges (2^63-1024, +/-(2^63+2048), 2^84-2^31, 2^84, 4294967295.75, -0, NaN, +/-Inf)
        const vals = [
            0, -0, 1.9, -1.9,
            2147483647, -2147483648, 2147483648,
            4294967295.75, -4294967295.75,
            9007199254740991, -9007199254740991,
            9223372036854774784, -9223372036854774784,
            9223372036854775808, -9223372036854775808,
            9223372036854777856, -9223372036854777856,
            19342813113834064647815168, -19342813113834064647815168,
            19342813113834066795298816,
            Infinity, -Infinity, NaN
        ];
        const or0 = vals.map(v => v | 0);
        print("or0:" + or0.join(","));

        // 2. Immediate bitwise & shift opcodes (BitAndI8N, BitAndU16N, ShlI8, ShrI8, UShrI8, AddI8N)
        function immOps(x) {
            const a = (x + 17) + (-9);
            const b = (x & 127) ^ (x & 65535);
            const c = (x << 3) + (x >> 2) + (x >>> 1);
            return [a, b, c].join("/");
        }
        print("imm_neg:" + immOps(-100));
        print("imm_u32:" + immOps(4294967295.75));
        print("imm_big:" + immOps(9223372036854777856));
        print("imm_str:" + immOps("42"));

        // 3. IncDec (delta = 0, +1, -1) including -0.0 preservation, BigInt, primitives, and throwing valueOf!
        function testUnaryPlus(v) { return +v; }
        const nz = testUnaryPlus(-0);
        print("unary_plus_neg_zero:" + Object.is(nz, -0));
        print("unary_plus_prim:" + (+true) + "," + (+false) + "," + (+null) + "," + Number.isNaN(+undefined));
        let bi = 41n;
        bi++;
        print("bigint_inc:" + bi.toString());
        bi--;
        print("bigint_dec:" + bi.toString());
        let cnt = -0;
        const post = cnt++;
        print("post_inc_neg_zero:" + Object.is(post, -0) + "," + cnt);
        let objThrown = "no";
        try {
            let bad = { valueOf() { throw new Error("boom_inc"); } };
            bad++;
        } catch (e) {
            objThrown = e.message;
        }
        print("throw_inc:" + objThrown);

        // 4. Arithmetic binops, signed >> vs unsigned >>>, comparisons (< <= > >=), and IncAndJLessN8 loop + fuel refill
        let acc = 0;
        for (let i = 0; i < 50000; i++) {
            const s = (i - 25000) >> 2;
            const u = (i - 25000) >>> 2;
            if (s < 0 && u >= 1000000000) acc += (s & 15) + (u & 15);
            else if (s <= 100 && s > -1) acc += 1;
        }
        print("loop_acc:" + acc);
        print("shifts:" + ((-8) >> 1) + "," + ((-1) >> 0) + "," + ((-1) >>> 0) + "," + (~0) + "," + (-(-0) === 0 && !Object.is(-(-0), -0)));
    "#;

    let out = run_js(src);
    let expected = [
        "or0:0,0,1,-1,2147483647,-2147483648,-2147483648,-1,1,-1,1,-1024,1024,0,0,2048,-2048,-2147483648,-2147483648,0,0,0,0",
        "imm_neg:-92/65408/2147482773",
        "imm_u32:4294967303.75/65408/2147483638",
        "imm_big:9223372036854778000/2048/17920",
        "imm_str:4217-9/0/367",
        "unary_plus_neg_zero:true",
        "unary_plus_prim:1,0,0,true",
        "bigint_inc:42",
        "bigint_dec:41",
        "post_inc_neg_zero:true,1",
        "throw_inc:boom_inc",
        "loop_acc:375644",
        "shifts:-4,-1,4294967295,-1,true",
    ]
    .join("\n");
    assert_eq!(out, expected);
}
