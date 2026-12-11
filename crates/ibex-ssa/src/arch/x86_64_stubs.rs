//! Split x86-64 shared VM stub dispatchers, fused branch emission, and `ToTruthy`
//! (`arch/x86_64_stubs.rs`).
//!
//! Per-function copies of `unpack_sv`, `pack_sv`, `strict_eq`, `store_cell`, `get_by_id`,
//! `put_by_id`, `get_by_val`, and `put_by_val` have been moved to the VM-wide shared stub blob in
//! `arch/x86_64_vm_stubs.rs` (`VmState::jit_stubs`, `LLP 0030.001` §2.3)!

use super::{CodeBuf, Label, Section};
use super::x86_64::{
    ALLOC_FP, ALLOC_GP, F_SCR0, F_SCR1, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_VM, SCR0, SCR1,
    SCR2, SCR3, X64Emitter,
};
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

    /// Materialize any SSA `ValId` (tagged, unboxed f64, unboxed i32, unboxed bool) into `SCR0` as a NaN-boxed `Value`.
    pub(super) fn materialize_val_to_scr0(&mut self, v: ValId) {
        use crate::hir::Repr;
        let ty = self.hir.val_ty(v);
        match ty.repr {
            Repr::Tagged => self.load_gp(SCR0, v),
            Repr::F64 => {
                self.load_fp(F_SCR0, v);
                let mut a = X64Asm::new(&mut self.buf);
                a.movq_gpr_xmm(SCR0, F_SCR0);
                a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
                a.cmp_rr(SCR0, SCR1);
                let ok = a.buf.new_label();
                a.jcc(Cc::B, ok);
                a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
                a.buf.bind(ok);
            }
            Repr::I32 => {
                self.load_gp(SCR0, v);
                let mut a = X64Asm::new(&mut self.buf);
                a.cvtsi2sd_r32(F_SCR0, SCR0);
                a.movq_gpr_xmm(SCR0, F_SCR0);
            }
            Repr::Bool => {
                self.load_gp(SCR0, v);
                let mut a = X64Asm::new(&mut self.buf);
                a.and32_ri(SCR0, 1);
                a.mov_ri64(SCR1, VAL_ETAG_FALSE);
                a.or_rr(SCR0, SCR1);
            }
            Repr::RawPtr | Repr::Void => {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            }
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

fn align16(buf: &mut CodeBuf) {
    while (buf.cur_buf().len() & 15) != 0 {
        buf.emit_u8(0x90);
    }
}

/// `JitStubId::GetByVal`: Inputs `SCR0 = obj`, `SCR1 = key`. Outputs `SCR0 = val`, `SCR1 = 1` on hit; `SCR1 = 0` on miss.
pub(super) fn emit_vm_get_by_val(buf: &mut CodeBuf, lbl: Label, unpack_lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let mut a = X64Asm::new(buf);
    let lbl_miss = a.buf.new_label();
    let lbl_hit = a.buf.new_label();
    let lbl_str_obj = a.buf.new_label();
    a.mov_rr(SCR2, SCR0);
    a.mov_ri64(SCR3, VAL_PTAG_MASK);
    a.and_rr(SCR2, SCR3);
    a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
    a.cmp_rr(SCR2, SCR3);
    a.jcc(Cc::Ne, lbl_str_obj);
    let lbl_str_key = a.buf.new_label();
    a.mov_ri64(SCR3, 0x41E0_0000_0000_0000u64);
    a.cmp_rr(SCR1, SCR3);
    a.jcc(Cc::Ae, lbl_str_key);
    a.movq_xmm_gpr(F_SCR0, SCR1);
    a.cvttsd2si_r64(SCR3, F_SCR0);
    a.cvtsi2sd_r32(F_SCR1, SCR3);
    a.ucomisd(F_SCR0, F_SCR1);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR2, SCR0);
    let lbl_ta_cache_miss = a.buf.new_label();
    let lbl_ta_load = a.buf.new_label();
    a.mov32_rr(SCR1, SCR2);
    a.shr32_imm(SCR1, 5);
    a.and32_ri(SCR1, 3);
    a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
    a.shl32_imm(SCR1, 3);
    a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
    a.mov_rm32(SCR0, Gpr::Rdi, 0);
    a.cmp32_rr(SCR0, SCR2);
    a.jcc(Cc::Ne, lbl_ta_cache_miss);
    a.mov_rm32(SCR0, Gpr::Rdi, 8);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm64(SCR2, Gpr::Rdi, 16);
    a.mov_rm32(Gpr::Rdi, Gpr::Rdi, 4);
    a.jmp(lbl_ta_load);

    a.buf.bind(lbl_ta_cache_miss);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4);
    a.cmp32_rr(SCR3, Gpr::Rdi);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
    a.mov32_rr(SCR0, Gpr::Rdi);
    a.and32_ri(SCR0, 0xFF);
    let lbl_ta = a.buf.new_label();
    a.cmp32_ri(SCR0, CELL_ARRAY as i32);
    a.jcc(Cc::Ne, lbl_ta);
    a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32);
    a.test32_rr(SCR2, SCR2);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, DA_OFF_LEN as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.shr32_imm(Gpr::Rdi, 16);
    let lbl_sv_arr = a.buf.new_label();
    a.test32_rr(Gpr::Rdi, Gpr::Rdi);
    a.jcc(Cc::Ne, lbl_sv_arr);
    a.mov32_rr(SCR3, SCR3);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, DA_OFF_DATA as i32);
    a.mov_rm64_sib(SCR0, SCR2, SCR3, 8, 0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_sv_arr);
    a.mov32_rr(SCR3, SCR3);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
    a.jcc(Cc::E, lbl_miss);
    a.mov32_rr(SCR1, SCR0);
    a.and32_ri(SCR1, SV_TAG_MASK);
    let lbl_not_smi = a.buf.new_label();
    a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
    a.jcc(Cc::Ne, lbl_not_smi);
    a.sar32_imm(SCR0, 3);
    a.cvtsi2sd_r32(F_SCR0, SCR0);
    a.movq_gpr_xmm(SCR0, F_SCR0);
    a.jmp(lbl_hit);
    a.buf.bind(lbl_not_smi);
    let lbl_not_s = a.buf.new_label();
    a.cmp32_ri(SCR1, SV_TAG_STRING as i32);
    a.jcc(Cc::Ne, lbl_not_s);
    a.and32_ri(SCR0, !7u32);
    a.mov_ri64(SCR1, VAL_PTAG_STRING);
    a.or_rr(SCR0, SCR1);
    a.jmp(lbl_hit);
    a.buf.bind(lbl_not_s);
    a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.and32_ri(SCR0, !7u32);
    a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
    a.or_rr(SCR0, SCR1);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta);
    a.cmp32_ri(SCR0, CELL_TYPED_ARRAY as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
    a.shr32_imm(Gpr::Rdi, 16);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
    a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR1, SCR3);
    a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
    a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
    a.cmp32_rr(SCR1, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.shl32_imm(SCR1, 4);
    a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_EPT_ENTRIES as i32);
    a.add_rr(Gpr::Rdi, SCR1);
    a.shr32_imm(SCR3, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
    a.test32_rr(SCR3, SCR3);
    a.jcc(Cc::E, lbl_miss);
    a.shl32_imm(SCR3, 16);
    a.mov_ri32(SCR0, ibex_heap::ept_core::EPT_KIND_BUFFER as i32);
    a.or32_rr(SCR3, SCR0);
    a.mov_rm32(SCR0, Gpr::Rdi, 12);
    a.and32_ri(SCR0, 0x00FF_00FF);
    a.cmp32_rr(SCR0, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
    a.add_rr(SCR0, SCR3);
    a.mov_rm32(SCR1, Gpr::Rdi, 8);
    a.cmp_rr(SCR1, SCR0);
    a.jcc(Cc::B, lbl_miss);
    a.mov_rm64(SCR1, Gpr::Rdi, 0);
    a.add_rr(SCR1, SCR3);
    a.mov32_rr(SCR0, SCR2);
    a.shr32_imm(SCR0, 5);
    a.and32_ri(SCR0, 3);
    a.lea_sib(SCR0, SCR0, SCR0, 2, 0);
    a.shl32_imm(SCR0, 3);
    a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR0, 1, OFF_TA_CACHE_0 - 72);
    a.mov_mr32(Gpr::Rdi, 0, SCR2);
    a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.mov_mr32(Gpr::Rdi, 4, SCR0);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
    a.mov_mr32(Gpr::Rdi, 8, SCR0);
    a.mov_mr64(Gpr::Rdi, 16, SCR1);
    a.mov_rr(SCR2, SCR1);
    a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
    a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.buf.bind(lbl_ta_load);
    let lbl_ta_i32 = a.buf.new_label();
    let lbl_ta_u32 = a.buf.new_label();
    let lbl_ta_u8 = a.buf.new_label();
    a.cmp32_ri(Gpr::Rdi, 8);
    a.jcc(Cc::Ne, lbl_ta_i32);
    a.mov_rm64_sib(SCR0, SCR2, SCR3, 8, 0);
    a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
    a.cmp_rr(SCR0, SCR1);
    a.jcc(Cc::B, lbl_hit);
    a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta_i32);
    a.cmp32_ri(Gpr::Rdi, 5);
    a.jcc(Cc::Ne, lbl_ta_u32);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.cvtsi2sd_r32(F_SCR0, SCR0);
    a.movq_gpr_xmm(SCR0, F_SCR0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta_u32);
    a.cmp32_ri(Gpr::Rdi, 6);
    a.jcc(Cc::Ne, lbl_ta_u8);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.cvtsi2sd_r64(F_SCR0, SCR0);
    a.movq_gpr_xmm(SCR0, F_SCR0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta_u8);
    a.cmp32_ri(Gpr::Rdi, 0);
    a.jcc(Cc::Ne, lbl_miss);
    a.movzx_rm8_sib(SCR0, SCR2, SCR3, 1, 0);
    a.cvtsi2sd_r32(F_SCR0, SCR0);
    a.movq_gpr_xmm(SCR0, F_SCR0);
    a.buf.bind(lbl_hit);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_str_obj);
    a.mov_ri64(SCR3, VAL_PTAG_STRING);
    a.cmp_rr(SCR2, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_ri64(SCR3, 0x41E0_0000_0000_0000u64);
    a.cmp_rr(SCR1, SCR3);
    a.jcc(Cc::Ae, lbl_miss);
    a.movq_xmm_gpr(F_SCR0, SCR1);
    a.cvttsd2si_r64(SCR3, F_SCR0);
    a.cvtsi2sd_r32(F_SCR1, SCR3);
    a.ucomisd(F_SCR0, F_SCR1);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR2, SCR0);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 0);
    a.and32_ri(SCR0, 0xFF | C_FLAG_TWO_BYTE);
    let lbl_str_slice = a.buf.new_label();
    a.cmp32_ri(SCR0, CELL_STRING_INLINE as i32);
    a.jcc(Cc::Ne, lbl_str_slice);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
    let lbl_str_byte = a.buf.new_label();
    a.buf.bind(lbl_str_byte);
    a.movzx_rm8_sib(SCR0, SCR2, SCR3, 1, 0);
    a.cmp32_ri(SCR0, 128);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm64(SCR2, R_VM, VM_OFF_ASCII_CHARS as i32);
    a.mov_rm32_sib(SCR0, SCR2, SCR0, 4, 0);
    a.test32_rr(SCR0, SCR0);
    a.jcc(Cc::E, lbl_miss);
    a.mov_ri64(SCR1, VAL_PTAG_STRING);
    a.or_rr(SCR0, SCR1);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_str_slice);
    a.cmp32_ri(SCR0, CELL_STRING_SLICE as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, STR_SLICE_OFF_BYTE_OFF as i32);
    a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, STR_SLICE_OFF_PARENT as i32);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 0);
    a.and32_ri(SCR0, 0xFF | C_FLAG_TWO_BYTE);
    a.cmp32_ri(SCR0, CELL_STRING_INLINE as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.add32_rr(SCR3, Gpr::Rdi);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
    a.jmp(lbl_str_byte);

    a.buf.bind(lbl_str_key);
    a.mov_rr(SCR2, SCR1);
    a.mov_ri64(SCR3, VAL_PTAG_MASK);
    a.and_rr(SCR2, SCR3);
    a.mov_ri64(SCR3, VAL_PTAG_STRING);
    a.cmp_rr(SCR2, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR2, SCR0);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
    a.mov32_rr(SCR3, Gpr::Rdi);
    a.and32_ri(SCR3, 0xFF);
    a.cmp32_ri(SCR3, CELL_OBJECT as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR1, SCR1);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR1, 1, 0);
    a.test32_ri(SCR3, C_FLAG_TWO_BYTE);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR1, 1, 8);
    a.test32_rr(SCR3, SCR3);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
    a.imul32_rri(SCR3, SCR3, 40503);
    a.imul32_rri(Gpr::Rdi, SCR0, 2654435761);
    a.xor32_rr(SCR3, Gpr::Rdi);
    a.and32_ri(SCR3, 4094);
    a.shl32_imm(SCR3, 4);
    a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_BY_VAL_GET as i32);
    a.add_rr(Gpr::Rdi, SCR3);
    let lbl_bv_hit = a.buf.new_label();
    let lbl_bv_way1 = a.buf.new_label();
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ne, lbl_bv_way1);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_KEY_STR as i32);
    a.cmp32_rr(SCR3, SCR1);
    a.jcc(Cc::E, lbl_bv_hit);
    a.buf.bind(lbl_bv_way1);
    a.add_ri32(Gpr::Rdi, SIZE_BY_VAL_ENTRY as i32);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_KEY_STR as i32);
    a.cmp32_rr(SCR3, SCR1);
    a.jcc(Cc::Ne, lbl_miss);

    a.buf.bind(lbl_bv_hit);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SLOT_KIND as i32);
    a.mov32_rr(SCR0, SCR3);
    a.shr32_imm(SCR0, 24);
    a.cmp32_ri(SCR0, C_PIC_OWN_INLINE as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.and32_ri(SCR3, 0x00FF_FFFF);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 0);
    a.shr32_imm(SCR0, 16);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
    a.jcc(Cc::E, lbl_miss);
    a.call_rel(unpack_lbl);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.ret();
}

/// `JitStubId::PutByVal`: Inputs `SCR0 = obj`, `SCR1 = key`, `SCR3 = val`. Output `SCR1 = 1` on hit, `0` on miss.
pub(super) fn emit_vm_put_by_val(buf: &mut CodeBuf, lbl: Label, pack_lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let mut a = X64Asm::new(buf);
    let lbl_miss = a.buf.new_label();
    let lbl_hit = a.buf.new_label();
    let lbl_str_key = a.buf.new_label();
    a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR3);
    a.mov_rr(SCR2, SCR0);
    a.mov_ri64(SCR3, VAL_PTAG_MASK);
    a.and_rr(SCR2, SCR3);
    a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
    a.cmp_rr(SCR2, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_ri64(SCR3, 0x41E0_0000_0000_0000u64);
    a.cmp_rr(SCR1, SCR3);
    a.jcc(Cc::Ae, lbl_str_key);
    a.mov_rm64(SCR3, Gpr::Rbp, OFF_TMP_OUT);
    a.mov_ri64(SCR2, VAL_FIRST_TAG_BITS);
    a.cmp_rr(SCR3, SCR2);
    a.jcc(Cc::Ae, lbl_miss);
    a.movq_xmm_gpr(F_SCR0, SCR1);
    a.cvttsd2si_r64(SCR3, F_SCR0);
    a.cvtsi2sd_r32(F_SCR1, SCR3);
    a.ucomisd(F_SCR0, F_SCR1);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR2, SCR0);
    let lbl_put_ta_miss = a.buf.new_label();
    let lbl_ta_store = a.buf.new_label();
    a.mov32_rr(SCR1, SCR2);
    a.shr32_imm(SCR1, 5);
    a.and32_ri(SCR1, 3);
    a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
    a.shl32_imm(SCR1, 3);
    a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
    a.mov_rm32(SCR0, Gpr::Rdi, 0);
    a.cmp32_rr(SCR0, SCR2);
    a.jcc(Cc::Ne, lbl_put_ta_miss);
    a.mov_rm32(SCR0, Gpr::Rdi, 8);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm64(SCR2, Gpr::Rdi, 16);
    a.mov_rm32(Gpr::Rdi, Gpr::Rdi, 4);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.jmp(lbl_ta_store);

    a.buf.bind(lbl_put_ta_miss);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4);
    a.cmp32_rr(SCR3, Gpr::Rdi);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
    a.mov32_rr(SCR0, Gpr::Rdi);
    a.and32_ri(SCR0, 0xFF);
    let lbl_ta = a.buf.new_label();
    a.cmp32_ri(SCR0, CELL_ARRAY as i32);
    a.jcc(Cc::Ne, lbl_ta);
    a.test32_ri(Gpr::Rdi, C_FLAG_FROZEN | C_FLAG_ARRAY_HAS_INDEX_PROPS);
    a.jcc(Cc::Ne, lbl_miss);
    a.shr32_imm(Gpr::Rdi, 16);
    a.test32_rr(Gpr::Rdi, Gpr::Rdi);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32);
    a.test32_rr(SCR2, SCR2);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, DA_OFF_LEN as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov32_rr(SCR3, SCR3);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, DA_OFF_DATA as i32);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.lea_sib(SCR2, SCR2, SCR3, 8, 0);
    a.mov_mr64(SCR2, 0, SCR0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta);
    a.cmp32_ri(SCR0, CELL_TYPED_ARRAY as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
    a.shr32_imm(Gpr::Rdi, 16);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
    a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR1, SCR3);
    a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
    a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
    a.cmp32_rr(SCR1, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.shl32_imm(SCR1, 4);
    a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_EPT_ENTRIES as i32);
    a.add_rr(Gpr::Rdi, SCR1);
    a.shr32_imm(SCR3, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
    a.test32_rr(SCR3, SCR3);
    a.jcc(Cc::E, lbl_miss);
    a.shl32_imm(SCR3, 16);
    a.mov_ri32(SCR0, ibex_heap::ept_core::EPT_KIND_BUFFER as i32);
    a.or32_rr(SCR3, SCR0);
    a.mov_rm32(SCR0, Gpr::Rdi, 12);
    a.and32_ri(SCR0, 0x00FF_00FF);
    a.cmp32_rr(SCR0, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
    a.add_rr(SCR0, SCR3);
    a.mov_rm32(SCR1, Gpr::Rdi, 8);
    a.cmp_rr(SCR1, SCR0);
    a.jcc(Cc::B, lbl_miss);
    a.mov_rm64(SCR1, Gpr::Rdi, 0);
    a.add_rr(SCR1, SCR3);
    a.mov32_rr(SCR0, SCR2);
    a.shr32_imm(SCR0, 5);
    a.and32_ri(SCR0, 3);
    a.lea_sib(SCR0, SCR0, SCR0, 2, 0);
    a.shl32_imm(SCR0, 3);
    a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR0, 1, OFF_TA_CACHE_0 - 72);
    a.mov_mr32(Gpr::Rdi, 0, SCR2);
    a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.mov_mr32(Gpr::Rdi, 4, SCR0);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
    a.mov_mr32(Gpr::Rdi, 8, SCR0);
    a.mov_mr64(Gpr::Rdi, 16, SCR1);
    a.mov_rr(SCR2, SCR1);
    a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
    a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.buf.bind(lbl_ta_store);
    let lbl_ta_w32 = a.buf.new_label();
    a.cmp32_ri(Gpr::Rdi, 8);
    a.jcc(Cc::Ne, lbl_ta_w32);
    a.lea_sib(SCR2, SCR2, SCR3, 8, 0);
    a.mov_mr64(SCR2, 0, SCR0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta_w32);
    let lbl_ta_w32_go = a.buf.new_label();
    let lbl_ta_w8 = a.buf.new_label();
    a.cmp32_ri(Gpr::Rdi, 5);
    a.jcc(Cc::E, lbl_ta_w32_go);
    a.cmp32_ri(Gpr::Rdi, 6);
    a.jcc(Cc::Ne, lbl_ta_w8);
    a.buf.bind(lbl_ta_w32_go);
    a.movq_xmm_gpr(F_SCR0, SCR0);
    a.cvttsd2si_r64(SCR0, F_SCR0);
    a.mov_ri64(SCR1, i64::MIN as u64);
    a.cmp_rr(SCR0, SCR1);
    a.jcc(Cc::E, lbl_miss);
    a.mov_mr32_sib(SCR2, SCR3, 4, 0, SCR0);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_ta_w8);
    a.cmp32_ri(Gpr::Rdi, 0);
    a.jcc(Cc::Ne, lbl_miss);
    a.movq_xmm_gpr(F_SCR0, SCR0);
    a.cvttsd2si_r64(SCR0, F_SCR0);
    a.mov_ri64(SCR1, i64::MIN as u64);
    a.cmp_rr(SCR0, SCR1);
    a.jcc(Cc::E, lbl_miss);
    a.buf.emit_bytes(&[0x88, 0x04, 0x32]);
    a.buf.bind(lbl_hit);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_str_key);
    a.mov_rr(SCR2, SCR1);
    a.mov_ri64(SCR3, VAL_PTAG_MASK);
    a.and_rr(SCR2, SCR3);
    a.mov_ri64(SCR3, VAL_PTAG_STRING);
    a.cmp_rr(SCR2, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR2, SCR0);
    a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
    a.mov32_rr(SCR3, Gpr::Rdi);
    a.and32_ri(SCR3, 0xFF | C_FLAG_FROZEN);
    a.cmp32_ri(SCR3, CELL_OBJECT as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR1, SCR1);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR1, 1, 0);
    a.test32_ri(SCR3, C_FLAG_TWO_BYTE);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32_sib(SCR3, R_CAGE, SCR1, 1, 8);
    a.test32_rr(SCR3, SCR3);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
    a.imul32_rri(SCR3, SCR3, 40503);
    a.imul32_rri(Gpr::Rdi, SCR0, 2654435761);
    a.xor32_rr(SCR3, Gpr::Rdi);
    a.and32_ri(SCR3, 4094);
    a.shl32_imm(SCR3, 4);
    a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_BY_VAL_PUT as i32);
    a.add_rr(Gpr::Rdi, SCR3);
    let lbl_bp_hit = a.buf.new_label();
    let lbl_bp_way1 = a.buf.new_label();
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ne, lbl_bp_way1);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_KEY_STR as i32);
    a.cmp32_rr(SCR3, SCR1);
    a.jcc(Cc::E, lbl_bp_hit);
    a.buf.bind(lbl_bp_way1);
    a.add_ri32(Gpr::Rdi, SIZE_BY_VAL_ENTRY as i32);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_KEY_STR as i32);
    a.cmp32_rr(SCR3, SCR1);
    a.jcc(Cc::Ne, lbl_miss);

    a.buf.bind(lbl_bp_hit);
    a.mov32_rr(SCR0, SCR2);
    a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
    a.sub32_rr(SCR0, SCR3);
    a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
    a.cmp32_rr(SCR0, SCR3);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_rm32(SCR3, Gpr::Rdi, BV_OFF_SLOT_KIND as i32);
    a.mov32_rr(SCR0, SCR3);
    a.shr32_imm(SCR0, 24);
    let lbl_bp_ok_kind = a.buf.new_label();
    a.cmp32_ri(SCR0, C_PIC_OWN_INLINE as i32);
    a.jcc(Cc::E, lbl_bp_ok_kind);
    a.cmp32_ri(SCR0, C_PIC_ADD_INLINE as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.buf.bind(lbl_bp_ok_kind);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);
    a.and32_ri(SCR3, 0x007F_FFFF);
    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 0);
    a.shr32_imm(SCR0, 16);
    a.cmp32_rr(SCR3, SCR0);
    a.jcc(Cc::Ae, lbl_miss);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR3);
    a.mov_rm32(SCR0, Gpr::Rdi, BV_OFF_NEW_SHAPE_ID as i32);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.call_rel(pack_lbl);
    a.test32_rr(SCR1, SCR1);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.lea_sib(Gpr::Rdi, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
    a.mov_mr32_sib(Gpr::Rdi, SCR3, 4, 0, SCR0);
    a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);
    a.cmp32_ri(SCR0, C_PIC_ADD_INLINE as i32);
    a.jcc(Cc::Ne, lbl_hit);
    a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 24);
    a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR3);
    a.jmp(lbl_hit);

    a.buf.bind(lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.ret();
}
