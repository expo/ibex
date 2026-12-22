//! @ref LLP 0032.002#2.4 — guard the saved callee after evaluating both arguments.
use super::*;

impl Arm64Emitter<'_> {
    /// X5 is the live callee. A different function still gets the normal
    /// closure path. Coercion resumes at the call with its arguments intact.
    pub(super) fn try_square(&mut self, inst: &HirInst, miss: Label, done: Label) {
        let HirOp::Call { args, .. } = &inst.op else {
            return;
        };
        let &[base, exponent] = args.as_slice() else {
            return;
        };
        let bits = match self.hir.inst(exponent).op {
            HirOp::ConstTagged(bits) => bits,
            HirOp::BoxF64(v) => match self.hir.inst(v).op {
                HirOp::ConstF64(bits) => bits,
                _ => return,
            },
            _ => return,
        };
        if bits != 2.0f64.to_bits() || std::env::var_os("IBEX_AOT_NO_ARM_SQUARE").is_some() {
            return;
        }

        let ordinary = self.buf.new_label();
        Arm64Asm::new(&mut self.buf).cbz_w(5, miss);
        self.guard_native(5, BID_MATH_POW, ordinary);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(X_SCR1, X_SCR2, NF_OFF_BOUND_CAP as u32);
        a.cbnz_w(X_SCR1, miss);
        self.load_gp(X_SCR0, base);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
        a.cmp_x(X_SCR0, X_SCR1);
        a.b_cond(ArmCond::Cs, miss);

        // dispatch_native.c uses one multiplication for exponent +2. Like
        // that native operation, this neither collects nor charges JS entry.
        // @ref LLP 0001#3.1 — publish only canonical boxed NaNs.
        let ordered = a.buf.new_label();
        a.fmov_d_x(D_SCR0, X_SCR0);
        a.fmul_d(D_SCR0, D_SCR0, D_SCR0);
        a.fcmp_d(D_SCR0, D_SCR0);
        a.fmov_x_d(X_SCR2, D_SCR0);
        a.b_cond(ArmCond::Vc, ordered);
        a.mov_imm64(X_SCR2, VAL_CANONICAL_NAN);
        a.buf.bind(ordered);
        self.store_gp(inst.val, X_SCR2);
        Arm64Asm::new(&mut self.buf).b(done);
        self.buf.bind(ordinary);
    }
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn literal_square_retains_the_ordinary_call_and_original_pc() {
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use ibex_compile::{CompileOptions, compile_source};

    let mut square = CodeBuf::new();
    let mut a = Arm64Asm::new(&mut square);
    a.fmul_d(D_SCR0, D_SCR0, D_SCR0);
    a.fcmp_d(D_SCR0, D_SCR0);
    let mut ordinary = CodeBuf::new();
    let mut a = Arm64Asm::new(&mut ordinary);
    a.ldr_x(X_TMP, X_TMP, JitHelperId::CompactCallNoleaf as u32 * 8);
    a.blr(X_TMP);
    for (arguments, literal) in [
        ("x,2", true),
        ("x,3", false),
        ("x,y", false),
        ("x,2,3", false),
    ] {
        let bc = compile_source(
            &format!("function f(power,x,y){{ return power({arguments}); }}"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bc).unwrap();
        let cfg = CompileConfig {
            target: TargetArch::Aarch64,
            build: BuildConfig {
                skip_profitability: true,
                ..Default::default()
            },
            verify_always: true,
            ..Default::default()
        };
        let (hir, _, code) =
            compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
        assert!(hir.insts.iter().any(|i| !i.dead
            && matches!(i.op,
            HirOp::Call { deopt, .. } if hir.deopts[deopt as usize].bc_pc == i.bc_pc)));
        let has = |seq: &[u8]| {
            code.bytes[..code.hot_len]
                .windows(seq.len())
                .any(|w| w == seq)
        };
        assert!(has(&ordinary.hot));
        assert_eq!(
            has(&square.hot),
            literal && std::env::var_os("IBEX_AOT_NO_ARM_SQUARE").is_none()
        );
    }
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn repeated_square_keeps_a_single_checked_target_and_unboxed_products() {
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use ibex_compile::{CompileOptions, compile_source};
    let bc = compile_source(
        "function f(p,x){let sum=0;for(let i=0;i<3;i++)sum+=p(x-i,2)+p(x-i-1,2);return sum}",
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    let cfg = CompileConfig {
        target: TargetArch::Aarch64,
        build: BuildConfig {
            skip_profitability: true,
            ..Default::default()
        },
        verify_always: true,
        ..Default::default()
    };
    let (hir, _, _) =
        compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
    let live = || hir.insts.iter().filter(|i| !i.dead);
    let calls = live()
        .filter(|i| matches!(i.op, HirOp::Call { .. }))
        .count();
    if std::env::var_os("IBEX_AOT_NO_ARM_SQUARE").is_some()
        || std::env::var_os("IBEX_AOT_NO_ARM_SQUARE_GVN").is_some()
    {
        assert_eq!(calls, 2);
    } else {
        assert_eq!(calls, 0);
        assert_eq!(
            live()
                .filter(|i| matches!(
                    i.op,
                    HirOp::GuardNativeFn {
                        builtin_id: BID_MATH_POW,
                        ..
                    }
                ))
                .count(),
            1
        );
        assert_eq!(
            live()
                .filter(|i| matches!(i.op, HirOp::F64Bin {
            op: NumBinOp::Mul, a, b
        } if a == b))
                .count(),
            2
        );
    }
}
