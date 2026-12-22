use super::*;
use crate::{CompileConfig, arch::TargetArch, compile_function_detailed};
use ibex_compile::{CompileOptions, compile_source};

#[test]
fn unsigned_shifts_lower_without_feedback_on_both_targets() {
    let src = "function shift(x, n) { return (x >>> n) + (x >>> 32) + (x >>> 33); } shift(-1, 0);";
    let bc = compile_source(src, &CompileOptions::default()).unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    for target in [TargetArch::Aarch64, TargetArch::X86_64] {
        let cfg = CompileConfig {
            target,
            build: BuildConfig {
                skip_profitability: true,
                ..BuildConfig::default()
            },
            verify_always: true,
            ..CompileConfig::default()
        };
        let (h, _, code) =
            compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
        assert!(code.hot_len > 0);
        let live = || h.insts.iter().filter(|i| !i.dead).map(|i| &i.op);
        assert!(live().any(
            |op| matches!(op, HirOp::I32Bin { op: IntBinOp::UShr, b, .. }
            if !matches!(h.inst(*b).op, HirOp::ConstI32(_)))
        ));
        if std::env::var_os("IBEX_JIT_NO_USHR_I8").is_none() {
            assert_eq!(
                live().filter(|op| matches!(op, HirOp::U32ToF64(_))).count(),
                2
            );
            assert!(
                h.blocks
                    .iter()
                    .all(|b| !matches!(b.term, Terminator::Deopt { .. }))
            );
        }
    }
}

#[test]
fn unsigned_constant_shift_keeps_the_high_bit_on_return() {
    for count in [0, 32, -32] {
        let mut h = HirFunction::new(0, 1, 0);
        let bb = h.new_block(0);
        let bits = h.emit(bb, 0, ValueType::UNBOXED_I32, HirOp::ConstI32(-1));
        let n = h.emit(bb, 0, ValueType::UNBOXED_I32, HirOp::ConstI32(count));
        let val = h.bitwise(bb, 0, IntBinOp::UShr, bits, n);
        h.blocks[0].term = Terminator::Return(val);
        crate::rules::run_rules(&mut h);
        assert!(matches!(h.inst(val).op, HirOp::ConstF64(b) if f64::from_bits(b) == 4294967295.0));
    }
}

#[test]
fn unsigned_conversion_folds_for_bitwise_consumers_but_keeps_index_checks() {
    let mut h = HirFunction::new(0, 1, 0);
    let bb = h.new_block(0);
    let bits = h.add_block_param(bb, ValueType::UNBOXED_I32);
    let val = h.emit(bb, 0, ValueType::UNBOXED_F64, HirOp::U32ToF64(bits));
    let deopt = h.add_deopt(DeoptState {
        bc_pc: 1,
        reg_map: vec![(0, val)],
    });
    let index = h.emit(
        bb,
        1,
        ValueType::UNBOXED_I32,
        HirOp::GuardIndex { val, deopt },
    );
    let truncated = h.emit(bb, 2, ValueType::UNBOXED_I32, HirOp::F64ToI32(val));
    h.blocks[0].term = Terminator::Return(truncated);
    crate::rules::run_rules(&mut h);
    assert!(!h.inst(index).dead);
    assert_eq!(h.deopts[deopt as usize].reg_map, [(0, val)]);
    assert!(matches!(h.blocks[0].term, Terminator::Return(v) if v == bits));
}

#[cfg(all(
    feature = "jit",
    unix,
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
fn unsigned_shifts_preserve_high_bits_coercion_order_and_fuel() {
    let src = r#"
        function shift(x, n) {
            const high = x >>> 0;
            const w = x >>> n;
            return w + high + (x >>> 32) + (x >>> 33);
        }
        let ok = 0;
        for (let i = 0; i < 40; i++) {
            if (shift(-1, i & 1) === (i & 1 ? 12884901884 : 15032385532)) ok++;
        }
        if (shift(-1.75, -32.5) === 15032385532) ok++;
        if (shift(4294967297, Infinity) === 3) ok++;
        if (shift(NaN, 0) === 0 && shift(-0, 12) === 0) ok++;
        // Deopt on the count with a live unsigned result.
        if (shift(-1, "0") === 15032385532) ok++;
        let calls = 0;
        const left = { valueOf() { calls = calls * 10 + 1; return -1 } };
        const right = { valueOf() { calls = calls * 10 + 2; return 32 } };
        if (shift(left, right) === 15032385532 && calls === 11211) ok++;
        try { shift(-1, { valueOf() { calls++; throw 33 } }) }
        catch (e) { if (e === 33 && calls === 11212) ok++ }
        globalThis.result = ok;
    "#;
    crate::slots::check_storage_case(src, 46.0, |h| {
        std::env::var_os("IBEX_JIT_NO_USHR_I8").is_some()
            || h.insts
                .iter()
                .any(|i| !i.dead && matches!(i.op, HirOp::U32ToF64(_)))
    });
}
