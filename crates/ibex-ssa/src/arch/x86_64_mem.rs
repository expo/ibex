//! Split x86-64 memory, object, array, TypedArray, and call-dispatch codegen helpers
//! (`arch/x86_64_mem.rs`), keeping `arch/x86_64.rs` and `arch/x86_64_mem.rs` well under
//! the 1,500-line structural cap (`rules/RULES.md`).

use super::Section;
use super::x86_64::{
    F_SCR0, F_SCR1, OFF_FM_PTR, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0, SCR1, SCR2, SCR3,
    X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::ValId;
use ibex_vm::jit_rt::JitHelperId;

impl<'a> X64Emitter<'a> {
    /// Emit inline `unpack_sv(cage, sv_in_scr0) -> tagged Value in SCR0` (`dispatch_abi.h:602`).
    /// Hot path (`STAG_SMI`, `STAG_OBJECT`, `STAG_STRING`) stays inline (~35 B); cold tags
    /// (`STAG_BOXED_DOUBLE`, `STAG_IMMEDIATE`, `STAG_CELL`, `STAG_BIGINT`, `STAG_SYM_OR_CAP`)
    /// live in `farcode` to keep L1i footprint 4× smaller!
    pub(super) fn emit_unpack_sv_scr0(&mut self) {
        let lbl_far = self.buf.new_label();
        let lbl_not_smi = self.buf.new_label();
        let lbl_not_obj = self.buf.new_label();
        let lbl_done = self.buf.new_label();

        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, lbl_not_smi);
            a.sar32_imm(SCR0, 3);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_not_smi);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_not_obj);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            a.buf.bind(lbl_not_obj);
            a.cmp32_ri(SCR1, SV_TAG_STRING as i32);
            a.jcc(Cc::Ne, lbl_far);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.or_rr(SCR0, SCR1);
        }

        // Cold tags outlined to `farcode`:
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_far);
        {
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_not_bd = a.buf.new_label();
            let lbl_imm = a.buf.new_label();
            let lbl_cell = a.buf.new_label();
            let lbl_sym = a.buf.new_label();
            let lbl_cap = a.buf.new_label();

            a.cmp32_ri(SCR1, SV_TAG_BOXED_DOUBLE as i32);
            a.jcc(Cc::Ne, lbl_not_bd);
            a.and32_ri(SCR0, !7u32);
            a.mov_rm64_sib(SCR0, R_CAGE, SCR0, 1, BD_OFF_VAL as i32);
            a.jmp(lbl_done);

            a.buf.bind(lbl_not_bd);
            a.cmp32_ri(SCR1, SV_TAG_IMMEDIATE as i32);
            a.jcc(Cc::E, lbl_imm);
            a.cmp32_ri(SCR1, SV_TAG_CELL as i32);
            a.jcc(Cc::E, lbl_cell);
            a.cmp32_ri(SCR1, SV_TAG_SYM_OR_CAP as i32);
            a.jcc(Cc::E, lbl_sym);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_BIGINT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            a.buf.bind(lbl_cell);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_CELL);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            a.buf.bind(lbl_sym);
            a.mov32_rr(SCR1, SCR0);
            a.shr32_imm(SCR0, 4);
            a.test32_ri(SCR1, 8);
            a.jcc(Cc::Ne, lbl_cap);
            a.mov_ri64(SCR1, ibex_value::value_core::ETAG_SYMBOL);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);
            a.buf.bind(lbl_cap);
            a.mov_ri64(SCR1, ibex_value::value_core::ETAG_HOST_CAP);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            a.buf.bind(lbl_imm);
            a.shr32_imm(SCR0, 3);
            let l1 = a.buf.new_label();
            let l2 = a.buf.new_label();
            let l3 = a.buf.new_label();
            let l4 = a.buf.new_label();
            a.cmp32_ri(SCR0, 1);
            a.jcc(Cc::E, l1);
            a.cmp32_ri(SCR0, 2);
            a.jcc(Cc::E, l2);
            a.cmp32_ri(SCR0, 3);
            a.jcc(Cc::E, l3);
            a.cmp32_ri(SCR0, 4);
            a.jcc(Cc::E, l4);
            a.mov_ri64(SCR0, VAL_ETAG_EMPTY);
            a.jmp(lbl_done);
            a.buf.bind(l1);
            a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            a.jmp(lbl_done);
            a.buf.bind(l2);
            a.mov_ri64(SCR0, VAL_ETAG_NULL);
            a.jmp(lbl_done);
            a.buf.bind(l3);
            a.mov_ri64(SCR0, VAL_ETAG_FALSE);
            a.jmp(lbl_done);
            a.buf.bind(l4);
            a.mov_ri64(SCR0, VAL_ETAG_TRUE);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

    pub(super) fn emit_store_obj_slot(&mut self, obj: ValId, slot: u16, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR2, obj);
        self.load_gp(SCR0, val);
        let lbl_store = self.buf.new_label();
        let lbl_check_tag = self.buf.new_label();
        let lbl_wb_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_check_tag);
            a.mov_ri64(SCR1, 1u64 << 63);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::E, dlbl);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.cvttsd2si_r64(SCR1, F_SCR0);
            a.cvtsi2sd_r32(F_SCR1, SCR1);
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::P, dlbl);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR3, SCR1);
            a.shl32_imm(SCR3, 3);
            a.mov32_rr(Gpr::Rdi, SCR3);
            a.sar32_imm(Gpr::Rdi, 3);
            a.cmp32_rr(Gpr::Rdi, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_ri32(SCR0, SV_TAG_SMI as i32);
            a.or32_rr(SCR0, SCR3);
            a.jmp(lbl_store);

            a.buf.bind(lbl_check_tag);
            a.mov_rr(SCR3, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR3, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR3, SCR1);
            let lbl_not_obj = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_obj);
            a.mov32_rr(SCR0, SCR0);
            a.jmp(lbl_store);

            a.buf.bind(lbl_not_obj);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.cmp_rr(SCR3, SCR1);
            let lbl_not_str = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_str);
            a.mov32_rr(SCR0, SCR0);
            a.mov_ri32(SCR1, SV_TAG_STRING as i32);
            a.or32_rr(SCR0, SCR1);
            a.jmp(lbl_store);

            a.buf.bind(lbl_not_str);
            a.mov_ri64(SCR1, VAL_ETAG_TRUE);
            a.cmp_rr(SCR0, SCR1);
            let lbl_not_t = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_t);
            a.mov_ri32(SCR0, ((4u32 << 3) | SV_TAG_IMMEDIATE) as i32);
            a.jmp(lbl_store);

            a.buf.bind(lbl_not_t);
            a.mov_ri64(SCR1, VAL_ETAG_FALSE);
            a.cmp_rr(SCR0, SCR1);
            let lbl_not_f = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_f);
            a.mov_ri32(SCR0, ((3u32 << 3) | SV_TAG_IMMEDIATE) as i32);
            a.jmp(lbl_store);

            a.buf.bind(lbl_not_f);
            a.mov_ri64(SCR1, VAL_ETAG_UNDEFINED);
            a.cmp_rr(SCR0, SCR1);
            let lbl_not_u = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_not_u);
            a.mov_ri32(SCR0, ((1u32 << 3) | SV_TAG_IMMEDIATE) as i32);
            a.jmp(lbl_store);

            a.buf.bind(lbl_not_u);
            a.mov_ri64(SCR1, VAL_ETAG_NULL);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_ri32(SCR0, ((2u32 << 3) | SV_TAG_IMMEDIATE) as i32);

            a.buf.bind(lbl_store);
            a.mov32_rr(SCR2, SCR2);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.test32_ri(SCR1, C_FLAG_FROZEN);
            a.jcc(Cc::Ne, dlbl);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, (OBJ_OFF_SLOTS + (slot as usize) * 4) as i32, SCR0);
            a.mov32_rr(SCR1, SCR2);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::B, lbl_wb_done);
        }
        let lbl_wb = self.buf.new_label();
        X64Asm::new(&mut self.buf).jmp(lbl_wb);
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

    pub(super) fn emit_get_by_val(&mut self, dst: ValId, obj: ValId, key: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR1, key);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR3);
            a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_ri64(SCR3, 0x41E0_0000_0000_0000u64);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_slow);
            a.movq_xmm_gpr(F_SCR0, SCR1);
            a.cvttsd2si_r64(SCR3, F_SCR0);
            a.cvtsi2sd_r32(F_SCR1, SCR3);
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4);
            a.cmp32_rr(SCR3, Gpr::Rdi);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR0, Gpr::Rdi);
            a.and32_ri(SCR0, 0xFF);
            let lbl_ta = a.buf.new_label();
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_ta);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, DA_OFF_LEN as i32);
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, lbl_slow);
            a.shr32_imm(Gpr::Rdi, 16);
            let lbl_sv_arr = a.buf.new_label();
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_sv_arr);
            a.mov32_rr(SCR3, SCR3);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, DA_OFF_DATA as i32);
            a.mov_rm64_sib(SCR0, SCR2, SCR3, 8, 0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_sv_arr);
            a.mov32_rr(SCR3, SCR3);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
            a.jcc(Cc::E, lbl_slow);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            let lbl_not_smi = a.buf.new_label();
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, lbl_not_smi);
            a.sar32_imm(SCR0, 3);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_not_smi);
            let lbl_not_s = a.buf.new_label();
            a.cmp32_ri(SCR1, SV_TAG_STRING as i32);
            a.jcc(Cc::Ne, lbl_not_s);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);
            a.buf.bind(lbl_not_s);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            // CELL_TYPED_ARRAY fast path (Float64=8, Int32=5, Uint32=6, Uint8=1)
            a.buf.bind(lbl_ta);
            a.cmp32_ri(SCR0, CELL_TYPED_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
            a.shr32_imm(Gpr::Rdi, 16);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR1, SCR3);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ae, lbl_slow);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(Gpr::Rdi, SCR1);
            a.shr32_imm(SCR3, 20);
            a.shl32_imm(SCR3, 4);
            a.mov_ri32(SCR0, ibex_heap::ept_core::EPT_KIND_BUFFER as i32);
            a.or32_rr(SCR3, SCR0);
            a.mov_rm32(SCR0, Gpr::Rdi, 12);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
            a.add_rr(SCR0, SCR3);
            a.mov_rm32(SCR1, Gpr::Rdi, 8);
            a.cmp_rr(SCR1, SCR0);
            a.jcc(Cc::B, lbl_slow);
            a.mov_rm64(SCR2, Gpr::Rdi, 0);
            a.add_rr(SCR2, SCR3);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16);
            let lbl_ta_i32 = a.buf.new_label();
            let lbl_ta_u32 = a.buf.new_label();
            let lbl_ta_u8 = a.buf.new_label();
            a.cmp32_ri(Gpr::Rdi, 8);
            a.jcc(Cc::Ne, lbl_ta_i32);
            a.mov_rm64_sib(SCR0, SCR2, SCR3, 8, 0);
            a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::B, lbl_done);
            a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta_i32);
            a.cmp32_ri(Gpr::Rdi, 5);
            a.jcc(Cc::Ne, lbl_ta_u32);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta_u32);
            a.cmp32_ri(Gpr::Rdi, 6);
            a.jcc(Cc::Ne, lbl_ta_u8);
            a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
            a.buf.emit_bytes(&[0xF2, 0x48, 0x0F, 0x2A, 0xF0]);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta_u8);
            a.cmp32_ri(Gpr::Rdi, 1);
            a.jcc(Cc::Ne, lbl_slow);
            a.movzx_rm8_sib(SCR0, SCR2, SCR3, 1, 0);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, key);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rr(Gpr::Rcx, SCR2);
            a.mov_rr(Gpr::Rdx, SCR0);
            a.lea(Gpr::R8, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::CompactGetByVal);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, dlbl);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_put_by_val(&mut self, obj: ValId, key: ValId, val: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR1, key);
        self.load_gp(SCR3, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri64(SCR2, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR3, SCR2);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR3);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR3);
            a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_ri64(SCR3, 0x41E0_0000_0000_0000u64);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_slow);
            a.movq_xmm_gpr(F_SCR0, SCR1);
            a.cvttsd2si_r64(SCR3, F_SCR0);
            a.cvtsi2sd_r32(F_SCR1, SCR3);
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4);
            a.cmp32_rr(SCR3, Gpr::Rdi);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR0, Gpr::Rdi);
            a.and32_ri(SCR0, 0xFF);
            let lbl_ta = a.buf.new_label();
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_ta);
            a.test32_ri(Gpr::Rdi, C_FLAG_FROZEN | C_FLAG_ARRAY_HAS_INDEX_PROPS);
            a.jcc(Cc::Ne, lbl_slow);
            a.shr32_imm(Gpr::Rdi, 16);
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, DA_OFF_LEN as i32);
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov32_rr(SCR3, SCR3);
            a.lea_sib(SCR2, R_CAGE, SCR2, 1, DA_OFF_DATA as i32);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.lea_sib(SCR2, SCR2, SCR3, 8, 0);
            a.mov_mr64(SCR2, 0, SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta);
            a.cmp32_ri(SCR0, CELL_TYPED_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
            a.shr32_imm(Gpr::Rdi, 16);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR1, SCR3);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ae, lbl_slow);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(Gpr::Rdi, SCR1);
            a.shr32_imm(SCR3, 20);
            a.shl32_imm(SCR3, 4);
            a.mov_ri32(SCR0, ibex_heap::ept_core::EPT_KIND_BUFFER as i32);
            a.or32_rr(SCR3, SCR0);
            a.mov_rm32(SCR0, Gpr::Rdi, 12);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
            a.add_rr(SCR0, SCR3);
            a.mov_rm32(SCR1, Gpr::Rdi, 8);
            a.cmp_rr(SCR1, SCR0);
            a.jcc(Cc::B, lbl_slow);
            a.mov_rm64(SCR2, Gpr::Rdi, 0);
            a.add_rr(SCR2, SCR3);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            let lbl_ta_w32 = a.buf.new_label();
            a.cmp32_ri(Gpr::Rdi, 8);
            a.jcc(Cc::Ne, lbl_ta_w32);
            a.lea_sib(SCR2, SCR2, SCR3, 8, 0);
            a.mov_mr64(SCR2, 0, SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta_w32);
            let lbl_ta_w32_go = a.buf.new_label();
            a.cmp32_ri(Gpr::Rdi, 5);
            a.jcc(Cc::E, lbl_ta_w32_go);
            a.cmp32_ri(Gpr::Rdi, 6);
            a.jcc(Cc::Ne, lbl_slow);
            a.buf.bind(lbl_ta_w32_go);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.cvttsd2si_r64(SCR0, F_SCR0);
            a.mov_ri64(SCR1, i64::MIN as u64);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov_mr32_sib(SCR2, SCR3, 4, 0, SCR0);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, key);
        self.load_gp(SCR3, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::R8, SCR3);
            a.mov_rr(Gpr::Rcx, SCR2);
            a.mov_rr(Gpr::Rdx, SCR0);
            a.mov_rr(Gpr::Rsi, R_CAGE);
        }
        self.emit_call_helper(JitHelperId::CompactPutByVal);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_call(
        &mut self,
        dst: ValId,
        callee: ValId,
        this_val: ValId,
        args: &[ValId],
        dst_bc_reg: u8,
        bc_pc: u32,
        post_pc: u32,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, callee);
        self.load_gp(SCR1, this_val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR1);
        }
        if args.len() <= 2 {
            if let Some(&a0) = args.first() {
                self.load_gp(SCR0, a0);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
            } else {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
            }
            if let Some(&a1) = args.get(1) {
                self.load_gp(SCR0, a1);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
            } else {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
            }
            self.emit_save_alloc_caller_gprs();
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
                a.push(SCR0);
                a.mov_ri64(SCR0, dst_bc_reg as u64);
                a.push(SCR0);
                a.mov_ri64(SCR0, args.len() as u64);
                a.push(SCR0);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 24);
                a.push(SCR0);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
                a.push(SCR0);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);
                a.push(SCR0);
                a.mov_rr(Gpr::Rdi, R_VM);
                a.mov_rr(Gpr::Rsi, R_FP);
                a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
                a.mov_ri32(Gpr::Rcx, bc_pc as i32);
                a.mov_ri32(Gpr::R8, post_pc as i32);
                a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
            }
            self.emit_call_helper(JitHelperId::CompactCallRegNoleaf);
            X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 48);
            self.emit_restore_alloc_caller_gprs();
        } else {
            self.emit_save_alloc_caller_gprs();
            X64Asm::new(&mut self.buf).sub_ri32(Gpr::Rsp, 32);
            for (ai, &av) in args.iter().enumerate() {
                self.load_gp(SCR0, av);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rsp, (ai as i32) * 8, SCR0);
            }
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rr(SCR1, Gpr::Rsp);
                a.push(SCR1);
                a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
                a.push(SCR0);
                a.mov_ri64(SCR0, dst_bc_reg as u64);
                a.push(SCR0);
                a.mov_ri64(SCR0, args.len() as u64);
                a.push(SCR0);
                a.push(SCR1);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);
                a.push(SCR0);
                a.mov_rr(Gpr::Rdi, R_VM);
                a.mov_rr(Gpr::Rsi, R_FP);
                a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
                a.mov_ri32(Gpr::Rcx, bc_pc as i32);
                a.mov_ri32(Gpr::R8, post_pc as i32);
                a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
            }
            self.emit_call_helper(JitHelperId::CompactCallNoleaf);
            X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 80);
            self.emit_restore_alloc_caller_gprs();
        }
        let lbl_ok = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_ok);
        }
        self.emit_epilogue_return_eax();
        self.buf.bind(lbl_ok);
        X64Asm::new(&mut self.buf).mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        let _ = dlbl;
        self.store_gp(dst, SCR0);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_call_prop(
        &mut self,
        dst: ValId,
        obj: ValId,
        atom: u16,
        ic: u8,
        args: &[ValId],
        dst_bc_reg: u8,
        bc_pc: u32,
        post_pc: u32,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, obj);
        X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rr(Gpr::Rdx, SCR0);
            a.mov_ri32(Gpr::Rcx, atom as i32);
            a.mov_rm64(Gpr::R8, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::R8, Gpr::R8, FM_OFF_ICS as i32);
            a.add_ri32(Gpr::R8, (ic as i32) * (SIZE_PIC4 as i32));
            a.lea(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::CompactGetById);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, 1);
            a.jcc(Cc::Ne, dlbl);
        }
        if let Some(&a0) = args.first() {
            self.load_gp(SCR0, a0);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
        } else {
            X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
        }
        if let Some(&a1) = args.get(1) {
            self.load_gp(SCR0, a1);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
        } else {
            X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.push(SCR0);
            a.mov_ri64(SCR0, dst_bc_reg as u64);
            a.push(SCR0);
            a.mov_ri64(SCR0, args.len() as u64);
            a.push(SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 24);
            a.push(SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.push(SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.push(SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_FP);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
            a.mov_ri32(Gpr::Rcx, bc_pc as i32);
            a.mov_ri32(Gpr::R8, post_pc as i32);
            a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::CompactCallRegNoleaf);
        X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 48);
        self.emit_restore_alloc_caller_gprs();
        let lbl_ok = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_ok);
        }
        self.emit_epilogue_return_eax();
        self.buf.bind(lbl_ok);
        X64Asm::new(&mut self.buf).mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_get_length(&mut self, dst: ValId, obj: ValId, deopt: u32) {
        let lbl_arr = self.buf.new_label();
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, obj);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_arr);
            a.mov32_rr(SCR0, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 4);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_arr);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR0);
            a.movzx_rm8_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.cmp32_ri(SCR1, CELL_ARRAY as i32);
            let lbl_ta = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_ta);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            a.buf.bind(lbl_ta);
            a.cmp32_ri(SCR1, CELL_TYPED_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowGetLength);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_get_by_id(&mut self, dst: ValId, obj: Option<ValId>, atom: u16, ic: u8, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        if let Some(ov) = obj {
            self.load_gp(SCR0, ov);
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            if obj.is_none() {
                a.mov_rm32(SCR0, R_VM, VM_OFF_GLOBAL_OBJ as i32);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.or_rr(SCR0, SCR1);
            }
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rr(Gpr::Rdx, SCR0);
            a.mov_ri32(Gpr::Rcx, atom as i32);
            a.mov_rm64(Gpr::R8, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::R8, Gpr::R8, FM_OFF_ICS as i32);
            a.add_ri32(Gpr::R8, (ic as i32) * (SIZE_PIC4 as i32));
            a.lea(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::CompactGetById);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, 1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_put_by_id(&mut self, obj: ValId, val: ValId, atom: u16, ic: u8, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rr(Gpr::Rcx, SCR2);
            a.mov_rr(Gpr::Rdx, SCR0);
            a.mov_ri32(Gpr::R8, atom as i32);
            a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::R9, Gpr::R9, FM_OFF_ICS as i32);
            a.add_ri32(Gpr::R9, (ic as i32) * (SIZE_PIC4 as i32));
        }
        self.emit_call_helper(JitHelperId::CompactPutById);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, dlbl);
        }
    }

    /// Fast inline nursery bump for `NewObjectWithBuffer(tid)` matching `inline_new_object_buf_fast`
    /// (`dispatch_abi.h:1367`). Slow path (unready template, `gc_stress`, or nursery full) lives in
    /// `farcode` and calls `ibex_slow_new_object_buf(vm, tid)`.
    pub(super) fn emit_alloc_obj_buf(&mut self, dst: ValId, tid: u16, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Check `!vm->gc_stress`
            a.movzx_rm8(SCR0, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            // SCR2 = te = &vm->obj_tmpls[tid] (`SIZE_OBJ_TMPL == 24`)
            a.mov_rm64(SCR2, R_VM, VM_OFF_OBJ_TMPLS as i32);
            a.add_ri32(SCR2, (tid as i32) * (SIZE_OBJ_TMPL as i32));
            // Check `te->ready != 0`
            a.mov_rm32(SCR0, SCR2, OTMPL_OFF_READY as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, lbl_slow);
            // `off = vm->nursery_ptr`, `new_ptr = off + te->alloc_bytes`, check `new_ptr <= vm->nursery_end`
            a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32); // SCR0 = off (zero-extended 64b)
            a.mov_rm32(SCR1, SCR2, OTMPL_OFF_ALLOC_BYTES as i32);
            a.add32_rr(SCR1, SCR0); // SCR1 = new_ptr
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::A, lbl_slow);
            // Bump `vm->nursery_ptr = new_ptr`
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR1);
            // SCR3 = p = cage + off
            a.lea_sib(SCR3, R_CAGE, SCR0, 1, 0);
            // Header + metadata:
            // [p + 0]  = CELL_OBJECT | (icap << 16)
            // [p + 4]  = te->shape_id
            // [p + 8]  = 0 (overflow)
            // [p + 12] = vm->object_proto
            a.movzx_rm16(Gpr::Rdi, SCR2, OTMPL_OFF_INLINE_CAP as i32); // Rdi = icap
            a.mov32_rr(SCR1, Gpr::Rdi);
            a.shl32_imm(SCR1, 16);
            a.add_ri32(SCR1, CELL_OBJECT as i32);
            a.mov_mr32(SCR3, 0, SCR1);
            a.mov_rm32(SCR1, SCR2, OTMPL_OFF_SHAPE_ID as i32);
            a.mov_mr32(SCR3, 4, SCR1);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, OBJ_OFF_OVERFLOW as i32, SCR1);
            a.mov_rm32(SCR1, R_VM, VM_OFF_OBJECT_PROTO as i32);
            a.mov_mr32(SCR3, OBJ_OFF_PROTO as i32, SCR1);
            // Copy `icap` 4-byte template slots from `te->slots` into `p + 16`:
            // SCR2 = te->slots, Rdi = icap (fast path for common icap == 4, general loop otherwise!)
            a.mov_rm64(SCR2, SCR2, OTMPL_OFF_SLOTS as i32);
            let lbl_loop_check = a.buf.new_label();
            let lbl_finish_tag = a.buf.new_label();
            a.cmp32_ri(Gpr::Rdi, 4);
            a.jcc(Cc::Ne, lbl_loop_check);
            a.mov_rm64(SCR1, SCR2, 0);
            a.mov_mr64(SCR3, OBJ_OFF_SLOTS as i32, SCR1);
            a.mov_rm64(SCR1, SCR2, 8);
            a.mov_mr64(SCR3, (OBJ_OFF_SLOTS + 8) as i32, SCR1);
            a.jmp(lbl_finish_tag);

            a.buf.bind(lbl_loop_check);
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::E, lbl_finish_tag);
            let lbl_copy = a.buf.new_label();
            a.buf.bind(lbl_copy);
            a.sub_ri32(Gpr::Rdi, 1);
            a.mov_rm32_sib(SCR1, SCR2, Gpr::Rdi, 4, 0);
            a.mov_mr32_sib(SCR3, Gpr::Rdi, 4, OBJ_OFF_SLOTS as i32, SCR1);
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_copy);

            a.buf.bind(lbl_finish_tag);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_ri32(Gpr::Rsi, tid as i32);
        }
        self.emit_call_helper(JitHelperId::SlowNewObjectBuf);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_alloc_helper(&mut self, dst: ValId, arg_u32: u32, helper: JitHelperId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_ri32(Gpr::Rsi, arg_u32 as i32);
        }
        self.emit_call_helper(helper);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
        }
        self.store_gp(dst, Gpr::Rax);
    }

    pub(super) fn emit_tagged_strict_eq(&mut self, dst: ValId, va: ValId, vb: ValId, is_neq: bool) {
        self.load_gp(SCR0, va);
        self.load_gp(SCR1, vb);
        let lbl_num = self.buf.new_label();
        let lbl_slow = self.buf.new_label();
        let lbl_true = self.buf.new_label();
        let lbl_false = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri64(SCR2, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR0, SCR2);
            let lbl_not_both_num = a.buf.new_label();
            a.jcc(Cc::Ae, lbl_not_both_num);
            a.cmp_rr(SCR1, SCR2);
            a.jcc(Cc::B, lbl_num);
            a.buf.bind(lbl_not_both_num);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::E, lbl_true);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR3);
            a.mov_rr(Gpr::Rdi, SCR1);
            a.and_rr(Gpr::Rdi, SCR3);
            a.cmp_rr(SCR2, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_false);
            a.mov_ri64(SCR3, VAL_PTAG_STRING);
            a.cmp_rr(SCR2, SCR3);
            a.jcc(Cc::E, lbl_slow);
            a.mov_ri64(SCR3, VAL_PTAG_BIGINT);
            a.cmp_rr(SCR2, SCR3);
            a.jcc(Cc::E, lbl_slow);
            a.jmp(lbl_false);

            a.buf.bind(lbl_num);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.movq_xmm_gpr(F_SCR1, SCR1);
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::P, lbl_false);
            a.jcc(Cc::E, lbl_true);
            a.jmp(lbl_false);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdx, SCR1);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowStrictEq);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, lbl_true);
            a.jmp(lbl_false);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_true);
        X64Asm::new(&mut self.buf).mov_ri32(SCR0, i32::from(!is_neq));
        X64Asm::new(&mut self.buf).jmp(lbl_done);
        self.buf.bind(lbl_false);
        X64Asm::new(&mut self.buf).mov_ri32(SCR0, i32::from(is_neq));
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_tagged_is_typeof(&mut self, dst: ValId, val: ValId, tag: u8) {
        use ibex_bc::spec::*;
        let negate = (tag & TYPEOF_TAG_NEGATE) != 0;
        let base_tag = tag & !TYPEOF_TAG_NEGATE;
        self.load_gp(SCR0, val);
        let mut a = X64Asm::new(&mut self.buf);
        match base_tag {
            TYPEOF_TAG_NUMBER => {
                a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ae } else { Cc::B }, SCR0);
            }
            TYPEOF_TAG_UNDEFINED => {
                a.mov_ri64(SCR1, VAL_ETAG_UNDEFINED);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_BOOLEAN => {
                a.mov_ri64(SCR1, !1u64);
                a.and_rr(SCR0, SCR1);
                a.mov_ri64(SCR1, VAL_ETAG_FALSE);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_STRING => {
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR0, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_STRING);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_BIGINT => {
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR0, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_BIGINT);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_SYMBOL => {
                a.mov_ri64(SCR1, ibex_value::value_core::ETAG_MASK);
                a.and_rr(SCR0, SCR1);
                a.mov_ri64(SCR1, ibex_value::value_core::ETAG_SYMBOL);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_IS_OBJECT => {
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR0, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if negate { Cc::Ne } else { Cc::E }, SCR0);
            }
            TYPEOF_TAG_FUNCTION | TYPEOF_TAG_OBJECT => {
                let lbl_match = a.buf.new_label();
                let lbl_nomatch = a.buf.new_label();
                let lbl_done = a.buf.new_label();
                if base_tag == TYPEOF_TAG_OBJECT {
                    a.mov_ri64(SCR1, VAL_ETAG_NULL);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::E, lbl_match);
                }
                a.mov_rr(SCR2, SCR0);
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR2, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::Ne, lbl_nomatch);
                a.mov32_rr(SCR2, SCR0);
                a.movzx_rm8_sib(SCR1, R_CAGE, SCR2, 1, 0);
                a.cmp32_ri(SCR1, CELL_CLOSURE as i32);
                let lbl_is_fn = a.buf.new_label();
                a.jcc(Cc::E, lbl_is_fn);
                a.cmp32_ri(SCR1, CELL_NATIVE_FN as i32);
                a.jcc(Cc::E, lbl_is_fn);
                if base_tag == TYPEOF_TAG_OBJECT {
                    a.jmp(lbl_match);
                } else {
                    a.jmp(lbl_nomatch);
                }
                a.buf.bind(lbl_is_fn);
                if base_tag == TYPEOF_TAG_FUNCTION {
                    a.jmp(lbl_match);
                } else {
                    a.jmp(lbl_nomatch);
                }
                a.buf.bind(lbl_match);
                a.mov_ri32(SCR0, i32::from(!negate));
                a.jmp(lbl_done);
                a.buf.bind(lbl_nomatch);
                a.mov_ri32(SCR0, i32::from(negate));
                a.buf.bind(lbl_done);
            }
            _ => a.xor32_rr(SCR0, SCR0),
        }
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_tagged_add(&mut self, dst: ValId, va: ValId, vb: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, va);
        self.load_gp(SCR1, vb);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri64(SCR2, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR0, SCR2);
            a.jcc(Cc::Ae, lbl_slow);
            a.cmp_rr(SCR1, SCR2);
            a.jcc(Cc::Ae, lbl_slow);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.movq_xmm_gpr(F_SCR1, SCR1);
            a.addsd(F_SCR0, F_SCR1);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.cmp_rr(SCR0, SCR2);
            a.jcc(Cc::B, lbl_done);
            a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR1);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowAdd);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }
}
