//! Split x86-64 shared VM stub dispatchers, fused branch emission, and `ToTruthy`
//! (`arch/x86_64_stubs.rs`).
//!
//! Per-function copies of `unpack_sv`, `pack_sv`, `strict_eq`, `store_cell`, `get_by_id`,
//! `put_by_id`, `get_by_val`, and `put_by_val` have been moved to the VM-wide shared stub blob in
//! `arch/x86_64_vm_stubs.rs` (`VmState::jit_stubs`, `LLP 0030.001` §2.3)!

use super::Label;
use super::x86_64::{ALLOC_FP, ALLOC_GP, F_SCR0, F_SCR1, R_CAGE, R_VM, SCR0, SCR1, SCR2, X64Emitter};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::{CmpOp, HirOp, Terminator, ValId};
use crate::lir::Loc;
use ibex_vm::jit_rt::JitStubId;

impl<'a> X64Emitter<'a> {
    /// Emit an indirect call to a VM-wide shared runtime stub via `[R_VM + VM_OFF_JIT_STUBS]`
    /// using `scratch` (`Gpr::R11` or `Gpr::Rdi`, whichever is NOT an input register to `id`!).
    pub(super) fn emit_call_vm_stub(&mut self, id: JitStubId, scratch: Gpr) {
        let mut a = X64Asm::new(&mut self.buf);
        a.mov_rm64(scratch, R_VM, VM_OFF_JIT_STUBS as i32);
        a.mov_rm64(scratch, scratch, ((id as usize) * 8) as i32);
        a.call_r(scratch);
    }

    /// Call VM-wide `JitStubId::UnpackSv`: Input `SCR0` = `sv (u32)`; Output `SCR0` = `Value (u64)`.
    pub(super) fn emit_unpack_sv_scr0(&mut self) {
        self.emit_call_vm_stub(JitStubId::UnpackSv, SCR1);
    }

    /// Call VM-wide `JitStubId::PackSv`: Input `SCR0` = `Value (u64)` (preserves `SCR2`).
    /// Output `SCR1 = 1` & `SCR0 = SmallValue`, or `SCR1 = 0` on miss.
    pub(super) fn emit_pack_sv_scr0(&mut self) {
        self.emit_call_vm_stub(JitStubId::PackSv, SCR1);
    }

    /// Emit remaining per-function subroutines (`direct_call_stub`, which uses function-specific
    /// `call_live_{gp,fp}_mask` and `uses_ta_cache`).
    pub(super) fn emit_shared_farcode_stubs(&mut self) {
        #[cfg(feature = "jit")]
        if let Some(lbl_dc) = self.direct_call_stub {
            self.emit_direct_call_shared_stub(lbl_dc);
        }
    }

    pub(super) fn is_val_only_used_in_term_else(&self, val: ValId, bi: usize) -> bool {
        let vi = val.0 as usize;
        if self.val_inst_deopt_uses[vi] != 0 || self.val_term_uses[vi] == 0 {
            return false;
        }
        if let Terminator::Branch { cond, then_args, else_args, .. } = &self.hir.blocks[bi].term {
            let local_else = else_args.iter().filter(|&&v| v == val).count() as u32;
            let local_other = u32::from(*cond == val)
                + then_args.iter().filter(|&&v| v == val).count() as u32;
            return local_other == 0 && local_else == self.val_term_uses[vi];
        }
        false
    }

    pub(super) fn is_val_only_used_in_term(&self, val: ValId, bi: usize) -> bool {
        let vi = val.0 as usize;
        if self.val_inst_deopt_uses[vi] != 0 || self.val_term_uses[vi] != 1 {
            return false;
        }
        matches!(
            &self.hir.blocks[bi].term,
            Terminator::Branch { cond, then_args, else_args, .. }
                if *cond == val && !then_args.contains(&val) && !else_args.contains(&val)
        )
    }

    pub(super) fn emit_fused_branch_to_else(&mut self, cmp_val: ValId, lbl_else: Label) {
        match self.hir.inst(cmp_val).op.clone() {
            HirOp::F64Cmp { op, a: va, b: vb } => {
                let (ax, bx) = match (
                    self.lir.val_loc[va.0 as usize],
                    self.lir.val_loc[vb.0 as usize],
                ) {
                    (Loc::FpReg(ra), Loc::FpReg(rb)) => {
                        (ALLOC_FP[ra as usize], ALLOC_FP[rb as usize])
                    }
                    _ => {
                        self.load_fp(F_SCR0, va);
                        self.load_fp(F_SCR1, vb);
                        (F_SCR0, F_SCR1)
                    }
                };
                let mut a = X64Asm::new(&mut self.buf);
                match op {
                    CmpOp::Lt => {
                        a.ucomisd(bx, ax);
                        a.jcc(Cc::Be, lbl_else);
                    }
                    CmpOp::Le => {
                        a.ucomisd(bx, ax);
                        a.jcc(Cc::B, lbl_else);
                    }
                    CmpOp::Gt => {
                        a.ucomisd(ax, bx);
                        a.jcc(Cc::Be, lbl_else);
                    }
                    CmpOp::Ge => {
                        a.ucomisd(ax, bx);
                        a.jcc(Cc::B, lbl_else);
                    }
                    CmpOp::Eq => {
                        a.ucomisd(ax, bx);
                        a.jcc(Cc::P, lbl_else);
                        a.jcc(Cc::Ne, lbl_else);
                    }
                    CmpOp::Neq => {
                        let lbl_then = a.buf.new_label();
                        a.ucomisd(ax, bx);
                        a.jcc(Cc::P, lbl_then);
                        a.jcc(Cc::E, lbl_else);
                        a.buf.bind(lbl_then);
                    }
                }
            }
            HirOp::I32Cmp { op, a: va, b: vb } => {
                let (ag, bg) = match (
                    self.lir.val_loc[va.0 as usize],
                    self.lir.val_loc[vb.0 as usize],
                ) {
                    (Loc::GpReg(ra), Loc::GpReg(rb)) => {
                        (ALLOC_GP[ra as usize], ALLOC_GP[rb as usize])
                    }
                    _ => {
                        self.load_gp(SCR0, va);
                        self.load_gp(SCR1, vb);
                        (SCR0, SCR1)
                    }
                };
                let false_cc = match op {
                    CmpOp::Lt => Cc::Ge,
                    CmpOp::Le => Cc::G,
                    CmpOp::Gt => Cc::Le,
                    CmpOp::Ge => Cc::L,
                    CmpOp::Eq => Cc::Ne,
                    CmpOp::Neq => Cc::E,
                };
                let mut a = X64Asm::new(&mut self.buf);
                a.cmp32_rr(ag, bg);
                a.jcc(false_cc, lbl_else);
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn emit_to_truthy(&mut self, dst: ValId, val: ValId) {
        self.load_gp(SCR0, val);
        let lbl_true = self.buf.new_label();
        let lbl_false = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let lbl_check_num = self.buf.new_label();
        let lbl_check_str = self.buf.new_label();
        let mut a = X64Asm::new(&mut self.buf);
        a.mov_ri64(SCR1, VAL_ETAG_TRUE);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::E, lbl_true);
        a.mov_ri64(SCR1, VAL_ETAG_FALSE);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::E, lbl_false);
        a.mov_ri64(SCR1, VAL_ETAG_UNDEFINED);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::E, lbl_false);
        a.mov_ri64(SCR1, VAL_ETAG_NULL);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::E, lbl_false);
        a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::B, lbl_check_num);
        a.mov_rr(SCR2, SCR0);
        a.mov_ri64(SCR1, VAL_PTAG_MASK);
        a.and_rr(SCR2, SCR1);
        a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
        a.cmp_rr(SCR2, SCR1);
        a.jcc(Cc::E, lbl_true);
        a.mov_ri64(SCR1, VAL_PTAG_STRING);
        a.cmp_rr(SCR2, SCR1);
        a.jcc(Cc::E, lbl_check_str);
        a.mov_ri64(SCR1, VAL_PTAG_BIGINT);
        a.cmp_rr(SCR2, SCR1);
        a.jcc(Cc::Ne, lbl_true);
        a.mov32_rr(SCR0, SCR0);
        a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 4);
        a.test32_rr(SCR0, SCR0);
        a.jcc(Cc::Ne, lbl_true);
        a.jmp(lbl_false);

        a.buf.bind(lbl_check_str);
        a.mov32_rr(SCR0, SCR0);
        a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 4);
        a.test32_rr(SCR0, SCR0);
        a.jcc(Cc::Ne, lbl_true);
        a.jmp(lbl_false);

        a.buf.bind(lbl_check_num);
        a.movq_xmm_gpr(F_SCR0, SCR0);
        a.xor32_rr(SCR1, SCR1);
        a.movq_xmm_gpr(F_SCR1, SCR1);
        a.ucomisd(F_SCR0, F_SCR1);
        a.jcc(Cc::P, lbl_false);
        a.jcc(Cc::E, lbl_false);

        a.buf.bind(lbl_true);
        a.mov_ri32(SCR0, 1);
        a.jmp(lbl_done);
        a.buf.bind(lbl_false);
        a.xor32_rr(SCR0, SCR0);
        a.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }
}
