use super::*;

fn conversion(use_jscvt: bool) -> Vec<u8> {
    let mut buf = CodeBuf::new();
    let mut a = Arm64Asm::new(&mut buf);
    a.mov_x(X_SCR2, 0);
    emit_to_int32(&mut a, use_jscvt);
    a.str_w(X_SCR0, X_SCR2, 0);
    a.mov_x(0, X_SCR0);
    a.ret();
    buf.finish().unwrap().0
}

#[test]
fn jscvt_is_optional_in_cross_target_code() {
    let has_jscvt = |bytes: &[u8]| {
        bytes.as_chunks::<4>().0.contains(&0x1e7e_0009_u32.to_le_bytes())
    };
    assert!(!has_jscvt(&conversion(false)));
    assert!(has_jscvt(&conversion(true)));
    assert_eq!(crate::CompileConfig::default().aarch64_jscvt, ibex_vm::simd::has_hw_jscvt());
}

#[cfg(all(feature = "jit", unix, target_arch = "aarch64"))]
#[test]
fn to_int32_and_store_across_all_binary64_exponents() {
    for requested in [false, true] {
        let config = crate::CompileConfig {
            aarch64_jscvt: requested,
            ..Default::default()
        };
        let enabled = config.host_jscvt();
        assert_eq!(enabled, requested && ibex_vm::simd::has_hw_jscvt());
        let mut jit = crate::driver_jit::JitEngine::new(config);
        let entry = jit.publish_code(&conversion(enabled)).unwrap();
        // SAFETY: conversion implements AAPCS64 (x0 = output address, d0 = input,
        // x0 = zero-extended result). The owning engine lives through all calls.
        let convert: unsafe extern "C" fn(*mut u32, f64) -> u64 =
            unsafe { core::mem::transmute(entry) };
        for top in 0..4096_u64 {
            for fraction in [0, 1, 0x8_7654_3210_ffff, (1 << 52) - 1] {
                let x = f64::from_bits((top << 52) | fraction);
                let expected = crate::rules::js_to_i32_const(x) as u32;
                let mut stored = !expected;
                // SAFETY: the stub writes one aligned word to this local.
                let result = unsafe { convert(&mut stored, x) };
                assert_eq!((result, stored), (u64::from(expected), expected), "{x:?}");
            }
        }
    }
}
