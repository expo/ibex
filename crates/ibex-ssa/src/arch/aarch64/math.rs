use super::*;

// @ref LLP 0029#3.3 — only exact, positive integer divisors fit this path.
fn divisor(op: &HirOp) -> Option<u32> {
    let HirOp::ConstF64(bits) = *op else {
        return None;
    };
    let d = f64::from_bits(bits);
    let n = d as u32;
    (n != 0 && d == f64::from(n)).then_some(n)
}

fn remainder(a: &mut Arm64Asm<'_>, out: u32, lhs: u32, divisor: u32, slow: Label) {
    // Sign and biased exponent together reject negative zero, negatives,
    // NaNs, infinities and values >= 2^32 before either operand changes.
    a.fmov_x_d(X_SCR1, lhs);
    a.lsr_x_imm(X_SCR1, X_SCR1, 52);
    a.cmp_w_imm(X_SCR1, 1023 + 32);
    a.b_cond(ArmCond::Cs, slow);
    // Truncation preserves the quotient for an integral divisor. Its
    // multiple fits in u32 and subtracts exactly, even for fractional lhs.
    a.fcvtzs_x_d(X_SCR0, lhs);
    a.mov_imm64(X_SCR1, u64::from(divisor));
    a.udiv_w(X_SCR0, X_SCR0, X_SCR1);
    a.mul_w(X_SCR0, X_SCR0, X_SCR1);
    debug_assert_ne!(lhs, D_SCR1);
    a.ucvtf_d_w(D_SCR1, X_SCR0);
    a.fsub_d(out, lhs, D_SCR1);
}

// @ref LLP 0037.000#22 — measure the lookup separately from its consumer.
#[cfg(not(feature = "jit"))]
#[derive(PartialEq)]
pub(super) enum ArrayCheck { Off, Lookup, Full }

#[cfg(not(feature = "jit"))]
pub(super) fn array_check() -> ArrayCheck {
    match std::env::var("IBEX_AOT_ARRAY_CHECK").as_deref() {
        Ok("lookup") => ArrayCheck::Lookup,
        Ok("1") => ArrayCheck::Full,
        _ => ArrayCheck::Off,
    }
}

impl Arm64Emitter<'_> {
    pub(super) fn fp_destination(&self, dst: ValId) -> u32 {
        match self.lir.val_loc[dst.0 as usize] {
            Loc::FpReg(reg) => ALLOC_FP[reg as usize],
            _ => D_SCR0,
        }
    }

    // @ref LLP 0037.000#17 — fold the record stride and field into
    // their consumers. Avoid scratch copies for register operands.
    pub(super) fn word_binary(&mut self, dst: ValId, op: IntBinOp, lhs: ValId, rhs: ValId) {
        let left = self.gp_operand(lhs, X_SCR0);
        let out = match self.lir.val_loc[dst.0 as usize] {
            Loc::GpReg(r) => ALLOC_GP[r as usize],
            _ => X_SCR0,
        };
        let k = match self.hir.inst(rhs).op {
            HirOp::ConstI32(k) => Some(k as u32),
            _ => None,
        };
        let mut a = Arm64Asm::new(&mut self.buf);
        match (op, k) {
            (IntBinOp::Add, Some(n @ 0..4096)) => a.add_w_imm(out, left, n),
            (IntBinOp::Sub, Some(n @ 0..4096)) => a.sub_w_imm(out, left, n),
            (IntBinOp::Shl, Some(n)) if n & 31 != 0 => a.lsl_w_imm(out, left, n & 31),
            (IntBinOp::Shr, Some(n)) => a.asr_w_imm(out, left, n & 31),
            (IntBinOp::UShr, Some(n)) => a.lsr_w_imm(out, left, n & 31),
            _ => {
                let right = self.gp_operand(rhs, X_SCR1);
                let mut a = Arm64Asm::new(&mut self.buf);
                match op {
                    IntBinOp::Add => a.add_w(out, left, right),
                    IntBinOp::Sub => a.sub_w(out, left, right),
                    IntBinOp::Mul => a.mul_w(out, left, right),
                    IntBinOp::BitAnd => a.and_w(out, left, right),
                    IntBinOp::BitOr => a.orr_w(out, left, right),
                    IntBinOp::BitXor => a.eor_w(out, left, right),
                    IntBinOp::Shl => a.lslv_w(out, left, right),
                    IntBinOp::Shr => a.asrv_w(out, left, right),
                    IntBinOp::UShr => a.lsrv_w(out, left, right),
                }
            }
        }
        self.store_gp(dst, out);
    }

    pub(super) fn word_to_f64(&mut self, dst: ValId, val: ValId, unsigned: bool) {
        let src = if let Loc::GpReg(reg) = self.lir.val_loc[val.0 as usize] {
            ALLOC_GP[reg as usize]
        } else {
            self.load_gp(X_SCR0, val);
            X_SCR0
        };
        let out = self.fp_destination(dst);
        let mut a = Arm64Asm::new(&mut self.buf);
        if unsigned {
            a.ucvtf_d_w(out, src);
        } else {
            a.scvtf_d_w(out, src);
        }
        self.store_fp(dst, out);
    }

    pub(super) fn fp_operand(&mut self, val: ValId, scratch: u32) -> u32 {
        if let Loc::FpReg(reg) = self.lir.val_loc[val.0 as usize] {
            ALLOC_FP[reg as usize]
        } else {
            self.load_fp(scratch, val);
            scratch
        }
    }

    // @ref LLP 0029#3.3 — the allocator's ARM64 FP registers survive helper calls.
    pub(super) fn float_binary(&mut self, dst: ValId, op: NumBinOp, left: ValId, right: ValId) {
        let lhs = self.fp_operand(left, D_SCR0);
        let rhs = self.fp_operand(right, D_SCR1);
        let out = self.fp_destination(dst);
        let mut a = Arm64Asm::new(&mut self.buf);
        match op {
            NumBinOp::Add => a.fadd_d(out, lhs, rhs),
            NumBinOp::Sub => a.fsub_d(out, lhs, rhs),
            NumBinOp::Mul => a.fmul_d(out, lhs, rhs),
            NumBinOp::Div => a.fdiv_d(out, lhs, rhs),
            NumBinOp::Mod => {
                let exit = divisor(&self.hir.inst(right).op)
                    .filter(|_| std::env::var_os("IBEX_JIT_NO_ARM_MOD").is_none())
                    .map(|n| {
                        let slow = a.buf.new_label();
                        let done = a.buf.new_label();
                        remainder(&mut a, out, lhs, n, slow);
                        a.buf.bind(done);
                        a.buf.set_section(Section::Far);
                        a.buf.bind(slow);
                        done
                    });
                a.mov_x(0, X_VM);
                a.mov_imm64(1, 4);
                // @ref LLP 0001#3.1 — a Float64Array may supply any
                // NaN payload. SlowNumBinop expects two tagged numbers.
                for (reg, fp) in [(2, lhs), (3, rhs)] {
                    let ok = a.buf.new_label();
                    a.fmov_x_d(reg, fp);
                    a.fcmp_d(fp, fp);
                    a.b_cond(ArmCond::Vc, ok);
                    a.mov_imm64(reg, VAL_CANONICAL_NAN);
                    a.buf.bind(ok);
                }
                self.emit_call_helper(JitHelperId::SlowNumBinop);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.fmov_d_x(out, 0);
                if let Some(done) = exit {
                    a.b(done);
                    a.buf.set_section(Section::Hot);
                }
            }
        }
        self.store_fp(dst, out);
    }
}

#[cfg(all(
    test,
    feature = "jit",
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "macos")
))]
#[test]
fn floating_point_operands_survive_spills_and_remainder_calls() {
    use ibex_vm::{Vm, VmConfig};

    let source = r#"
        function mixed(a, b, c, d, e, f, g, h) {
            const p = a + d, q = b - e, r = c * f, s = d / g;
            const t = e % h;
            return ((p * q + r / s) - t) / (a + b + c + d + e + f + g + h);
        }
        let sum = 0;
        for (let i = 0; i < 1000; i++) {
            sum += mixed(1 + i / 1024, 4, 3.125, 6.5, 9, -2, 0.75, 2.25);
        }
        globalThis.result = sum === -1618.6736777433694 &&
            Number.isNaN(mixed(1, 2, 3, 4, 5, 6, 7, 0));
    "#;
    let code = ibex_compile::compile_source(
        source,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = |jit| {
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        if jit {
            crate::driver_jit::install_runtime_jit(&mut vm, crate::CompileConfig::default(), 3);
        }
        vm.run_module(code.clone()).unwrap();
        if jit {
            assert!(crate::driver_jit::runtime_jit_stats(&vm).unwrap().0 > 0);
        }
        let answer = vm.get_global("result");
        assert_eq!(vm.format_value(answer), "true");
        vm.fuel_spent()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn remainder_needs_a_positive_exact_u32_constant() {
    for d in [
        0.0,
        -0.0,
        -1.0,
        0.25,
        3.125,
        4294967296.0,
        f64::INFINITY,
        f64::NAN,
    ] {
        assert_eq!(divisor(&HirOp::ConstF64(d.to_bits())), None);
    }
    for n in [1, 3, 65537, u32::MAX] {
        assert_eq!(divisor(&HirOp::ConstF64(f64::from(n).to_bits())), Some(n));
    }
}

#[cfg(all(test, unix, feature = "jit", target_arch = "aarch64"))]
#[test]
fn remainder_handles_fractional_dividends_and_preserves_input_on_miss() {
    let mut jit = crate::driver_jit::JitEngine::new(crate::CompileConfig::default());
    for n in [1, 3, 256, 65537, u32::MAX] {
        let mut buf = CodeBuf::new();
        let mut a = Arm64Asm::new(&mut buf);
        let slow = a.buf.new_label();
        remainder(&mut a, D_SCR0, D_SCR0, n, slow);
        a.buf.bind(slow);
        a.ret();
        let entry = jit.publish_code(&buf.finish().unwrap().0).unwrap();
        // SAFETY: the leaf takes and returns d0, using only volatile
        // registers. Its code remains published until the engine drops.
        let run: unsafe extern "C" fn(f64) -> f64 = unsafe { core::mem::transmute(entry) };
        for x in [
            -0.0,
            -6.0,
            -0.5,
            0.0,
            f64::from_bits(1),
            0.25,
            3.0,
            3.25,
            65537.75,
            4294967295.0,
            4294967296.0_f64.next_down(),
            4294967296.0,
            f64::INFINITY,
            f64::NAN,
        ] {
            let expected = if x.is_sign_positive() && x < 4294967296.0 {
                x % f64::from(n)
            } else {
                x
            };
            // SAFETY: the generated function accepts all binary64 inputs.
            assert_eq!(unsafe { run(x) }.to_bits(), expected.to_bits(), "{x} % {n}");
        }
    }
}

impl Arm64Emitter<'_> {
    pub(super) fn numeric_add(&mut self, dst: ValId, lhs: ValId, rhs: ValId, deopt: u32) {
        // On a type miss resume at the addition
        // with both evaluated operands, so the callee runs exactly once.
        let miss = self.alloc_deopt_stub(deopt);
        self.load_gp(X_SCR0, lhs);
        self.load_gp(X_SCR1, rhs);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(X_SCR2, VAL_FIRST_TAG_BITS);
        for reg in [X_SCR0, X_SCR1] {
            a.cmp_x(reg, X_SCR2);
            a.b_cond(ArmCond::Cs, miss);
        }
        a.fmov_d_x(D_SCR0, X_SCR0);
        a.fmov_d_x(D_SCR1, X_SCR1);
        a.fadd_d(D_SCR0, D_SCR0, D_SCR1);
        a.fmov_x_d(X_SCR0, D_SCR0);
        // Never publish NaN bits that alias a tag.
        a.cmp_x(X_SCR0, X_SCR2);
        a.b_cond(ArmCond::Cs, miss);
        self.store_gp(dst, X_SCR0);
    }

    // @ref LLP 0037.000#22 — the low word of this guarded result
    // is the branch input. Other uses and recovery still see a tagged Boolean.
    #[cfg(not(feature = "jit"))]
    pub(super) fn array_truth(&mut self, dst: ValId, val: ValId) -> bool {
        if !matches!(self.hir.inst(val).op, HirOp::CallBuiltinOp { bid, .. }
            if u32::from(bid) == BID_ARRAY_IS_ARRAY) || array_check() != ArrayCheck::Full
        {
            return false;
        }
        const { assert!(VAL_ETAG_FALSE as u32 == 0 && VAL_ETAG_TRUE as u32 == 1) }
        let src = self.gp_operand(val, X_SCR0);
        Arm64Asm::new(&mut self.buf).mov_w(X_SCR0, src);
        self.store_gp(dst, X_SCR0);
        true
    }

    // @ref LLP 0037.000#22 — match inline_try_array_is_array. The
    // original call handles proxies, including nested and revoked ones.
    #[cfg(not(feature = "jit"))]
    fn array_test(&mut self, dst: ValId, arg: ValId, deopt: u32) {
        let miss = self.alloc_deopt_stub(deopt);
        let done = self.buf.new_label();
        let value = self.gp_operand(arg, X_SCR1);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(X_SCR0, VAL_ETAG_FALSE);
        a.cmp_pointer_tag(value, X_SCR2, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, done);
        a.cbz_w(value, miss);
        a.add_x_uxtw(X_SCR2, X_CAGE, value);
        a.ldrb_w(X_SCR2, X_SCR2, 0);
        a.cmp_w_imm(X_SCR2, ibex_heap::CellKind::Proxy as u32);
        a.b_cond(ArmCond::Eq, miss);
        a.ldr_w(X_SCR3, X_VM, VM_OFF_ARRAY_PROTO as u32);
        a.cmp_w_imm(X_SCR2, u32::from(CELL_ARRAY));
        // A real array sets Z directly. Otherwise compare with Array.prototype.
        a.ccmp_w(value, X_SCR3, 4, ArmCond::Ne);
        a.cset_w(X_SCR2, ArmCond::Eq);
        a.orr_x(X_SCR0, X_SCR0, X_SCR2);
        a.buf.bind(done);
        self.store_gp(dst, X_SCR0);
    }

    // @ref LLP 0032.003#2.3 — The caller checked the live callee. The
    // noncollecting helper declines coercions and revoked proxies. The scratch words
    // hold separate input and output slots below the first spill.
    pub(super) fn unary_probe(
        &mut self,
        dst: ValId,
        receiver: Option<ValId>,
        arg: ValId,
        bid: u16,
        deopt: u32,
    ) {
        #[cfg(all(test, feature = "jit", target_os = "macos", target_arch = "aarch64"))]
        LOG_EMITTED.set(true);
        #[cfg(not(feature = "jit"))]
        if u32::from(bid) == BID_ARRAY_IS_ARRAY && array_check() == ArrayCheck::Full {
            return self.array_test(dst, arg, deopt);
        }
        let miss = self.alloc_deopt_stub(deopt);
        self.load_gp(3, arg);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.str_x(3, X_SP, 8);
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        a.mov_imm64(2, u64::from(bid));
        if let Some(receiver) = receiver {
            self.load_gp(3, receiver);
        } else {
            a.mov_imm64(3, VAL_ETAG_UNDEFINED);
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.add_x_imm(4, X_SP, 8);
        a.mov_imm64(5, 1);
        a.add_x_imm(6, X_SP, 0);
        self.emit_call_helper(JitHelperId::TryCallNativeFast);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cbz_w(0, miss);
        a.ldr_x(X_SCR0, X_SP, 0);
        self.store_gp(dst, X_SCR0);
    }
}

#[cfg(all(test, feature = "jit", target_os = "macos", target_arch = "aarch64"))]
thread_local! {
    static LOG_EMITTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, feature = "jit", target_os = "macos", target_arch = "aarch64"))]
#[test]
fn logarithm_rechecks_the_target_and_defers_coercion() {
    use super::packed::tests::run;
    let src = r#"
      var calls=0, saved=Math.log;
      function scale(x,y) {
        var v=Math.log(x + y * y);
        return (v + y) * (v - y) + 2 * v;
      }
      for (var n=0;n<50;n++) print(scale(n,2));
      print(scale(-4,2),scale(-5,2),scale(Infinity,2));
      print(scale("2",3));
      Math.log=function(x){calls++;if(x===7)throw x;return this===Math ? 4 : -1;};
      print(scale(1,2),calls);
      try { scale(3,2); } catch(e) { print(e,calls); }
      Math.log=saved;
    "#;
    for step in [1, 13, 19, u64::MAX] {
        LOG_EMITTED.set(false);
        assert_eq!(run(src, step, false), run(src, step, true), "step {step}");
    }
    if std::env::var_os("IBEX_JIT_NO_ARM_LOG").is_none() {
        assert!(LOG_EMITTED.get());
    }
}
