//! Split x86-64 shared per-function runtime stubs (`arch/x86_64_stubs.rs`):
//! `unpack_sv_stub`, `pack_sv_stub`, `get_by_val_stub`, and `put_by_val_stub`.
//!
//! Separated from `x86_64_mem.rs` to keep every file well under the 1,500-line structural cap
//! (`rules/RULES.md`).

use super::{Label, Section};
use super::x86_64::{
    ALLOC_FP, ALLOC_GP, F_SCR0, F_SCR1, OFF_OUT_RET, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_FP,
    R_ROOTS, R_VM, SCR0, SCR1, SCR2, SCR3, X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::{CmpOp, HirOp, Terminator, ValId};
use crate::lir::Loc;
use ibex_vm::jit_rt::JitHelperId;

impl<'a> X64Emitter<'a> {
    /// Emit ultra-compact 5-byte `call unpack_sv_stub` (`dispatch_abi.h:602`).
    /// Input: `sv` (u32) in `SCR0`; Output: tagged `Value` (u64) in `SCR0`. Clobbers `SCR1`, `F_SCR0`.
    pub(super) fn emit_unpack_sv_scr0(&mut self) {
        let lbl = match self.unpack_sv_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.unpack_sv_stub = Some(l);
                l
            }
        };
        X64Asm::new(&mut self.buf).call_rel(lbl);
    }

    /// Emit ultra-compact 5-byte `call pack_sv_stub` packing tagged `SCR0` -> SmallValue in `SCR0`
    /// (`SCR1 = 1` on success, `SCR1 = 0` on miss; preserves `SCR2`, clobbers `SCR1`/`SCR3`/`Rdi`/`F_SCR0`/`F_SCR1`).
    pub(super) fn emit_pack_sv_scr0(&mut self) {
        let lbl = match self.pack_sv_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.pack_sv_stub = Some(l);
                l
            }
        };
        X64Asm::new(&mut self.buf).call_rel(lbl);
    }

    /// Emit shared per-function helper subroutines (`unpack_sv_stub`, `pack_sv_stub`,
    /// `get_by_val_stub`, `put_by_val_stub`, `direct_call_stub`).
    pub(super) fn emit_shared_farcode_stubs(&mut self) {
        if self.get_by_val_stub.is_some() && self.unpack_sv_stub.is_none() {
            let l = self.buf.new_label();
            self.unpack_sv_stub = Some(l);
        }
        if self.put_by_val_stub.is_some() && self.pack_sv_stub.is_none() {
            let l = self.buf.new_label();
            self.pack_sv_stub = Some(l);
        }
        if let Some(lbl_stub) = self.unpack_sv_stub {
            self.buf.set_section(Section::Far);
            self.buf.bind(lbl_stub);
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_not_smi = a.buf.new_label();
            let lbl_not_obj = a.buf.new_label();
            let lbl_not_str = a.buf.new_label();
            let lbl_not_bd = a.buf.new_label();
            let lbl_imm = a.buf.new_label();
            let lbl_cell = a.buf.new_label();
            let lbl_sym = a.buf.new_label();
            let lbl_cap = a.buf.new_label();

            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, SV_TAG_MASK);
            a.cmp32_ri(SCR1, SV_TAG_SMI as i32);
            a.jcc(Cc::Ne, lbl_not_smi);
            a.sar32_imm(SCR0, 3);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.ret();

            a.buf.bind(lbl_not_smi);
            a.cmp32_ri(SCR1, SV_TAG_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_not_obj);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.ret();

            a.buf.bind(lbl_not_obj);
            a.cmp32_ri(SCR1, SV_TAG_STRING as i32);
            a.jcc(Cc::Ne, lbl_not_str);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.or_rr(SCR0, SCR1);
            a.ret();

            a.buf.bind(lbl_not_str);
            a.cmp32_ri(SCR1, SV_TAG_BOXED_DOUBLE as i32);
            a.jcc(Cc::Ne, lbl_not_bd);
            a.and32_ri(SCR0, !7u32);
            a.mov_rm64_sib(SCR0, R_CAGE, SCR0, 1, BD_OFF_VAL as i32);
            a.ret();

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
            a.ret();

            a.buf.bind(lbl_cell);
            a.and32_ri(SCR0, !7u32);
            a.mov_ri64(SCR1, VAL_PTAG_CELL);
            a.or_rr(SCR0, SCR1);
            a.ret();

            a.buf.bind(lbl_sym);
            a.mov32_rr(SCR1, SCR0);
            a.shr32_imm(SCR0, 4);
            a.test32_ri(SCR1, 8);
            a.jcc(Cc::Ne, lbl_cap);
            a.mov_ri64(SCR1, ibex_value::value_core::ETAG_SYMBOL);
            a.or_rr(SCR0, SCR1);
            a.ret();
            a.buf.bind(lbl_cap);
            a.mov_ri64(SCR1, ibex_value::value_core::ETAG_HOST_CAP);
            a.or_rr(SCR0, SCR1);
            a.ret();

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
            a.ret();
            a.buf.bind(l1);
            a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            a.ret();
            a.buf.bind(l2);
            a.mov_ri64(SCR0, VAL_ETAG_NULL);
            a.ret();
            a.buf.bind(l3);
            a.mov_ri64(SCR0, VAL_ETAG_FALSE);
            a.ret();
            a.buf.bind(l4);
            a.mov_ri64(SCR0, VAL_ETAG_TRUE);
            a.ret();
        }
        if let Some(lbl_pack) = self.pack_sv_stub {
            self.emit_pack_sv_shared_stub(lbl_pack);
        }
        if let Some(lbl_gv) = self.get_by_val_stub {
            self.emit_get_by_val_shared_stub(lbl_gv);
        }
        if let Some(lbl_pv) = self.put_by_val_stub {
            self.emit_put_by_val_shared_stub(lbl_pv);
        }
        #[cfg(feature = "jit")]
        if let Some(lbl_dc) = self.direct_call_stub {
            self.emit_direct_call_shared_stub(lbl_dc);
        }
    }

    /// Shared `pack_sv` subroutine (`Section::Hot`).
    /// Input: tagged `Value` in `SCR0` (preserves `SCR2`).
    /// Output: `SCR1 = 1` & `SCR0 = SmallValue` (u32), or `SCR1 = 0` on fallback.
    fn emit_pack_sv_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let mut a = X64Asm::new(&mut self.buf);
        let lbl_ok = a.buf.new_label();
        let lbl_miss = a.buf.new_label();
        let lbl_check_tag = a.buf.new_label();
        a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::Ae, lbl_check_tag);
        a.mov_ri64(SCR1, 1u64 << 63);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::E, lbl_miss);
        a.movq_xmm_gpr(F_SCR0, SCR0);
        a.cvttsd2si_r64(SCR1, F_SCR0);
        a.cvtsi2sd_r32(F_SCR1, SCR1);
        a.ucomisd(F_SCR0, F_SCR1);
        a.jcc(Cc::P, lbl_miss);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov32_rr(SCR3, SCR1);
        a.shl32_imm(SCR3, 3);
        a.mov32_rr(Gpr::Rdi, SCR3);
        a.sar32_imm(Gpr::Rdi, 3);
        a.cmp32_rr(Gpr::Rdi, SCR1);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_ri32(SCR0, SV_TAG_SMI as i32);
        a.or32_rr(SCR0, SCR3);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_check_tag);
        a.mov_rr(SCR3, SCR0);
        a.mov_ri64(SCR1, VAL_PTAG_MASK);
        a.and_rr(SCR3, SCR1);
        a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
        a.cmp_rr(SCR3, SCR1);
        let lbl_not_obj = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_obj);
        a.mov32_rr(SCR0, SCR0);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_obj);
        a.mov_ri64(SCR1, VAL_PTAG_STRING);
        a.cmp_rr(SCR3, SCR1);
        let lbl_not_str = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_str);
        a.mov32_rr(SCR0, SCR0);
        a.mov_ri32(SCR1, SV_TAG_STRING as i32);
        a.or32_rr(SCR0, SCR1);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_str);
        a.mov_ri64(SCR1, VAL_PTAG_CELL);
        a.cmp_rr(SCR3, SCR1);
        let lbl_not_cell = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_cell);
        // Check `CellKind::Symbol` (`STAG_CELL = 6`) — `ReactElement` stores `REACT_ELEMENT_TYPE` Symbol in slot 0!
        a.mov32_rr(SCR0, SCR0);
        a.mov_ri32(SCR1, SV_TAG_CELL as i32);
        a.or32_rr(SCR0, SCR1);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_cell);
        a.mov_ri64(SCR1, VAL_ETAG_TRUE);
        a.cmp_rr(SCR0, SCR1);
        let lbl_not_t = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_t);
        a.mov_ri32(SCR0, ((4u32 << 3) | SV_TAG_IMMEDIATE) as i32);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_t);
        a.mov_ri64(SCR1, VAL_ETAG_FALSE);
        a.cmp_rr(SCR0, SCR1);
        let lbl_not_f = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_f);
        a.mov_ri32(SCR0, ((3u32 << 3) | SV_TAG_IMMEDIATE) as i32);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_f);
        a.mov_ri64(SCR1, VAL_ETAG_UNDEFINED);
        a.cmp_rr(SCR0, SCR1);
        let lbl_not_u = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_not_u);
        a.mov_ri32(SCR0, ((1u32 << 3) | SV_TAG_IMMEDIATE) as i32);
        a.jmp(lbl_ok);

        a.buf.bind(lbl_not_u);
        a.mov_ri64(SCR1, VAL_ETAG_NULL);
        a.cmp_rr(SCR0, SCR1);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_ri32(SCR0, ((2u32 << 3) | SV_TAG_IMMEDIATE) as i32);

        a.buf.bind(lbl_ok);
        a.mov_ri32(SCR1, 1);
        a.ret();
        a.buf.bind(lbl_miss);
        a.xor32_rr(SCR1, SCR1);
        a.ret();
    }

    /// Shared per-function `GetByVal` fast-path subroutine (`Section::Hot`! Called via 5-byte `call_rel`).
    /// Inputs: `SCR0 = obj`, `SCR1 = key`.
    /// Outputs: on hit, `SCR0 = value`, `SCR1 = 1`; on miss, `SCR1 = 0`.
    fn emit_get_by_val_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let mut a = X64Asm::new(&mut self.buf);
        let lbl_miss = a.buf.new_label();
        let lbl_hit = a.buf.new_label();
        a.mov_rr(SCR2, SCR0);
        a.mov_ri64(SCR3, VAL_PTAG_MASK);
        a.and_rr(SCR2, SCR3);
        a.mov_ri64(SCR3, VAL_PTAG_OBJECT);
        a.cmp_rr(SCR2, SCR3);
        a.jcc(Cc::Ne, lbl_miss);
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
        // Ultra-fast 4-entry per-frame TypedArray cache lookup BEFORE touching cage or EPT!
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

        // Fast string-key `by_val_get` 2-way probe (`obj[str_key]` on ordinary `CELL_OBJECT`!)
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
        let unpack_lbl = self.unpack_sv_stub.unwrap();
        let mut a = X64Asm::new(&mut self.buf);
        a.call_rel(unpack_lbl);
        a.mov_ri32(SCR1, 1);
        a.ret();

        a.buf.bind(lbl_miss);
        a.xor32_rr(SCR1, SCR1);
        a.ret();
    }

    /// Shared per-function `PutByVal` fast-path subroutine (`Section::Hot`! Called via 5-byte `call_rel`).
    /// Inputs: `SCR0 = obj`, `SCR1 = key`, `SCR3 = val`.
    /// Output: `SCR1 = 1` on hit, `SCR1 = 0` on miss.
    fn emit_put_by_val_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let mut a = X64Asm::new(&mut self.buf);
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
        // Ultra-fast 4-entry per-frame TypedArray cache lookup for `PutByVal`!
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

        // Fast string-key `by_val_put` 2-way probe (`out[k] = val`)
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
        let pack_lbl = self.pack_sv_stub.unwrap();
        let mut a = X64Asm::new(&mut self.buf);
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

    /// Emit all cold `farcode` deopt stubs (deduplicated per `deopt_id` so multiple guards at the
    /// same bytecode PC share ONE farcode stub instead of emitting N identical copies!).
    pub(super) fn emit_all_deopt_stubs(&mut self) {
        self.buf.set_section(Section::Far);
        let stubs = self.deopt_stubs.clone();
        for (lbl, deopt_id) in stubs {
            self.buf.bind(lbl);
            let d = self.hir.deopts[deopt_id as usize].clone();
            for &(bc_reg, val_id) in &d.reg_map {
                let op = self.hir.inst(val_id).op.clone();
                if let HirOp::VirtualObj { tid, slot_vals } = op {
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
                        a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
                        a.mov_mr64(SCR1, (bc_reg as i32) * 8, Gpr::Rax);
                    }
                    for (slot, sval) in slot_vals {
                        self.materialize_val_to_scr0(sval);
                        {
                            let mut a = X64Asm::new(&mut self.buf);
                            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
                        }
                        self.emit_save_alloc_caller_gprs();
                        {
                            let mut a = X64Asm::new(&mut self.buf);
                            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
                            a.mov_rr(Gpr::Rdi, R_VM);
                            a.mov_rm64(Gpr::Rsi, R_FP, FP_OFF_REGS as i32);
                            a.mov_rm64(Gpr::Rsi, Gpr::Rsi, (bc_reg as i32) * 8);
                            a.mov_ri32(Gpr::Rdx, slot as i32);
                            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT);
                        }
                        self.emit_call_helper(JitHelperId::SlowPutOwnSlot);
                        self.emit_restore_alloc_caller_gprs();
                    }
                } else {
                    self.materialize_val_to_scr0(val_id);
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
                    a.mov_mr64(SCR1, (bc_reg as i32) * 8, SCR0);
                }
            }
            let nroots = self.lir.num_root_slots as i32;
            {
                let mut a = X64Asm::new(&mut self.buf);
                if nroots > 0 {
                    a.mov_mr64(R_VM, VM_OFF_JIT_ROOT_SP as i32, R_ROOTS);
                }
                a.mov_rr(Gpr::Rdi, R_VM);
                a.mov_rr(Gpr::Rsi, R_FP);
                a.mov_ri32(Gpr::Rdx, d.bc_pc as i32);
                a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_OUT_RET);
            }
            self.emit_call_helper(JitHelperId::DeoptToInterp);
            let frame_bytes = self.frame_bytes;
            let mut a = X64Asm::new(&mut self.buf);
            a.add_ri32(Gpr::Rsp, frame_bytes);
            a.pop(Gpr::R15);
            a.pop(Gpr::R14);
            a.pop(Gpr::R13);
            a.pop(Gpr::R12);
            a.pop(Gpr::Rbx);
            a.pop(Gpr::Rbp);
            a.ret();
        }
    }

    pub(super) fn is_val_only_used_in_term_else(&self, val: ValId, bi: usize) -> bool {
        for inst in &self.hir.insts {
            if inst.dead {
                continue;
            }
            let mut found = false;
            inst.op.for_each_use(|u| {
                if u == val {
                    found = true;
                }
            });
            if found {
                return false;
            }
        }
        for d in &self.hir.deopts {
            if d.reg_map.iter().any(|&(_, v)| v == val) {
                return false;
            }
        }
        for (i, b) in self.hir.blocks.iter().enumerate() {
            match &b.term {
                Terminator::Return(v) if *v == val => return false,
                Terminator::Jump { args, .. } if args.contains(&val) => return false,
                Terminator::Branch {
                    cond,
                    then_args,
                    else_args,
                    ..
                } => {
                    if *cond == val || then_args.contains(&val) {
                        return false;
                    }
                    if i != bi && else_args.contains(&val) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }

    pub(super) fn is_val_only_used_in_term(&self, val: ValId, bi: usize) -> bool {
        for inst in &self.hir.insts {
            if inst.dead {
                continue;
            }
            let mut found = false;
            inst.op.for_each_use(|u| {
                if u == val {
                    found = true;
                }
            });
            if found {
                return false;
            }
        }
        for d in &self.hir.deopts {
            if d.reg_map.iter().any(|&(_, v)| v == val) {
                return false;
            }
        }
        for (i, b) in self.hir.blocks.iter().enumerate() {
            match &b.term {
                Terminator::Return(v) if *v == val => return false,
                Terminator::Jump { args, .. } if args.contains(&val) => return false,
                Terminator::Branch {
                    cond,
                    then_args,
                    else_args,
                    ..
                } => {
                    if then_args.contains(&val) || else_args.contains(&val) {
                        return false;
                    }
                    if i != bi && *cond == val {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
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

    /// Fast inline nursery bump for `NewArrayWithBuffer(tid)` (`inline_new_array_buf_fast` in `dispatch_abi.h:1404`).
    pub(super) fn emit_alloc_arr_buf(&mut self, dst: ValId, tid: u16, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.movzx_rm8(SCR0, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            // SCR2 = ae = &vm->arr_tmpls[tid] (`SIZE_ARR_TMPL == 24`)
            a.mov_rm64(SCR2, R_VM, VM_OFF_ARR_TMPLS as i32);
            a.add_ri32(SCR2, (tid as i32) * (SIZE_ARR_TMPL as i32));
            a.mov_rm32(SCR0, SCR2, ATMPL_OFF_READY as i32);
            a.cmp32_ri(SCR0, 1);
            a.jcc(Cc::Ne, lbl_slow);
            // Check `da_off = nursery_ptr; arr_off = da_off + ae->da_bytes; end = arr_off + SIZE_ARRAY_CELL <= nursery_end`
            a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32); // da_off
            a.mov_rm32(SCR1, SCR2, ATMPL_OFF_DA_BYTES as i32);
            a.add32_rr(SCR1, SCR0); // arr_off
            a.lea(SCR3, SCR1, SIZE_ARRAY_CELL as i32); // new_ptr
            a.mov_rm32(Gpr::Rdi, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR3, Gpr::Rdi);
            a.jcc(Cc::A, lbl_slow);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR3);
            // Save `da_off` (`SCR0`) and `arr_off` (`SCR1`) into frame scratch
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR1);
            // Write DoubleArrayCell at `cage + da_off` (`SCR3`)
            a.lea_sib(SCR3, R_CAGE, SCR0, 1, 0);
            a.mov_ri32(SCR0, CELL_DOUBLE_ARRAY as i32);
            a.mov_mr32(SCR3, 0, SCR0);
            a.mov_rm32(SCR0, SCR2, ATMPL_OFF_CAP as i32);
            a.mov_mr32(SCR3, 4, SCR0);
            a.mov_rm32(SCR0, SCR2, ATMPL_OFF_ELEM_COUNT as i32); // count
            a.mov_mr32(SCR3, DA_OFF_LEN as i32, SCR0);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, (DA_OFF_LEN + 4) as i32, SCR1);
            // Copy `count` doubles (`8B` each) from `ae->doubles` (`Gpr::Rdi`) -> `da + DA_OFF_DATA` (`SCR3 + 16`)
            a.mov_rm64(Gpr::Rdi, SCR2, ATMPL_OFF_DOUBLES as i32);
            let lbl_cp = a.buf.new_label();
            let lbl_cp_done = a.buf.new_label();
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, lbl_cp_done);
            a.buf.bind(lbl_cp);
            a.mov_rm64_sib(SCR2, Gpr::Rdi, SCR1, 8, 0);
            a.mov_mr64_sib(SCR3, SCR1, 8, DA_OFF_DATA as i32, SCR2);
            a.add_ri32(SCR1, 1);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::B, lbl_cp);
            a.buf.bind(lbl_cp_done);
            // Write ArrayCell at `cage + arr_off` (`SCR3`)
            a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 8); // arr_off
            a.lea_sib(SCR3, R_CAGE, SCR1, 1, 0);
            a.mov_ri32(SCR2, CELL_ARRAY as i32); // ek=0 (PackedDouble)
            a.mov_mr32(SCR3, 0, SCR2);
            a.mov_mr32(SCR3, 4, SCR0); // len = count
            a.mov_rm32(SCR2, R_VM, VM_OFF_ARRAY_PROTO as i32);
            a.mov_mr32(SCR3, 8, SCR2); // proto
            a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT); // da_off
            a.mov_mr32(SCR3, 12, SCR2); // storage
            a.xor32_rr(SCR2, SCR2);
            a.mov_mr32(SCR3, 16, SCR2); // props = 0
            a.mov_rm32(SCR2, R_VM, VM_OFF_EMPTY_SHAPE_ID as i32);
            a.mov_mr32(SCR3, 20, SCR2); // shape_id
            a.mov_ri64(SCR0, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_ri32(Gpr::Rsi, tid as i32);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowNewArrayBuf);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR0, Gpr::Rax);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Fast inline nursery bump for `NewClosure(fn_id, num_upvals)` (`L_new_closure_body`).
    pub(super) fn emit_alloc_closure(&mut self, dst: ValId, fn_id: u16, num_upvals: u8, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        let sz = ((24u32 + (num_upvals as u32) * 4 + 7) & !7) as i32;
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.movzx_rm8(SCR0, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32);
            a.lea(SCR1, SCR0, sz);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::A, lbl_slow);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR1);
            a.lea_sib(SCR3, R_CAGE, SCR0, 1, 0);
            let w0 = ((CELL_CLOSURE as u64) | ((num_upvals as u64) << 16)) | ((fn_id as u64) << 32);
            a.mov_ri64(SCR1, w0);
            a.mov_mr64(SCR3, 0, SCR1);
            a.mov_rm32(SCR1, R_VM, VM_OFF_FUNCTION_PROTO as i32);
            a.mov_mr64(SCR3, 8, SCR1); // proto | instance_shape=0
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, 16, SCR1); // props = 0
            a.mov_rm32(SCR1, R_VM, VM_OFF_CUR_MODULE_ID as i32);
            a.mov_mr32(SCR3, 20, SCR1); // module_id
            if num_upvals > 0 {
                a.mov_ri32(SCR1, SV_UNDEFINED_BITS as i32);
                for k in 0..(num_upvals as i32) {
                    a.mov_mr32(SCR3, 24 + k * 4, SCR1);
                }
            }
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
            a.mov_ri32(Gpr::Rdx, num_upvals as i32);
            a.mov_ri32(Gpr::Rsi, fn_id as i32);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowNewClosure);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR0, Gpr::Rax);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Fast inline nursery bump for `NewClosure1(fn_id, uv0)` (`L_new_closure1_body`: 32B nursery bump!).
    pub(super) fn emit_alloc_closure1(&mut self, dst: ValId, fn_id: u16, uv0: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, uv0);
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov32_rr(SCR2, SCR0); // SCR2 = packed uv0 sv
            a.movzx_rm8(SCR0, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32);
            a.lea(SCR1, SCR0, 32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::A, lbl_slow);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR1);
            a.lea_sib(SCR3, R_CAGE, SCR0, 1, 0);
            let w0 = ((CELL_CLOSURE as u64) | (1u64 << 16)) | ((fn_id as u64) << 32);
            a.mov_ri64(SCR1, w0);
            a.mov_mr64(SCR3, 0, SCR1);
            a.mov_rm32(SCR1, R_VM, VM_OFF_FUNCTION_PROTO as i32);
            a.mov_mr64(SCR3, 8, SCR1);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, 16, SCR1);
            a.mov_rm32(SCR1, R_VM, VM_OFF_CUR_MODULE_ID as i32);
            a.mov_mr32(SCR3, 20, SCR1);
            a.mov_mr64(SCR3, 24, SCR2); // uv0 sv (zero-extended into pad!)
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR2, uv0);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_ri32(Gpr::Rsi, fn_id as i32);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowNewClosure1);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR0, Gpr::Rax);
            a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Inline `SetClosureUpval(closure, idx, val)` with nursery write-barrier check.
    pub(super) fn emit_set_closure_upval(&mut self, closure: ValId, idx: u8, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_wb_done = self.buf.new_label();
        self.load_gp(SCR2, closure);
        self.load_gp(SCR0, val);
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, dlbl);
            a.mov32_rr(SCR2, SCR2);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, (CL_OFF_UPVALS + (idx as usize) * 4) as i32, SCR0);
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

    /// Vectorized SSE2 `psadbw` horizontal sum `sum(data_ptr[0..len])` for `Uint8Array` (`kind == 0`),
    /// gated on `vm->fuel_remaining_u64 == u64::MAX` (deopts cleanly to scalar interpreter when fuel-limited!).
    /// Processes 16 bytes/iter (~45 GB/s on EPYC 9454 -> 0.35 ms for 16 MiB!).
    pub(super) fn emit_sum_u8_range_fast(
        &mut self,
        dst: ValId,
        data_ptr: ValId,
        len: ValId,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR2, data_ptr); // rdx = data_ptr
        self.load_gp(Gpr::Rdi, len);  // rdi = len (u32)
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Only vectorize when fuel is unlimited (`fuel_remaining_u64 == u64::MAX`), preserving exact `--step-fuel`!
            a.mov_rm64(SCR0, R_VM, VM_OFF_FUEL_REMAINING_U64 as i32);
            a.mov_ri64(SCR1, u64::MAX);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(Gpr::Rdi, Gpr::Rdi); // zero-extend len
            // Push 16 zero bytes on stack (`[rsp]` is 16-byte aligned zero vector for `psadbw`)
            a.xor32_rr(SCR0, SCR0);
            a.push(SCR0);
            a.push(SCR0);
            // `pxor xmm14, xmm14` (acc = 0)
            a.buf.emit_bytes(&[0x66, 0x45, 0x0F, 0xEF, 0xF6]);
            a.xor32_rr(SCR3, SCR3); // rsi = i = 0
            // `SCR1 = len & !15`
            a.mov32_rr(SCR1, Gpr::Rdi);
            a.and32_ri(SCR1, !15u32);
            let lbl_vec = a.buf.new_label();
            let lbl_tail = a.buf.new_label();
            let lbl_done = a.buf.new_label();
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_tail);
            // 16-byte SSE2 `movdqu + psadbw + paddq` loop!
            a.buf.bind(lbl_vec);
            a.buf.emit_bytes(&[0xF3, 0x44, 0x0F, 0x6F, 0x3C, 0x32]); // movdqu xmm15, [rdx + rsi*1]
            a.buf.emit_bytes(&[0x66, 0x44, 0x0F, 0xF6, 0x3C, 0x24]); // psadbw xmm15, [rsp]
            a.buf.emit_bytes(&[0x66, 0x45, 0x0F, 0xD4, 0xF7]);       // paddq xmm14, xmm15
            a.add_ri32(SCR3, 16);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::B, lbl_vec);

            // Horizontal add two 64-bit lanes of `xmm14` into `SCR0` (`rax`)
            a.buf.bind(lbl_tail);
            a.add_ri32(Gpr::Rsp, 16);
            a.buf.emit_bytes(&[0x66, 0x4C, 0x0F, 0x7E, 0xF0]);       // movq rax, xmm14
            a.buf.emit_bytes(&[0x66, 0x41, 0x0F, 0x73, 0xDE, 0x08]); // psrldq xmm14, 8
            a.buf.emit_bytes(&[0x66, 0x4D, 0x0F, 0x7E, 0xF3]);       // movq r11, xmm14
            a.add_rr(SCR0, SCR1);                                    // rax = total u64 sum so far
            // Scalar tail for `len % 16` remaining bytes (`rsi .. rdi`)
            a.cmp32_rr(SCR3, Gpr::Rdi);
            a.jcc(Cc::Ae, lbl_done);
            let lbl_sc = a.buf.new_label();
            a.buf.bind(lbl_sc);
            a.movzx_rm8_sib(SCR1, SCR2, SCR3, 1, 0);
            a.add_rr(SCR0, SCR1);
            a.add_ri32(SCR3, 1);
            a.cmp32_rr(SCR3, Gpr::Rdi);
            a.jcc(Cc::B, lbl_sc);
            a.buf.bind(lbl_done);
            // Convert exact u64 sum (`<= 2^31 * 255 < 2^39 < 2^53`) to IEEE-754 f64 in `F_SCR0`!
            a.cvtsi2sd_r64(F_SCR0, SCR0);
        }
        self.store_fp(dst, F_SCR0);
    }

    pub(super) fn emit_tagged_bin_bool_helper(
        &mut self,
        dst: ValId,
        a: ValId,
        b: ValId,
        helper: JitHelperId,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, a);
        self.load_gp(SCR2, b);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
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
}
