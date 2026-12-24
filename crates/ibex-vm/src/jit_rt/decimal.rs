// @ref LLP 0032.002#2.1 — keep the mixed execution probe within its 24-byte buffer.
pub(super) fn fixed(n: f64, buf: &mut [u8; 24]) -> Option<usize> {
    debug_assert!((1e-6..1e21).contains(&n.abs()));
    let mut formatter = crate::string::F64FmtBuffer::new();
    let digits = formatter.format_finite(n).as_bytes();
    // A negative fraction just beyond 1e-6 can take 25 bytes.
    buf.get_mut(..digits.len())?.copy_from_slice(digits);
    Some(digits.len())
}

#[cfg(test)]
mod tests {
    use super::fixed;

    fn check(n: f64) {
        let expected = ibex_value::js_f64_to_string(n);
        let mut buf = [0xa5; 24];
        let count = fixed(n, &mut buf);
        if expected.len() > buf.len() {
            assert_eq!(count, None);
            assert_eq!(buf, [0xa5; 24]);
        } else {
            assert_eq!(&buf[..count.unwrap()], expected.as_bytes(), "{n}");
        }
    }

    #[test]
    fn fixed_matches_value_formatter_at_binary_and_decimal_boundaries() {
        for exp in -19..=69 {
            let x = 2_f64.powi(exp);
            for n in [x.next_down(), x, x.next_up()] {
                check(n);
                check(-n);
            }
        }
        check(2_f64.powi(50) + 0.25);
        check(-1e-6_f64.next_up());
        let mut seed = 59u64;
        for exp in 1003..=1092 {
            for _ in 0..96 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let n = f64::from_bits((exp << 52) | (seed & ((1 << 52) - 1)));
                if (1e-6..1e21).contains(&n) {
                    check(n);
                    check(-n);
                }
            }
        }
        for exp in -6..=21 {
            let x = 10_f64.powi(exp);
            for n in [x.next_down(), x, x.next_up()] {
                if (1e-6..1e21).contains(&n) {
                    check(n);
                    check(-n);
                }
            }
        }
    }
    #[test]
    fn number_to_string_uses_the_probe_and_drops_the_weak_caches() {
        use crate::{Vm, builtin_ids::BuiltinId};
        use ibex_value::Value;
        fn attempt(vm: &mut Vm, n: f64, args: &[u64]) -> Option<Value> {
            let mut out = 0;
            // SAFETY: the operands are live numbers and the probe cannot collect.
            let hit = unsafe {
                super::super::ibex_try_call_native_fast(
                    vm.state.as_ptr(),
                    vm.state.cage_base,
                    BuiltinId::NumberToString as u32,
                    Value::from_f64(n).raw(),
                    args.as_ptr(),
                    args.len() as u32,
                    &mut out,
                )
            };
            (hit != 0).then_some(Value(out))
        }
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;
        let [two, ten] = [2.0, 10.0].map(|r| Value::from_f64(r).raw());
        assert_eq!(attempt(&mut vm, 12.5, &[]), None);
        let stubs = [core::ptr::null()];
        vm.state.jit_stubs = stubs.as_ptr();
        let base = vm.state.nursery_ptr;
        assert_eq!(attempt(&mut vm, 12.5, &[two]), None);
        assert_eq!(attempt(&mut vm, 12.5, &[ten, ten]), None);
        assert_eq!(attempt(&mut vm, 1e21, &[]), None);
        vm.state.gc_stress = 1;
        assert_eq!(attempt(&mut vm, 12.5, &[]), None);
        vm.state.gc_stress = 0;
        assert_eq!(vm.state.nursery_ptr, base);
        // The short decimal keeps the caches in `String(n)`. Here the VM allocated it.
        for n in [12.5, -1.0 / 3.0, 2_147_483_648.0] {
            for args in [&[][..], &[ten]] {
                let start = vm.state.nursery_ptr;
                vm.state.concat_keys = [1, 2];
                let got = attempt(&mut vm, n, args);
                if std::env::var_os("IBEX_JIT_NO_DECIMAL").is_some() {
                    assert_eq!(got, None);
                    continue;
                }
                let want = ibex_value::js_f64_to_string(n);
                assert_eq!(vm.format_value(got.unwrap()), want);
                assert_eq!(vm.state.concat_keys, [0; 2]);
                let size = ibex_heap::string_inline_size(want.len()) as u32;
                assert_eq!(vm.state.nursery_ptr - start, size);
            }
        }
        vm.state.jit_stubs = core::ptr::null();
    }
}
