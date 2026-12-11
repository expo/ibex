//! Split x86-64 object-overflow & DataView inline codegen (`arch/x86_64_dv.rs`),
//! keeping `x86_64.rs`, `x86_64_mem.rs`, and `x86_64_alloc.rs` cleanly under the 1,500-line cap.

use super::Section;
use super::x86_64::{
    F_SCR0, OFF_FM_PTR, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0, SCR1, SCR2, SCR3,
    X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::ValId;
use crate::lir::Loc;
use ibex_vm::jit_rt::JitHelperId;

/// DataView inline operation width/direction (big-endian default when `littleEndian` omitted).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(super) enum DvOp {
    GetU8,
    GetU16Be,
    GetF64Be,
    SetU8,
    SetU16Be,
}

impl DvOp {
    #[inline]
    fn byte_width(self) -> i32 {
        match self {
            Self::GetU8 | Self::SetU8 => 1,
            Self::GetU16Be | Self::SetU16Be => 2,
            Self::GetF64Be => 8,
        }
    }
    #[inline]
    fn is_store(self) -> bool {
        matches!(self, Self::SetU8 | Self::SetU16Be)
    }
}

impl<'a> X64Emitter<'a> {
    /// Inline overflow-slot load (`obj->overflow->data[ov_slot]`) with inline SMI fast unpack!
    pub(super) fn emit_load_obj_overflow_slot(
        &mut self,
        dst: ValId,
        obj: ValId,
        ov_slot: u16,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_not_smi = self.buf.new_label();
        let lbl_unpacked = self.buf.new_label();
        self.load_gp(SCR0, obj);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR0, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_OVERFLOW as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, SVA_OFF_LEN as i32);
            a.cmp32_ri(SCR1, (ov_slot as i32) + 1);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(
                SCR0,
                R_CAGE,
                SCR0,
                1,
                (SVA_OFF_DATA + (ov_slot as usize) * 4) as i32,
            );
            // Inline SMI fast unpack (hits 95%+ of numeric overflow slots like `Decoder.pos` / `headByte`!).
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, lbl_not_smi);
            a.sar32_imm(SCR0, 3);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_unpacked);
            a.buf.bind(lbl_not_smi);
        }
        self.emit_unpack_sv_scr0();
        self.buf.bind(lbl_unpacked);
        self.store_gp(dst, SCR0);
    }

    /// Inline overflow-slot store (`obj->overflow->data[ov_slot] = val`) with non-pointer WB skip!
    /// Never changes `obj->shape_id`; writes directly to `ov_off` and runs generational WB on `ov_off`
    /// only when storing a nursery heap pointer into an old-gen `SmallValueArrayCell`.
    pub(super) fn emit_store_obj_overflow_slot(
        &mut self,
        obj: ValId,
        ov_slot: u16,
        val: ValId,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_wb = self.buf.new_label();
        let lbl_wb_done = self.buf.new_label();
        self.load_gp(SCR2, obj);
        self.load_gp(SCR0, val);
        {
            // Verify `!FLAG_FROZEN`, `ov_off != 0`, and `ov_slot < ov->len` BEFORE packing (so pack
            // never allocates if object is frozen or overflow array is short!).
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR2);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.test32_ri(SCR1, C_FLAG_FROZEN);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_OVERFLOW as i32); // SCR2 = ov_off
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, SVA_OFF_LEN as i32);
            a.cmp32_ri(SCR1, (ov_slot as i32) + 1);
            a.jcc(Cc::B, dlbl);
        }
        // `pack_sv_stub` preserves `SCR2` (`ov_off`)!
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, dlbl);
            a.mov_mr32_sib(
                R_CAGE,
                SCR2,
                1,
                (SVA_OFF_DATA + (ov_slot as usize) * 4) as i32,
                SCR0,
            );
            // Skip write barrier completely for non-pointer SmallValues (SMI / immediate / symbol)!
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::E, lbl_wb_done);
            a.cmp32_ri(SCR1, SV_TAG_IMMEDIATE as i32);
            a.jcc(Cc::E, lbl_wb_done);
            a.cmp32_ri(SCR1, SV_TAG_SYM_OR_CAP as i32);
            a.jcc(Cc::E, lbl_wb_done);
            // Generational write barrier on `ov_off` (`SCR2`)!
            a.mov32_rr(SCR1, SCR2);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::B, lbl_wb_done);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, !7u32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_wb_done);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.test32_ri(SCR1, 1u32 << 14); // FLAG_REMEMBERED
            a.jcc(Cc::Ne, lbl_wb_done);
            a.jmp(lbl_wb);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_wb);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov32_rr(Gpr::Rsi, SCR2);
        }
        self.emit_call_helper(JitHelperId::SlowWriteBarrier);
        self.emit_restore_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).jmp(lbl_wb_done);
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_wb_done);
    }

    /// Ultra-fast inline `DataView` load/store (`getUint8`, `getUint16` BE, `getFloat64` BE,
    /// `setUint8`, `setUint16` BE)!
    /// Reuses the per-frame 4-entry `OFF_TA_CACHE_0` cache (`key = dv_off`, `kind = 99`,
    /// `len = vlen`, `data_ptr = ab_dp + voff`) with zero GC, zero C FFI, and zero boxing!
    pub(super) fn emit_dataview_op(
        &mut self,
        op: DvOp,
        dst: Option<ValId>,
        dv: ValId,
        idx: ValId,
        val: Option<ValId>,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_miss = self.buf.new_label();
        let lbl_do_op = self.buf.new_label();
        let width = op.byte_width();
        if let Some(vv) = val {
            self.load_gp(SCR0, vv);
            X64Asm::new(&mut self.buf).mov_mr32(Gpr::Rbp, OFF_TMP_OUT, SCR0);
        }
        self.load_gp(SCR0, dv);
        self.load_gp(SCR3, idx);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // 1. Check `dv` is `PTAG_OBJECT`
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0); // dv_off
            a.mov32_rr(SCR3, SCR3); // zero-extend u32 idx
            // 2. Probe 4-entry per-frame cache (`tag = dv_off`, `kind == 99`)
            a.mov32_rr(SCR1, SCR2);
            a.shr32_imm(SCR1, 5);
            a.and32_ri(SCR1, 3);
            a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
            a.shl32_imm(SCR1, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
            a.mov_rm32(SCR0, Gpr::Rdi, 0);
            a.cmp32_rr(SCR0, SCR2);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR0, Gpr::Rdi, 4);
            a.cmp32_ri(SCR0, 99);
            a.jcc(Cc::Ne, lbl_miss);
            // Bounds check: `idx + width <= vlen` (via 64-bit `lea SCR1, [SCR3 + width]` so no u32 wrap!)
            a.mov_rm32(SCR0, Gpr::Rdi, 8); // vlen (zero-extended to 64-bit)
            if width == 1 {
                a.cmp32_rr(SCR3, SCR0);
                a.jcc(Cc::Ae, dlbl);
            } else {
                a.lea(SCR1, SCR3, width);
                a.cmp_rr(SCR1, SCR0);
                a.jcc(Cc::A, dlbl);
            }
            a.mov_rm64(SCR2, Gpr::Rdi, 16); // ab_dp + voff
            a.buf.bind(lbl_do_op);
            match op {
                DvOp::GetU8 => {
                    a.movzx_rm8_sib(SCR0, SCR2, SCR3, 1, 0);
                }
                DvOp::GetU16Be => {
                    a.movzx_rm16_sib(SCR0, SCR2, SCR3, 1, 0);
                    a.rol16_8(SCR0);
                }
                DvOp::GetF64Be => {
                    a.mov_rm64_sib(SCR0, SCR2, SCR3, 1, 0);
                    a.bswap64(SCR0);
                    a.movq_xmm_gpr(F_SCR0, SCR0);
                }
                DvOp::SetU8 => {
                    a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT);
                    a.buf.emit_bytes(&[0x88, 0x04, 0x32]); // mov [rdx + rsi], al
                }
                DvOp::SetU16Be => {
                    a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT);
                    a.rol16_8(SCR0);
                    a.mov_mr16_sib(SCR2, SCR3, 1, 0, SCR0);
                }
            }
        }
        // Cold verify + populate cache in `farcode` (runs ONCE per frame / GC!)
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_miss);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
            a.mov_rm32(SCR0, R_VM, VM_OFF_DATAVIEW_SHAPE_ID as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, dlbl);
            a.shr32_imm(SCR1, 16);
            a.cmp32_ri(SCR1, 3);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, dlbl);
            a.and32_ri(SCR0, !7u32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 0);
            a.and32_ri(SCR1, 0xFF);
            a.cmp32_ri(SCR1, CELL_ARRAY_BUFFER as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, (OBJ_OFF_SLOTS + 4) as i32);
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, SV_TAG_MASK);
            a.cmp32_ri(SCR3, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, dlbl);
            a.sar32_imm(SCR1, 3);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::L, dlbl);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR1);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, (OBJ_OFF_SLOTS + 8) as i32);
            a.mov32_rr(SCR1, SCR3);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, dlbl);
            a.sar32_imm(SCR3, 3);
            a.test32_rr(SCR3, SCR3);
            a.jcc(Cc::L, dlbl);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, SCR3);
            a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.add_rr(SCR1, SCR3);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR0, 1, 4);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::A, dlbl);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR0, 1, AB_OFF_EPT as i32);
            a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR1, SCR3);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(SCR0, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(SCR0, SCR1);
            a.shr32_imm(SCR3, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
            a.test32_rr(SCR3, SCR3);
            a.jcc(Cc::E, dlbl);
            a.shl32_imm(SCR3, 16);
            a.or32_ri(SCR3, ibex_heap::ept_core::EPT_KIND_BUFFER);
            a.mov_rm32(SCR1, SCR0, 12);
            a.and32_ri(SCR1, 0x00FF_00FF);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 24);
            a.add_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, SCR0, 8);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::A, dlbl);
            a.mov_rm64(SCR0, SCR0, 0);
            a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.add_rr(SCR0, SCR1);
            a.mov_mr32(Gpr::Rdi, 0, SCR2);
            a.mov_ri32(SCR1, 99);
            a.mov_mr32(Gpr::Rdi, 4, SCR1);
            a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 24); // vlen (zero-extended)
            a.mov_mr32(Gpr::Rdi, 8, SCR1);
            a.mov_mr64(Gpr::Rdi, 16, SCR0);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8); // idx (zero-extended)
            if width == 1 {
                a.cmp32_rr(SCR3, SCR1);
                a.jcc(Cc::Ae, dlbl);
            } else {
                a.lea(SCR2, SCR3, width);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::A, dlbl);
            }
            a.mov_rr(SCR2, SCR0);
            a.jmp(lbl_do_op);
        }
        self.buf.set_section(Section::Hot);
        if let Some(d) = dst {
            if matches!(op, DvOp::GetF64Be) {
                self.store_fp(d, F_SCR0);
            } else {
                self.store_gp(d, SCR0);
            }
        }
        let _ = op.is_store();
    }
}

impl<'a> X64Emitter<'a> {
    pub(super) fn emit_inline_str_char_code(&mut self, dst: ValId, str_val: ValId, idx: ValId) {
        self.load_gp(SCR0, str_val);
        self.load_gp(SCR1, idx);
        let lbl_non_inline = self.buf.new_label();
        let lbl_ext = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR0);
            a.mov32_rr(SCR1, SCR1);
            a.movzx_rm8_sib(SCR3, R_CAGE, SCR2, 1, 0);
            a.cmp32_ri(SCR3, CELL_STRING_INLINE as i32);
            a.jcc(Cc::Ne, lbl_non_inline);
            let lbl_load_inline = a.buf.new_label();
            a.buf.bind(lbl_load_inline);
            a.add_rr(SCR2, SCR1);
            a.movzx_rm8_sib(SCR0, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
            a.jmp(lbl_done);

            a.buf.bind(lbl_non_inline);
            a.cmp32_ri(SCR3, CELL_STRING_SLICE as i32);
            a.jcc(Cc::Ne, lbl_ext);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, STR_SLICE_OFF_BYTE_OFF as i32);
            a.add32_rr(SCR1, SCR0);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, STR_SLICE_OFF_PARENT as i32);
            a.movzx_rm8_sib(SCR3, R_CAGE, SCR2, 1, 0);
            a.cmp32_ri(SCR3, CELL_STRING_INLINE as i32);
            a.jcc(Cc::E, lbl_load_inline);

            a.buf.bind(lbl_ext);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, STR_EXT_OFF_EPT as i32);
            a.mov32_rr(SCR3, SCR0);
            a.and32_ri(SCR0, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.shl32_imm(SCR0, 4);
            a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
            let lbl_arena = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_arena);
            a.mov_rm64(SCR2, R_VM, VM_OFF_EPT_ENTRIES as i32);
            let lbl_load_ptr = a.buf.new_label();
            a.jmp(lbl_load_ptr);
            a.buf.bind(lbl_arena);
            a.mov_rm64(SCR2, R_VM, VM_OFF_ARENA_EPT_ENTRIES as i32);
            a.buf.bind(lbl_load_ptr);
            a.mov_rm64_sib(SCR2, SCR2, SCR0, 1, 0);
            a.movzx_rm8_sib(SCR0, SCR2, SCR1, 1, 0);

            a.buf.bind(lbl_done);
        }
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_load_cell(&mut self, dst: ValId, cell: ValId) {
        // Ultra-compact `LoadCell` (`~20B` hot!): direct 2-load path when `cell` is `RematUpval(uv_idx)`
        // + 5-byte `call_rel(unpack_sv_stub)` (which already checks `SV_TAG_SMI` first!).
        if let Loc::RematUpval(uv_idx) = self.lir.val_loc[cell.0 as usize] {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR0, R_FP, FP_OFF_CLOSURE as i32);
            a.mov_rm32_sib(
                SCR0,
                R_CAGE,
                SCR0,
                1,
                (CL_OFF_UPVALS + (uv_idx as usize) * 4) as i32,
            );
            a.and32_ri(SCR0, !7u32);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, UPVAL_OFF_VALUE as i32);
        } else {
            self.load_gp(SCR0, cell);
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR0, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, UPVAL_OFF_VALUE as i32);
        }
        self.emit_unpack_sv_scr0();
        self.store_gp(dst, SCR0);
    }

    /// Shared per-function `StoreCell` subroutine (`Section::Hot`).
    /// Inputs: `SCR2 = cell_off (u32)`, `SCR0 = tagged val`.
    /// Outputs: `SCR1 = 1` on success, `SCR1 = 0` on fallback.
    pub(super) fn emit_store_cell_shared_stub(&mut self, lbl_stub: super::Label) {
        let pack_lbl = self.pack_sv_stub.unwrap();
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let lbl_miss = self.buf.new_label();
        let lbl_ok = self.buf.new_label();
        let lbl_wb = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.call_rel(pack_lbl);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_miss);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, UPVAL_OFF_VALUE as i32, SCR0);
            // Skip write barrier completely for non-pointer SmallValues (SMI / immediate / symbol)!
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::E, lbl_ok);
            a.cmp32_ri(SCR1, SV_TAG_IMMEDIATE as i32);
            a.jcc(Cc::E, lbl_ok);
            a.cmp32_ri(SCR1, SV_TAG_SYM_OR_CAP as i32);
            a.jcc(Cc::E, lbl_ok);
            a.mov32_rr(SCR1, SCR2);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::B, lbl_ok);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, !7u32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_ok);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.test32_ri(SCR1, 1u32 << 14); // FLAG_REMEMBERED
            a.jcc(Cc::E, lbl_wb);
            a.buf.bind(lbl_ok);
            a.mov_ri32(SCR1, 1);
            a.ret();
            a.buf.bind(lbl_miss);
            a.xor32_rr(SCR1, SCR1);
            a.ret();
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_wb);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, 8);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rm32(Gpr::Rsi, Gpr::Rbp, OFF_TMP_OUT - 8);
        }
        self.emit_call_helper(JitHelperId::SlowWriteBarrier);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.add_ri32(Gpr::Rsp, 8);
            a.jmp(lbl_ok);
        }
    }

    pub(super) fn emit_fuel_check(&mut self, target_pc: u32, deopt: u32) {
        let lbl_refill = self.buf.new_label();
        let lbl_cont = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR0, R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
            a.cmp32_ri(SCR0, 1);
            a.jcc(Cc::Be, lbl_refill);
            a.dec_m32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_refill);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.xor32_rr(SCR0, SCR0);
            a.mov_mr32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32, SCR0);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR0, SCR0, FM_OFF_CODE as i32);
            a.add_ri32(SCR0, target_pc as i32);
            a.mov_mr64(R_VM, VM_OFF_CUR_IP as i32, SCR0);
        }
        self.emit_save_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).mov_rr(Gpr::Rdi, R_VM);
        self.emit_call_helper(JitHelperId::SlowBudget);
        self.emit_restore_alloc_caller_gprs();
        let lbl_paused = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_paused);
            a.mov_mr32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32, Gpr::Rax);
            a.jmp(lbl_cont);
            a.buf.bind(lbl_paused);
        }
        let d = self.hir.deopts[deopt as usize].clone();
        for &(bc_reg, val_id) in &d.reg_map {
            self.materialize_val_to_scr0(val_id);
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
            a.mov_mr64(SCR1, (bc_reg as i32) * 8, SCR0);
        }
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm64(SCR0, R_FP, FP_OFF_REGS as i32);
            a.mov_mr64(R_VM, VM_OFF_PAUSED_REGS as i32, SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR0, SCR0, FM_OFF_ICS as i32);
            a.mov_mr64(R_VM, VM_OFF_PAUSED_ICS as i32, SCR0);
            a.xor32_rr(SCR0, SCR0);
            a.mov_mr32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32, SCR0);
            a.mov_ri32(Gpr::Rax, STATUS_BUDGET);
        }
        self.emit_epilogue_return_eax();
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_cont);
    }
}

impl<'a> X64Emitter<'a> {
    /// Read closure upvalue `uv_idx` from a guarded receiver's prototype method (`recv->proto->slot`).
    /// Fully GC-safe (reads live `recv->proto`, checks `CELL_OBJECT`, reads inline/overflow slot,
    /// checks `CELL_CLOSURE` & `fn_id == callee_fn_id` & `uv_idx < nuv`, unpacks `SmallValue`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_load_proto_method_upval(
        &mut self,
        dst: ValId,
        recv: ValId,
        callee_fn_id: u32,
        holder_slot: u16,
        holder_is_overflow: bool,
        uv_idx: u8,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, recv);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR0, SCR0);
            // Read `proto_off = recv->proto` (`OBJ_OFF_PROTO`)
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_PROTO as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, dlbl);
            // Verify `proto` is `CELL_OBJECT`
            a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 0);
            a.mov32_rr(SCR2, SCR1);
            a.and32_ri(SCR2, 0xFF);
            a.cmp32_ri(SCR2, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, dlbl);
            if holder_is_overflow {
                a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_OVERFLOW as i32);
                a.test32_rr(SCR0, SCR0);
                a.jcc(Cc::E, dlbl);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, SVA_OFF_LEN as i32);
                a.cmp32_ri(SCR1, (holder_slot as i32) + 1);
                a.jcc(Cc::B, dlbl);
                a.mov_rm32_sib(
                    SCR0,
                    R_CAGE,
                    SCR0,
                    1,
                    (SVA_OFF_DATA + (holder_slot as usize) * 4) as i32,
                );
            } else {
                a.shr32_imm(SCR1, 16); // inline_cap
                a.cmp32_ri(SCR1, (holder_slot as i32) + 1);
                a.jcc(Cc::B, dlbl);
                a.mov_rm32_sib(
                    SCR0,
                    R_CAGE,
                    SCR0,
                    1,
                    (OBJ_OFF_SLOTS + (holder_slot as usize) * 4) as i32,
                );
            }
            // Verify slot holds `SV_TAG_OBJECT` pointing to `CELL_CLOSURE` with `fn_id == callee_fn_id` and `uv_idx < nuv`!
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, dlbl);
            a.and32_ri(SCR0, !7u32); // cl_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 0);
            a.mov32_rr(SCR2, SCR1);
            a.and32_ri(SCR2, 0xFF);
            a.cmp32_ri(SCR2, CELL_CLOSURE as i32);
            a.jcc(Cc::Ne, dlbl);
            a.shr32_imm(SCR1, 16); // nuv
            a.cmp32_ri(SCR1, (uv_idx as i32) + 1);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 4); // cl->fn_id
            a.cmp32_ri(SCR1, callee_fn_id as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(
                SCR0,
                R_CAGE,
                SCR0,
                1,
                (CL_OFF_UPVALS + (uv_idx as usize) * 4) as i32,
            );
        }
        self.emit_unpack_sv_scr0();
        self.store_gp(dst, SCR0);
    }
}

impl<'a> X64Emitter<'a> {
    pub(super) fn emit_remat_upval(&mut self, dst: Gpr, uv_idx: u8) {
        let prev_sec = self.buf.active;
        if prev_sec == Section::Far {
            if dst == SCR0 {
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm32(SCR0, R_FP, FP_OFF_CLOSURE as i32);
                    a.mov_rm32_sib(
                        SCR0,
                        R_CAGE,
                        SCR0,
                        1,
                        (CL_OFF_UPVALS + (uv_idx as usize) * 4) as i32,
                    );
                }
                self.emit_unpack_sv_scr0();
            } else {
                let save_tmp = dst == SCR1;
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.push(SCR0);
                    if !save_tmp {
                        a.push(SCR1);
                    }
                    a.mov_rm32(SCR0, R_FP, FP_OFF_CLOSURE as i32);
                    a.mov_rm32_sib(
                        SCR0,
                        R_CAGE,
                        SCR0,
                        1,
                        (CL_OFF_UPVALS + (uv_idx as usize) * 4) as i32,
                    );
                }
                self.emit_unpack_sv_scr0();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rr(dst, SCR0);
                    if !save_tmp {
                        a.pop(SCR1);
                    }
                    a.pop(SCR0);
                }
            }
            return;
        }
        let lbl_not_cell = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(dst, R_FP, FP_OFF_CLOSURE as i32);
            a.mov_rm32_sib(
                dst,
                R_CAGE,
                dst,
                1,
                (CL_OFF_UPVALS + (uv_idx as usize) * 4) as i32,
            );
            let tmp = if dst == SCR1 { Gpr::Rdi } else { SCR1 };
            a.mov32_rr(tmp, dst);
            a.and32_ri(tmp, SV_TAG_MASK);
            a.cmp32_ri(tmp, SV_TAG_CELL as i32);
            a.jcc(Cc::Ne, lbl_not_cell);
            a.and32_ri(dst, !7u32);
            a.mov_ri64(tmp, VAL_PTAG_CELL);
            a.or_rr(dst, tmp);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_not_cell);
        if dst == SCR0 {
            self.emit_unpack_sv_scr0();
        } else {
            let save_tmp = dst == SCR1;
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.push(SCR0);
                if !save_tmp {
                    a.push(SCR1);
                }
                a.mov32_rr(SCR0, dst);
            }
            self.emit_unpack_sv_scr0();
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rr(dst, SCR0);
                if !save_tmp {
                    a.pop(SCR1);
                }
                a.pop(SCR0);
            }
        }
        X64Asm::new(&mut self.buf).jmp(lbl_done);
        self.buf.set_section(prev_sec);
        self.buf.bind(lbl_done);
    }
}

impl<'a> X64Emitter<'a> {
    /// Inline 2-shape polymorphic own-inline property read (`shape0 -> slot0` OR `shape1 -> slot1`),
    /// with inline SMI fast unpack! Zero GC, zero C FFI, zero `Pic4` scan!
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_load_obj_slot_poly2(
        &mut self,
        dst: ValId,
        obj: ValId,
        shape0: u32,
        slot0: u16,
        shape1: u32,
        slot1: u16,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_try1 = self.buf.new_label();
        let lbl_unpack = self.buf.new_label();
        let lbl_not_smi = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        self.load_gp(SCR0, obj);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // 1. Check `PTAG_OBJECT` & `CELL_OBJECT`
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0); // obj_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // meta
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, dlbl);
            a.shr32_imm(SCR1, 16); // inline_cap
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // shape_id
            // 2. Check `shape0` -> `slot0`
            a.cmp32_ri(SCR3, shape0 as i32);
            a.jcc(Cc::Ne, lbl_try1);
            a.cmp32_ri(SCR1, (slot0 as i32) + 1);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(
                SCR0,
                R_CAGE,
                SCR2,
                1,
                (OBJ_OFF_SLOTS + (slot0 as usize) * 4) as i32,
            );
            a.jmp(lbl_unpack);
            // 3. Check `shape1` -> `slot1`
            a.buf.bind(lbl_try1);
            a.cmp32_ri(SCR3, shape1 as i32);
            a.jcc(Cc::Ne, dlbl);
            a.cmp32_ri(SCR1, (slot1 as i32) + 1);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(
                SCR0,
                R_CAGE,
                SCR2,
                1,
                (OBJ_OFF_SLOTS + (slot1 as usize) * 4) as i32,
            );
            // 4. Inline SMI fast unpack + `unpack_sv_stub` fallback!
            a.buf.bind(lbl_unpack);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, lbl_not_smi);
            a.sar32_imm(SCR0, 3);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_not_smi);
        }
        self.emit_unpack_sv_scr0();
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }
}

impl<'a> X64Emitter<'a> {
    /// Shared per-function `GetById` polymorphic `Pic4` probe subroutine (`Section::Hot`).
    /// Inputs: `SCR0 = obj`, `SCR2 = ic * SIZE_PIC4`.
    /// Outputs: on hit, `SCR0 = val`, `SCR1 = 1`; on miss, `SCR1 = 0`.
    pub(super) fn emit_get_by_id_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let lbl_miss = self.buf.new_label();
        let lbl_check_str = self.buf.new_label();
        let lbl_hit = self.buf.new_label();
        let lbl_check_ov = self.buf.new_label();
        let lbl_check_proto = self.buf.new_label();
        let lbl_check_proto_ov = self.buf.new_label();
        let lbl_unpack = self.buf.new_label();
        let unpack_lbl = self.unpack_sv_stub.unwrap();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm64(Gpr::Rdi, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::Rdi, Gpr::Rdi, FM_OFF_ICS as i32);
            a.add_rr(Gpr::Rdi, SCR2);

            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_check_str);

            a.mov32_rr(SCR2, SCR0); // obj_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // meta
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            let lbl_check_arr = a.buf.new_label();
            let lbl_check_set = a.buf.new_label();
            let lbl_check_map = a.buf.new_label();
            let lbl_synth_probe = a.buf.new_label();
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_check_arr);
            a.shr32_imm(SCR1, 16); // inline_cap
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // shape_id
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_SHAPE_ID as i32);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::E, lbl_hit);
            for k in 1..4 {
                let off = (k * SIZE_PIC_ENTRY) as i32;
                a.mov_rm32(SCR0, Gpr::Rdi, off + PIC_OFF_SHAPE_ID as i32);
                a.cmp32_rr(SCR0, SCR3);
                let lbl_next = a.buf.new_label();
                a.jcc(Cc::Ne, lbl_next);
                a.add_ri32(Gpr::Rdi, off);
                a.jmp(lbl_hit);
                a.buf.bind(lbl_next);
            }
            a.jmp(lbl_miss);

            a.buf.bind(lbl_check_str);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_STRING as i32);
            a.jmp(lbl_synth_probe);

            a.buf.bind(lbl_check_arr);
            a.cmp32_ri(SCR3, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_check_set);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_ARRAY_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_ARRAY as i32);
            a.jmp(lbl_synth_probe);

            a.buf.bind(lbl_check_set);
            a.cmp32_ri(SCR3, CELL_SET as i32);
            a.jcc(Cc::Ne, lbl_check_map);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_SET_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_SET as i32);
            a.jmp(lbl_synth_probe);

            a.buf.bind(lbl_check_map);
            let lbl_check_weakmap = a.buf.new_label();
            let lbl_check_regexp = a.buf.new_label();
            a.cmp32_ri(SCR3, CELL_MAP as i32);
            a.jcc(Cc::Ne, lbl_check_weakmap);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_MAP_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_MAP as i32);
            a.jmp(lbl_synth_probe);

            a.buf.bind(lbl_check_weakmap);
            a.cmp32_ri(SCR3, CELL_WEAKMAP as i32);
            a.jcc(Cc::Ne, lbl_check_regexp);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_WEAKMAP_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_WEAKMAP as i32);
            a.jmp(lbl_synth_probe);

            a.buf.bind(lbl_check_regexp);
            a.cmp32_ri(SCR3, CELL_REGEXP as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, REGEXP_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, REGEXP_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_REGEXP_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_REGEXP as i32);

            a.buf.bind(lbl_synth_probe);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_SHAPE_ID as i32);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
            a.mov32_rr(SCR3, SCR0);
            a.and32_ri(SCR3, 0xFF);
            // Fast `PIC_REGEXP_LAST_INDEX` read (`re.lastIndex` in Prettier & PostCSS!)
            a.cmp32_ri(SCR3, C_PIC_REGEXP_LAST_INDEX as i32);
            a.jcc(Cc::Ne, lbl_check_proto);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, REGEXP_OFF_LAST_INDEX as i32);
            a.jmp(lbl_unpack);

            a.buf.bind(lbl_hit);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
            a.mov32_rr(SCR3, SCR0);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, C_PIC_OWN_INLINE as i32);
            a.jcc(Cc::Ne, lbl_check_ov);
            a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
            a.jcc(Cc::E, lbl_miss);
            a.jmp(lbl_unpack);

            a.buf.bind(lbl_check_ov);
            a.cmp32_ri(SCR3, C_PIC_OWN_OVERFLOW as i32);
            a.jcc(Cc::Ne, lbl_check_proto);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_OVERFLOW as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_miss);
            a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, SVA_OFF_LEN as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
            a.jcc(Cc::E, lbl_miss);
            a.jmp(lbl_unpack);

            a.buf.bind(lbl_check_proto);
            a.cmp32_ri(SCR3, C_PIC_PROTO_INLINE as i32);
            a.jcc(Cc::Ne, lbl_check_proto_ov);
            a.shr32_imm(SCR0, 8);
            a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
            a.and32_ri(SCR3, 0x00FF_FFFF);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR2, Gpr::Rdi, PIC_OFF_AUX_U32 as i32);
            a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.jmp(lbl_unpack);

            a.buf.bind(lbl_check_proto_ov);
            a.cmp32_ri(SCR3, C_PIC_ABSENT as i32);
            let lbl_not_absent = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_absent);
            a.shr32_imm(SCR0, 8);
            a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
            a.and32_ri(SCR3, 0x00FF_FFFF);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_not_absent);
            a.cmp32_ri(SCR3, C_PIC_PROTO_OVERFLOW as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.shr32_imm(SCR0, 8);
            a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
            a.and32_ri(SCR3, 0x00FF_FFFF);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR2, Gpr::Rdi, PIC_OFF_AUX_U32 as i32);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_OVERFLOW as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_miss);
            a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, SVA_OFF_LEN as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);

            a.buf.bind(lbl_unpack);
            a.call_rel(unpack_lbl);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_miss);
            a.xor32_rr(SCR1, SCR1);
            a.ret();
        }
    }
}

impl<'a> X64Emitter<'a> {
    /// Inline zero-FFI `lhs instanceof rhs` fast path mirroring `ibex_rt_instanceof_fast`
    /// (`dispatch_fast_w21.c:1211`) via `vm->instanceof_cache` (16-entry shape-keyed cache),
    /// falling back to `farcode` `SlowInstanceof` on miss!
    pub(super) fn emit_tagged_instanceof(
        &mut self,
        dst: ValId,
        lhs: ValId,
        rhs: ValId,
        deopt: u32,
    ) {
        let dlbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        let lbl_slow = self.buf.new_label();
        let lbl_false = self.buf.new_label();
        let lbl_true = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        self.load_gp(SCR0, lhs);
        self.load_gp(SCR2, rhs);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // 1. Check `rhs` is `PTAG_OBJECT` & (`CELL_CLOSURE` or non-bound `CELL_NATIVE_FN`)
            a.mov_rr(SCR1, SCR2);
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.and_rr(SCR1, SCR3);
            a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR2); // ro_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.and32_ri(SCR1, 0xFF);
            let lbl_chk_proto = a.buf.new_label();
            a.cmp32_ri(SCR1, CELL_CLOSURE as i32);
            a.jcc(Cc::E, lbl_chk_proto);
            a.cmp32_ri(SCR1, CELL_NATIVE_FN as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4); // nbid
            a.cmp32_ri(SCR1, 160); // BoundCallback
            a.jcc(Cc::E, lbl_slow);
            a.buf.bind(lbl_chk_proto);
            // Check `rproto != 0` and `rprops != 0` (save `rproto` in `[rbp + OFF_TMP_OUT]` for cache check!)
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 8);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT, SCR1); // save rproto
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, 16); // rprops
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_slow);
            // Check `po` is `CELL_OBJECT` with `psh != 0`
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // pmeta
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // psh
            a.test32_rr(SCR3, SCR3);
            a.jcc(Cc::E, lbl_slow);
            // Probe `e = &vm->instanceof_cache[(psh * 2654435761u) & C_INSTANCEOF_CACHE_MASK]` (sizeof = 16)
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_INSTANCEOF_CACHE as i32);
            a.imul32_rri(SCR1, SCR3, 2654435761u32);
            a.and32_ri(SCR1, C_INSTANCEOF_CACHE_MASK);
            a.shl32_imm(SCR1, 4);
            a.add_rr(Gpr::Rdi, SCR1); // Gpr::Rdi = e
            a.mov_rm32(SCR1, Gpr::Rdi, IOE_OFF_RHS_PROPS_SHAPE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR1, Gpr::Rdi, IOE_OFF_PROTO_EPOCH as i32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR1, Gpr::Rdi, IOE_OFF_RHS_PROTO as i32);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.movzx_rm16(SCR3, Gpr::Rdi, IOE_OFF_PROTO_SLOT as i32); // proto_slot
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.shr32_imm(SCR1, 16); // icap
            // ES2024: if `lhs` is NOT `PTAG_OBJECT`, immediately return `false` (0)!
            // (Matches `ibex_rt_instanceof_fast` BEFORE reading `po->slots[proto_slot]`.)
            a.mov_rr(Gpr::Rdi, SCR0);
            a.buf.emit_bytes(&[0x48, 0xC1, 0xEF, 48]); // shr rdi, 48
            a.cmp32_ri(Gpr::Rdi, (VAL_PTAG_OBJECT >> 48) as i32);
            a.jcc(Cc::Ne, lbl_false);
            // Read `target_proto` from inline slot (`proto_slot < icap`) or overflow slot!
            a.cmp32_rr(SCR3, SCR1);
            let lbl_ov_proto = a.buf.new_label();
            let lbl_have_psv = a.buf.new_label();
            a.jcc(Cc::Ae, lbl_ov_proto);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
            a.mov_rm32_sib(SCR2, SCR2, SCR3, 4, 0);
            a.jmp(lbl_have_psv);
            a.buf.bind(lbl_ov_proto);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_OVERFLOW as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_slow);
            a.sub32_rr(SCR3, SCR1); // oidx = proto_slot - icap
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, SVA_OFF_LEN as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
            a.mov_rm32_sib(SCR2, SCR2, SCR3, 4, 0);
            a.buf.bind(lbl_have_psv);
            // Verify `target_proto` (`SCR2`) is `SV_TAG_OBJECT`
            a.mov32_rr(SCR1, SCR2);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.and32_ri(SCR2, !7u32); // SCR2 = target_proto
            // Read `cur = lhs->proto` (at +12 for `CELL_OBJECT`, `TA_OFF_PROTO` for `CELL_TYPED_ARRAY`,
            // `AB_OFF_PROTO` for `CELL_ARRAY_BUFFER`, +8 for `CELL_ARRAY`/`CELL_CLOSURE`/`CELL_MAP`/...):
            a.mov32_rr(SCR0, SCR0); // lo_off
            a.movzx_rm8_sib(SCR1, R_CAGE, SCR0, 1, 0);
            let lbl_not_plain_obj = a.buf.new_label();
            let lbl_not_ta = a.buf.new_label();
            let lbl_not_ab = a.buf.new_label();
            let lbl_walk = a.buf.new_label();
            a.cmp32_ri(SCR1, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_not_plain_obj);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_PROTO as i32);
            a.jmp(lbl_walk);
            a.buf.bind(lbl_not_plain_obj);
            a.cmp32_ri(SCR1, CELL_TYPED_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_not_ta);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, TA_OFF_PROTO as i32);
            a.jmp(lbl_walk);
            a.buf.bind(lbl_not_ta);
            a.cmp32_ri(SCR1, CELL_ARRAY_BUFFER as i32);
            a.jcc(Cc::Ne, lbl_not_ab);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, AB_OFF_PROTO as i32);
            a.jmp(lbl_walk);
            a.buf.bind(lbl_not_ab);
            a.cmp32_ri(SCR1, CELL_ARRAY as i32);
            let lbl_off8 = a.buf.new_label();
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_MAP as i32);
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_SET as i32);
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_WEAKMAP as i32);
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_REGEXP as i32);
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_CLOSURE as i32);
            a.jcc(Cc::E, lbl_off8);
            a.cmp32_ri(SCR1, CELL_NATIVE_FN as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.buf.bind(lbl_off8);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 8);
            // Walk up to 8 prototype hops (`SCR0 = cur`, `SCR2 = target_proto`, `SCR3 = hop_count`)!
            a.buf.bind(lbl_walk);
            a.mov_ri32(SCR3, 8);
            let lbl_loop = a.buf.new_label();
            a.buf.bind(lbl_loop);
            a.cmp32_rr(SCR0, SCR2);
            a.jcc(Cc::E, lbl_true);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, lbl_false);
            a.movzx_rm8_sib(SCR1, R_CAGE, SCR0, 1, 0);
            a.cmp32_ri(SCR1, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_PROTO as i32);
            a.sub_ri32(SCR3, 1);
            a.jcc(Cc::Ne, lbl_loop);
            a.jmp(lbl_slow);

            a.buf.bind(lbl_true);
            a.mov_ri32(SCR0, 1);
            a.jmp(lbl_done);
            a.buf.bind(lbl_false);
            a.xor32_rr(SCR0, SCR0);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, lhs);
        self.load_gp(SCR2, rhs);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowInstanceof);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR0, Gpr::Rax);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Emit non-zero `vm->status` exit after a C/Rust slow helper (`LLP 0030.000` §2.2):
    /// distinguishes local `STATUS_BUDGET` (`vm->fp == R_FP`) vs callee `STATUS_BUDGET` (`vm->fp != R_FP`).
    pub(super) fn emit_check_vm_status_after_helper_ex(
        &mut self,
        deopt: u32,
        skip_dst: Option<u8>,
        bc_pc: Option<u32>,
        lbl_cont: Option<super::Label>,
    ) {
        let lbl_err = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_err);
            if let Some(c) = lbl_cont {
                a.jmp(c);
            }
        }
        let lbl_after = if lbl_cont.is_none() {
            Some(self.buf.new_label())
        } else {
            None
        };
        if let Some(af) = lbl_after {
            X64Asm::new(&mut self.buf).jmp(af);
        }
        self.buf.bind(lbl_err);
        if let Some(resume_pc) = bc_pc {
            let lbl_not_budget = self.buf.new_label();
            let lbl_callee_paused = self.buf.new_label();
            let lbl_budget_done = self.buf.new_label();
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.cmp32_ri(SCR1, STATUS_BUDGET);
                a.jcc(Cc::Ne, lbl_not_budget);
                a.mov_rm64(SCR2, R_VM, VM_OFF_FP as i32);
                a.cmp_rr(SCR2, R_FP);
                a.jcc(Cc::Ne, lbl_callee_paused);
            }
            let d = self.hir.deopts[deopt as usize].clone();
            for &(bc_reg, val_id) in &d.reg_map {
                self.materialize_val_to_scr0(val_id);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
                a.mov_mr64(SCR1, (bc_reg as i32) * 8, SCR0);
            }
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rm64(SCR0, R_FP, FP_OFF_REGS as i32);
                a.mov_mr64(R_VM, VM_OFF_PAUSED_REGS as i32, SCR0);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
                a.mov_rm64(SCR1, SCR0, FM_OFF_ICS as i32);
                a.mov_mr64(R_VM, VM_OFF_PAUSED_ICS as i32, SCR1);
                a.mov_rm64(SCR0, SCR0, FM_OFF_CODE as i32);
                a.add_ri32(SCR0, resume_pc as i32);
                a.mov_mr64(R_VM, VM_OFF_CUR_IP as i32, SCR0);
                a.xor32_rr(SCR0, SCR0);
                a.mov_mr32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32, SCR0);
                a.jmp(lbl_budget_done);
            }
            self.buf.bind(lbl_callee_paused);
            for &(bc_reg, val_id) in &d.reg_map {
                if Some(bc_reg) == skip_dst {
                    continue;
                }
                self.materialize_val_to_scr0(val_id);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
                a.mov_mr64(SCR1, (bc_reg as i32) * 8, SCR0);
            }
            self.buf.bind(lbl_budget_done);
            X64Asm::new(&mut self.buf).mov_ri32(Gpr::Rax, STATUS_BUDGET);
            self.emit_epilogue_return_eax();
            self.buf.bind(lbl_not_budget);
        }
        if self.hir.has_exc_handlers {
            let tlbl = self.alloc_throw_stub(deopt);
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(SCR1, STATUS_THROW);
            a.jcc(Cc::E, tlbl);
        }
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(Gpr::Rax, SCR1);
        }
        self.emit_epilogue_return_eax();
        if let Some(af) = lbl_after {
            self.buf.bind(af);
        }
    }

    /// 16-byte nursery bump fast path for `OP_NEW_CELL` (`LLP 0030.000` §2.2.3),
    /// mirroring `dispatch_call.inc.c:110-132` with `SlowNewCell` fallback on `gc_stress`/full/non-inline SV.
    pub(super) fn emit_alloc_cell(&mut self, dst: ValId, val: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        self.load_gp(SCR0, val);
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.movzx_rm8(SCR1, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR2, R_VM, VM_OFF_NURSERY_PTR as i32);
            a.lea(SCR3, SCR2, 16);
            a.mov_rm32(SCR1, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::A, lbl_slow);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR3);
            a.lea_sib(SCR3, R_CAGE, SCR2, 1, 0);
            a.mov_ri32(SCR1, CELL_UPVAL_CELL as i32);
            a.mov_mr32(SCR3, 0, SCR1);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, 4, SCR1);
            a.mov_mr32(SCR3, UPVAL_OFF_VALUE as i32, SCR0);
            a.mov_mr32(SCR3, (UPVAL_OFF_VALUE + 4) as i32, SCR1);
            a.mov_ri64(SCR0, VAL_PTAG_CELL);
            a.or_rr(SCR0, SCR2);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowNewCell);
        self.emit_restore_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).mov_rr(SCR0, Gpr::Rax);
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Lower `OP_DEFINE_OWN` via pure-C `ibex_jit_define_own` (`ibex_try_create_data_prop_fast` +
    /// `ibex_slow_define_own`, `LLP 0030.000` §2.2.2).
    pub(super) fn emit_define_own(
        &mut self,
        obj: ValId,
        key: ValId,
        val: ValId,
        flags: u8,
        bc_pc: u32,
        deopt: u32,
    ) {
        self.load_gp(SCR0, obj);
        X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
        self.load_gp(SCR0, key);
        X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);
        self.load_gp(SCR0, val);
        X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR0, SCR0, FM_OFF_CODE as i32);
            a.add_ri32(SCR0, bc_pc as i32);
            a.mov_mr64(R_VM, VM_OFF_CUR_IP as i32, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rm64(Gpr::Rsi, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_ri32(Gpr::R8, flags as i32);
        }
        self.emit_call_helper(JitHelperId::SlowDefineOwn);
        self.emit_restore_alloc_caller_gprs();
        self.emit_check_vm_status_after_helper_ex(deopt, None, Some(bc_pc), None);
    }
}
