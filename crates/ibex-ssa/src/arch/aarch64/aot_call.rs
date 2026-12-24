//! @ref LLP 0037.000#calls-in-either-direction — use the live closure and a prepared VM frame.
use super::*;

#[cfg(not(feature = "jit"))]
mod field_call;
#[cfg(not(feature = "jit"))]
mod store_call;

// @ref LLP 0032.002#2.2 — AOT_SITE_* in dispatch_abi.h reads these four fields.
pub(in crate::arch) fn compact_site(pc: u32, post_pc: u32, dst: u8, argc: usize) -> Option<u64> {
    let len = u8::try_from(post_pc.checked_sub(pc)?).ok()?;
    let argc = u16::try_from(argc).ok()?;
    if len == 0 {
        return None;
    }
    Some(u64::from(pc) | (u64::from(len) << 32) | (u64::from(dst) << 40) | (u64::from(argc) << 48))
}

// x5 holds the tagged callee. Leave the checked closure address in X_SCR2.
pub(super) fn same_module_closure(a: &mut Arm64Asm<'_>, miss: Label) {
    a.cmp_pointer_tag(5, X_SCR2, VAL_PTAG_OBJECT);
    a.b_cond(ArmCond::Ne, miss);
    closure_from_object(a, miss);
}

// X5 has the object tag. The offset, cell kind and module are still unchecked.
pub(super) fn closure_from_object(a: &mut Arm64Asm<'_>, miss: Label) {
    a.cbz_w(5, miss);
    a.add_x_uxtw(X_SCR2, X_CAGE, 5);
    a.ldrb_w(X_SCR1, X_SCR2, 0);
    a.cmp_w_imm(X_SCR1, u32::from(CELL_CLOSURE));
    a.b_cond(ArmCond::Ne, miss);
    a.ldr_w(X_SCR1, X_SCR2, CL_OFF_MOD_ID as u32);
    a.ldr_w(X_SCR0, X_VM, VM_OFF_CUR_MODULE_ID as u32);
    a.cmp_w(X_SCR0, X_SCR1);
    a.b_cond(ArmCond::Ne, miss);
}

// @ref LLP 0032.003#2.1 — recheck the live callee before charging an inlined call.
pub(super) fn check_target(a: &mut Arm64Asm<'_>, id: u32, miss: Label) {
    same_module_closure(a, miss);
    check_id(a, id, miss);
}

fn check_id(a: &mut Arm64Asm<'_>, id: u32, miss: Label) {
    a.ldr_w(
        X_SCR1,
        X_SCR2,
        core::mem::offset_of!(ibex_heap::ClosureCell, header.extra) as u32,
    );
    a.cmp_w_const(X_SCR1, X_SCR0, id);
    a.b_cond(ArmCond::Ne, miss);
}

// @ref LLP 0032.003#2.1 — inlining still has to observe stack exhaustion.
// The closure has been checked and X9–X11 are now scratch.
pub(super) fn check_child_space(a: &mut Arm64Asm<'_>, regs: u16, miss: Label) {
    a.add_x_imm(X_SCR0, X_FP, SIZE_CALL_FRAME as u32);
    a.ldr_x(X_SCR1, X_VM, VM_OFF_FRAMES_END as u32);
    a.cmp_x(X_SCR0, X_SCR1);
    a.b_cond(ArmCond::Cs, miss);
    a.ldrh_w(X_SCR2, X_FP, FP_OFF_NUM_REGS as u32);
    a.ldr_x(X_SCR0, X_FP, FP_OFF_REGS as u32);
    a.add_x_lsl(X_SCR0, X_SCR0, X_SCR2, 3);
    a.add_x_imm(X_SCR0, X_SCR0, 8 * u32::from(regs));
    a.ldr_x(X_SCR1, X_VM, VM_OFF_REG_STACK_END as u32);
    a.cmp_x(X_SCR0, X_SCR1);
    a.b_cond(ArmCond::Hi, miss);
}

#[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
impl Arm64Emitter<'_> {
    // @ref LLP 0032.003#2.1 — preserve the original call when its frame
    // would overflow, even though the inlined body does not need that frame.
    pub(super) fn guard_closure(&mut self, val: ValId, id: u32, deopt: u32) {
        let miss = self.alloc_deopt_stub(deopt);
        let Some(&(_, regs)) = self.hir.type_frames.iter().find(|&&(f, _)| f == id) else {
            Arm64Asm::new(&mut self.buf).b(miss);
            return;
        };
        self.load_gp(5, val);
        let mut a = Arm64Asm::new(&mut self.buf);
        check_target(&mut a, id, miss);
        a.ldr_w(X_SCR1, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.cmp_w_imm(X_SCR1, C_AOT_MAX_DEPTH);
        a.b_cond(ArmCond::Cs, miss);
        check_child_space(&mut a, regs, miss);
    }

    // @ref LLP 0032.002#2.4 — this probe never collects. A failed reservation
    // leaves the original frame (including arguments beyond num_regs) intact.
    pub(super) fn entry_rest(&mut self, dst: ValId, start: u8, deopt: u32) {
        let miss = self.alloc_deopt_stub(deopt);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        a.mov_x(2, X_FP);
        a.mov_imm64(3, u64::from(start));
        a.add_x_imm(4, X_SP, 0);
        self.emit_call_helper(JitHelperId::TryNewRestArray);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cbz_w(0, miss);
        a.ldr_x(X_SCR0, X_SP, 0);
        self.store_gp(dst, X_SCR0);
    }

    // @ref LLP 0004#spread-calls-to-javascript-closures — only actual Function
    // intrinsics can forward a call. Check the current method and receiver,
    // even when the property name or a previous resolution suggests a target.
    fn method_closure(&mut self, inst: &HirInst, miss: Label, returned: Label) {
        use ibex_vm::builtin_ids::BuiltinId;
        let HirOp::CallProp {
            obj,
            atom,
            ic,
            ref args,
            deopt,
            ..
        } = inst.op
        else {
            unreachable!()
        };
        self.probe_method(obj, atom, ic, miss);
        self.load_gp(6, obj);
        let mut a = Arm64Asm::new(&mut self.buf);
        let direct = a.buf.new_label();
        a.ldr_x(5, X_SP, 0);
        a.cmp_pointer_tag(5, X_SCR2, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, miss);
        a.cbz_w(5, miss);
        a.add_x_uxtw(X_SCR2, X_CAGE, 5);
        a.ldrb_w(X_SCR1, X_SCR2, 0);
        a.cmp_w_imm(X_SCR1, u32::from(CELL_CLOSURE));
        a.b_cond(ArmCond::Eq, direct);
        a.cmp_w_imm(X_SCR1, u32::from(CELL_NATIVE_FN));
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(X_SCR1, X_SCR2, 4);
        // @ref LLP 0037.000#20 — keep the direct branch for a replacement closure.
        // The helper checks the receiver only after we verify the live, unbound method.
        let candidate = if self.hir.char_code_at_atom == Some(atom) {
            Some(BuiltinId::StringCharCodeAt)
        } else if self.hir.set_has_atom == Some(atom) {
            Some(BuiltinId::SetHas)
        } else {
            None
        };
        if let (Some(id), [arg]) = (candidate, args.as_slice()) {
            a.cmp_w_imm(X_SCR1, id as u32);
            a.b_cond(ArmCond::Ne, miss);
            a.ldr_w(X_SCR1, X_SCR2, NF_OFF_BOUND_CAP as u32);
            a.cbnz_w(X_SCR1, miss);
            self.unary_probe(inst.val, Some(obj), *arg, id as u16, deopt);
            Arm64Asm::new(&mut self.buf).b(returned);
        } else {
            let check_module = a.buf.new_label();
            a.cmp_w_imm(X_SCR1, BuiltinId::FunctionCall as u32);
            a.b_cond(ArmCond::Eq, check_module);
            a.cmp_w_imm(X_SCR1, BuiltinId::FunctionApply as u32);
            a.b_cond(ArmCond::Ne, miss);
            a.buf.bind(check_module);
            a.cmp_pointer_tag(6, X_SCR2, VAL_PTAG_OBJECT);
            a.b_cond(ArmCond::Ne, miss);
            a.cbz_w(6, miss);
            a.add_x_uxtw(X_SCR2, X_CAGE, 6);
            a.ldrb_w(X_SCR1, X_SCR2, 0);
            a.cmp_w_imm(X_SCR1, u32::from(CELL_CLOSURE));
            a.b_cond(ArmCond::Ne, miss);
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.buf.bind(direct);
        a.ldr_w(X_SCR1, X_SCR2, CL_OFF_MOD_ID as u32);
        a.ldr_w(X_SCR0, X_VM, VM_OFF_CUR_MODULE_ID as u32);
        a.cmp_w(X_SCR0, X_SCR1);
        a.b_cond(ArmCond::Ne, miss);
    }

    // @ref LLP 0037.000#18 — the live same-module closure is in X5, its cell
    // in X_SCR2. Only scratch registers change before the entry charge.
    #[cfg(not(feature = "jit"))]
    fn try_numeric_call(&mut self, dst: ValId, args: &[ValId], returned: Label) {
        let Some(&(_, id, op)) = self.hir.leaf_calls.iter().find(|&&(v, _, _)| v == dst) else {
            return;
        };
        use crate::build_inline::profile::Leaf;
        if let Leaf::Stores(_) = op {
            // The receiver is only live after both method paths join.
            return;
        }
        let Some(&(_, regs)) = self.hir.type_frames.iter().find(|&&(f, _)| f == id) else {
            return;
        };
        let &[lhs, rhs] = args else { return };
        let generic = self.buf.new_label();
        let mut a = Arm64Asm::new(&mut self.buf);
        check_id(&mut a, id, generic);
        a.ldr_w(X_SCR1, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.cmp_w_imm(X_SCR1, C_AOT_MAX_DEPTH);
        a.b_cond(ArmCond::Cs, generic);
        check_child_space(&mut a, regs, generic);

        let op = match op {
            Leaf::Arithmetic(op) => op,
            Leaf::Stores(_) => unreachable!(),
            Leaf::Fields(fields) => {
                self.field_call(dst, id, [lhs, rhs], fields, generic, returned);
                self.buf.bind(generic);
                return;
            }
        };
        self.load_gp(X_SCR0, lhs);
        self.load_gp(X_SCR1, rhs);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(X_SCR2, VAL_FIRST_TAG_BITS);
        for src in [X_SCR0, X_SCR1] {
            a.cmp_x(src, X_SCR2);
            a.b_cond(ArmCond::Cs, generic);
        }
        // A low balance needs the ordinary call's refill or suspension.
        a.ldr_w(X_SCR2, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.subs_w_imm(X_SCR2, X_SCR2, 1);
        a.b_cond(ArmCond::Ls, generic);
        a.str_w(X_SCR2, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.fmov_d_x(D_SCR0, X_SCR0);
        a.fmov_d_x(D_SCR1, X_SCR1);
        match op {
            NumBinOp::Add => a.fadd_d(D_SCR0, D_SCR0, D_SCR1),
            NumBinOp::Sub => a.fsub_d(D_SCR0, D_SCR0, D_SCR1),
            NumBinOp::Mul => a.fmul_d(D_SCR0, D_SCR0, D_SCR1),
            NumBinOp::Div => a.fdiv_d(D_SCR0, D_SCR0, D_SCR1),
            NumBinOp::Mod => unreachable!("remainder is not a profiled leaf"),
        }
        // @ref LLP 0001#3.1 — leave signed zero unchanged and box a canonical NaN.
        let ordered = a.buf.new_label();
        a.fcmp_d(D_SCR0, D_SCR0);
        a.fmov_x_d(X_SCR2, D_SCR0);
        a.b_cond(ArmCond::Vc, ordered);
        a.mov_imm64(X_SCR2, VAL_CANONICAL_NAN);
        a.buf.bind(ordered);
        self.store_gp(dst, X_SCR2);
        Arm64Asm::new(&mut self.buf).b(returned);
        self.buf.bind(generic);
    }

    pub(super) fn aot_call(&mut self, inst: &HirInst, deopt: u32) {
        let (args, dst_bc_reg, bc_pc, post_pc) = match &inst.op {
            HirOp::Call {
                args,
                dst_bc_reg,
                bc_pc,
                post_pc,
                ..
            }
            | HirOp::CallProp {
                args,
                dst_bc_reg,
                bc_pc,
                post_pc,
                ..
            } => (args, dst_bc_reg, bc_pc, post_pc),
            _ => unreachable!(),
        };
        let miss = self.alloc_deopt_stub(deopt);
        let map = &self.hir.deopts[deopt as usize];
        let site = compact_site(*bc_pc, *post_pc, *dst_bc_reg, args.len());
        let Some(site) =
            site.filter(|_| !self.hir.has_exc_handlers && map.bc_pc == *bc_pc && args.len() <= 8)
        else {
            Arm64Asm::new(&mut self.buf).b(miss);
            return;
        };
        let returned = self.buf.new_label();
        // The helper installs the actual function's code, caches and captures.
        match &inst.op {
            HirOp::Call {
                callee, this_val, ..
            } => {
                self.load_gp(5, *callee);
                self.try_square(inst, miss, returned);
                same_module_closure(&mut Arm64Asm::new(&mut self.buf), miss);
                #[cfg(not(feature = "jit"))]
                self.try_numeric_call(inst.val, args, returned);
                self.load_gp(6, *this_val);
            }
            HirOp::CallProp { .. } => self.method_closure(inst, miss, returned),
            _ => unreachable!(),
        }
        #[cfg(not(feature = "jit"))]
        self.try_store_call(inst.val, args, returned);
        // Spills are relative to the original SP. Load them all before allocating argv.
        const REGS: [u32; 8] = [0, 1, 2, 3, 4, 8, 9, 10];
        for (&reg, &val) in REGS.iter().zip(args) {
            self.load_gp(reg, val);
        }
        let space = (8 * (args.len() as u32 + 1)).next_multiple_of(16);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.sub_x_imm(X_SP, X_SP, space);
        a.add_x_imm(7, X_SP, 8);
        for (i, &reg) in REGS[..args.len()].iter().enumerate() {
            a.str_x(reg, 7, i as u32 * 8);
        }
        a.mov_x(0, X_VM);
        a.mov_x(1, X_FP);
        a.ldr_x(2, X_VM, VM_OFF_FUNCS as u32);
        a.mov_imm64(
            X_SCR0,
            u64::from(self.hir.fn_id) * SIZE_FUNC_EXEC_META as u64,
        );
        a.add_x(2, 2, X_SCR0);
        a.mov_imm64(3, site);
        a.add_x_imm(4, X_SP, 0);
        self.emit_call_helper(JitHelperId::CompactCallNoleaf);
        let mut a = Arm64Asm::new(&mut self.buf);
        let failed = a.buf.new_label();
        a.cbnz_w(0, failed);
        a.ldr_x(X_SCR2, X_SP, 0);
        a.add_x_imm(X_SP, X_SP, space);
        self.store_gp(inst.val, X_SCR2);
        self.buf.bind(returned);

        // The child can have mutated the heap, thrown or paused. Never replay it.
        // On pause the child owns the destination and continuation, including fuel.
        self.buf.set_section(Section::Far);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.buf.bind(failed);
        a.add_x_imm(X_SP, X_SP, space);
        let done = a.buf.new_label();
        a.cmp_w_imm(0, STATUS_BUDGET as u32);
        a.b_cond(ArmCond::Ne, done);
        self.restore_registers(&map.reg_map, Some(*dst_bc_reg));
        self.buf.bind(done);
        self.emit_epilogue_return_w0();
        self.buf.set_section(Section::Hot);
    }
}

#[cfg(all(test, not(feature = "jit")))]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use ibex_compile::{CompileOptions, compile_source};

    fn compile(src: &str, predict: bool) -> (HirFunction, CompiledCode) {
        let bytes = compile_source(
            src,
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (hir, _, code) = compile_function_detailed(
            &view,
            1,
            &FeedbackSnapshot::default(),
            CompileConfig {
                target: TargetArch::Aarch64,
                aarch64_jscvt: false,
                build: BuildConfig {
                    skip_profitability: true,
                    predict_unary_builtins: predict,
                    ..Default::default()
                },
                verify_always: true,
                ..Default::default()
            },
        )
        .unwrap();
        (hir, code)
    }

    fn calls(code: &CompiledCode, id: JitHelperId) -> bool {
        call_count(code, id) != 0
    }

    fn call_count(code: &CompiledCode, id: JitHelperId) -> usize {
        let mut buf = CodeBuf::new();
        let mut asm = Arm64Asm::new(&mut buf);
        asm.ldr_x(X_TMP, X_TMP, id as u32 * 8);
        asm.blr(X_TMP);
        code.bytes[..code.hot_len]
            .windows(buf.hot.len())
            .filter(|w| *w == buf.hot)
            .count()
    }

    #[test]
    fn profiled_arithmetic_keeps_the_call_and_its_original_continuation() {
        let bytes = compile_source(
            "function calc(f,x,y){return f(x,y)}
             function product(x,y){return x*y}
             function sum(x,y){return x+y}
             function difference(x,y){return x-y}
             function quotient(x,y){return x/y}
             function effect(x,y){x();return x*y}
             function reversed(x,y){return y-x}
             function wrongArity(x,y,z){return x*y}
             async function promise(x,y){return x*y}",
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let find = |name: &str| {
            (0..view.header.num_functions)
                .find(|&id| {
                    view.string_to_rust(view.function_meta(id).unwrap().name_str)
                        .as_deref()
                        == Some(name)
                })
                .unwrap()
        };
        let caller = find("calc");
        let target = find("product");
        let compile = |id, post_pc, despec_pcs| {
            let mut snap = FeedbackSnapshot {
                fn_id: caller,
                ..Default::default()
            };
            snap.profile_calls.insert(post_pc, id);
            let cfg = CompileConfig {
                target: TargetArch::Aarch64,
                verify_always: true,
                build: BuildConfig {
                    skip_profitability: true,
                    despec_pcs,
                    ..Default::default()
                },
                ..Default::default()
            };
            let (hir, _, code) = compile_function_detailed(&view, caller, &snap, cfg).unwrap();
            assert!(calls(&code, JitHelperId::CompactCallNoleaf));
            assert!(hir.insts.iter().any(|i| !i.dead
                && matches!(i.op,
                HirOp::Call { bc_pc: 0, post_pc: 5, deopt, .. }
                    if hir.deopts[deopt as usize].bc_pc == 0)));
            (hir, code.bytes)
        };
        let enabled = std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none()
            && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
        for name in ["product", "sum", "difference", "quotient"] {
            let id = find(name);
            let (hir, bytes) = compile(id, 5, vec![]);
            let mut bin = CodeBuf::new();
            let mut a = Arm64Asm::new(&mut bin);
            match name {
                "product" => a.fmul_d(D_SCR0, D_SCR0, D_SCR1),
                "sum" => a.fadd_d(D_SCR0, D_SCR0, D_SCR1),
                "difference" => a.fsub_d(D_SCR0, D_SCR0, D_SCR1),
                "quotient" => a.fdiv_d(D_SCR0, D_SCR0, D_SCR1),
                _ => unreachable!(),
            }
            assert_eq!(bytes.windows(4).any(|w| w == bin.hot), enabled, "{name}");
            assert_eq!(
                hir.profiled_leaf_calls().next(),
                enabled.then_some((0, id))
            );
            let regs = view.function_meta(id).unwrap().num_regs;
            assert_eq!(hir.type_frames.contains(&(id, regs)), enabled);
        }
        let (_, ordinary) = compile(target, 5, vec![0]);
        assert_eq!(compile(target, 4, vec![]).1, ordinary);
        for id in [
            caller,
            u32::MAX,
            find("effect"),
            find("reversed"),
            find("wrongArity"),
            find("promise"),
        ] {
            assert_eq!(compile(id, 5, vec![]).1, ordinary);
        }
    }

    #[test]
    fn rest_and_forwarding_calls_keep_each_exit_at_the_pending_opcode() {
        let (hir, code) = compile(
            "function forward(pick, obj, ...xs) { return pick.call(obj).apply(obj,xs) }",
            false,
        );
        assert!(calls(&code, JitHelperId::TryNewRestArray));
        assert!(calls(&code, JitHelperId::CompactGetCallee));
        assert!(calls(&code, JitHelperId::CompactCallNoleaf));
        let mut pcs = Vec::new();
        for i in hir.insts.iter().filter(|i| !i.dead) {
            match i.op {
                HirOp::AllocRest { start: 2, deopt } | HirOp::CallProp { deopt, .. } => {
                    assert_eq!(hir.deopts[deopt as usize].bc_pc, i.bc_pc);
                    pcs.push(i.bc_pc);
                }
                _ => {}
            }
        }
        assert_eq!(pcs.len(), 3);
        assert!(pcs[0] == 0 && pcs[1] > 0 && pcs[2] > pcs[1]);
    }

    // @ref LLP 0037.000#22 — distinguish the cold property probe from
    // the hot path, and a split lookup from the eventual invocation.
    #[test]
    fn array_prediction_guards_the_saved_method_at_the_call() {
        let mode = math::array_check();
        let full = mode == math::ArrayCheck::Full;
        let (_, mut code) = compile("function test(x){return Array.isArray(x)?1:0}", true);
        assert_eq!(calls(&code, JitHelperId::CompactGetById), mode == math::ArrayCheck::Off);
        assert_eq!(calls(&code, JitHelperId::TryCallNativeFast), !full);
        assert_eq!(calls(&code, JitHelperId::SlowToBool), !full);
        code.hot_len = code.bytes.len();
        assert!(calls(&code, JitHelperId::CompactGetById));

        let (hir, _) = compile("function test(f){return Array.isArray(f())}", true);
        let mut argument_pc = None;
        let mut found = false;
        for i in hir.insts.iter().filter(|i| !i.dead) {
            match i.op {
                HirOp::Call { .. } => argument_pc = Some(i.bc_pc),
                HirOp::GuardNativeFn { val, builtin_id: BID_ARRAY_IS_ARRAY, deopt } => {
                    let method = hir.inst(val);
                    assert!(matches!(method.op, HirOp::GetById { .. }));
                    let pc = argument_pc.unwrap();
                    assert!(method.bc_pc < pc && pc < i.bc_pc);
                    assert_eq!(hir.deopts[deopt as usize].bc_pc, i.bc_pc);
                    found = true;
                }
                _ => {}
            }
        }
        assert!(found);
        let src = "function test(o,x){return o.isArray(x)}";
        assert_eq!(compile(src, true).1.bytes, compile(src, false).1.bytes);
    }

    // @ref LLP 0037.000#22 — the same proven value must reach a join
    // from every arm. No store or guest call can preserve that proof.
    #[test]
    fn checked_reads_require_one_definition_on_all_paths() {
        let reads = |src| {
            let (mut hir, _) = compile(src, true);
            crate::rules_phi::reuse_checked_reads(&mut hir);
            crate::check::check_hir(&hir).unwrap();
            hir.insts.iter().filter(|i| !i.dead && matches!(i.op, HirOp::GetById { .. })).count()
        };
        assert_eq!(reads("function f(o,a,b,c){
            return (o.type===a && o.stop) || (o.type===b && o.pass) || o.type===c
        }"), 3);
        assert_eq!(reads("function f(o,x){return o.a===x && o.a}"), 1);
        assert_eq!(reads("function f(o,x){return o.a===x && o.b}"), 2);
        assert_eq!(reads("function f(o,p){return o.a===p.a}"), 2);
        assert_eq!(reads("function f(o,g){const a=o.a; if(a) g(); return o.a}"), 2);
        assert_eq!(reads("function f(o,p){const a=o.a; if(a) p.a=1; return o.a}"), 2);
    }

    #[test]
    fn repeated_names_alone_do_not_earn_an_entry() {
        let admitted = |source| {
            let bytes = compile_source(source, &CompileOptions {
                is_script: true, ..Default::default()
            }).unwrap();
            let view = ibex_bc::verify_module_header(&bytes).unwrap();
            let cfg = CompileConfig {
                target: TargetArch::Aarch64, verify_always: true, ..Default::default()
            };
            match compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg) {
                Ok(_) => true,
                Err(crate::CompileError::Build(crate::build::BuildError::NotWorthCompiling)) => false,
                Err(e) => panic!("{e:?}"),
            }
        };
        let enabled = crate::rules_phi::read_reuse_enabled()
            && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
        assert_eq!(admitted("function f(o,a,b,c){
            if (o.kind===a && o.x || o.kind===b && o.y || o.kind===c) return true
        }"), enabled);
        assert!(!admitted("function f(o,p,q,a,b,c){
            if (o.kind===a && o.x || p.kind===b && p.y || q.kind===c) return true
        }"));
    }

    #[test]
    fn packed_call_keeps_the_destination_and_post_call_pc() {
        let (hir, code) = compile("function f(g,x){ return g(x,2,3,4,5,6,7,8) + x }", false);
        assert!(calls(&code, JitHelperId::CompactCallNoleaf));
        let mut found = false;
        for inst in hir.insts.iter().filter(|i| !i.dead) {
            if let HirOp::Call {
                bc_pc,
                post_pc,
                dst_bc_reg,
                ref args,
                deopt,
                ..
            } = inst.op
            {
                assert_eq!(hir.deopts[deopt as usize].bc_pc, bc_pc);
                let site = compact_site(bc_pc, post_pc, dst_bc_reg, args.len()).unwrap();
                assert_eq!(site as u32 + u32::from((site >> 32) as u8), post_pc);
                assert_eq!((site >> 40) as u8, dst_bc_reg);
                assert_eq!(site >> 48, 8);
                found = true;
            }
        }
        assert!(found);
        let (_, wide) = compile("function f(g,x){ return g(x,2,3,4,5,6,7,8,9) }", false);
        assert!(!calls(&wide, JitHelperId::CompactCallNoleaf));
    }

    #[test]
    fn code_unit_prediction_keeps_the_cache_probe_and_closure_call() {
        let source = "function read(s,i){return s.charCodeAt(i)}";
        let (hir, code) = compile(source, true);
        assert!(calls(&code, JitHelperId::CompactGetCallee));
        assert!(calls(&code, JitHelperId::TryCallNativeFast));
        assert!(calls(&code, JitHelperId::CompactCallNoleaf));
        assert!(hir.insts.iter().any(|i| !i.dead
            && matches!(i.op, HirOp::CallProp { atom, deopt, .. }
                if Some(atom) == hir.char_code_at_atom && hir.deopts[deopt as usize].bc_pc == i.bc_pc)));
        for (src, predict) in [
            (source, false),
            ("function read(s,i){return s.other(i)}", true),
        ] {
            let (_, code) = compile(src, predict);
            assert!(!calls(&code, JitHelperId::TryCallNativeFast));
        }
    }

    #[test]
    fn set_has_keeps_the_live_method_probe_and_original_call_pc() {
        let enabled = std::env::var("IBEX_AOT_SET_HAS").as_deref() == Ok("1");
        let src = "function read(s,k) {return s.has(k)}";
        let (hir, code) = compile(src, true);
        assert_eq!(hir.set_has_atom.is_some(), enabled);
        assert!(calls(&code, JitHelperId::CompactGetCallee));
        assert!(calls(&code, JitHelperId::CompactCallNoleaf));
        assert_eq!(calls(&code, JitHelperId::TryCallNativeFast), enabled);
        assert!(hir.insts.iter().any(|i| !i.dead
            && matches!(i.op, HirOp::CallProp { atom, deopt, bc_pc, .. }
                if (!enabled || hir.set_has_atom == Some(atom))
                    && hir.deopts[deopt as usize].bc_pc == bc_pc && bc_pc == i.bc_pc)));

        let (_, disabled) = compile(src, false);
        assert!(!calls(&disabled, JitHelperId::TryCallNativeFast));
        if !enabled {
            assert_eq!(code.bytes, disabled.bytes);
        }
        for src in [
            "function read(s,k) {return s.other(k)}",
            "function read(s,k) {return s.has(k,k)}",
        ] {
            assert_eq!(compile(src, true).1.bytes, compile(src, false).1.bytes);
        }
        let (hir, mixed) = compile(
            "function read(s,t,k) {return s.has(k) ? t.charCodeAt(k) : 0}",
            true,
        );
        assert!(hir.char_code_at_atom.is_some());
        assert_eq!(hir.set_has_atom.is_some(), enabled);
        assert_eq!(
            call_count(&mixed, JitHelperId::TryCallNativeFast),
            1 + usize::from(enabled)
        );
    }

    #[test]
    fn math_prediction_checks_the_loaded_callee_and_preserves_the_call_pc() {
        if std::env::var_os("IBEX_JIT_NO_ARM_LOG").is_some() {
            return;
        }
        let src = "function f(x) {return Math.log(x)}";
        let (_, split) = compile("function f(x){ return Math.log(x+1) }", true);
        assert!(calls(&split, JitHelperId::TryCallNativeFast));
        let (hir, code) = compile(src, true);
        assert!(calls(&code, JitHelperId::TryCallNativeFast));
        assert!(hir.insts.iter().any(|i| !i.dead
            && matches!(i.op,
            HirOp::GuardNativeFn{val,builtin_id,deopt} if
                builtin_id == ibex_vm::builtin_ids::BuiltinId::MathLog as u32 &&
                matches!(hir.inst(val).op, HirOp::GetById { .. }) &&
                hir.deopts[deopt as usize].bc_pc == i.bc_pc)));
        for (source, predict) in [(src, false), ("function f(o,x){return o.log(x)}", true)] {
            let (_, fallback) = compile(source, predict);
            assert!(!calls(&fallback, JitHelperId::TryCallNativeFast));
        }
    }
}
