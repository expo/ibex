//! Split x86-64 memory, object, array, TypedArray, and call-dispatch codegen helpers
//! (`arch/x86_64_mem.rs`), keeping `arch/x86_64.rs` and `arch/x86_64_mem.rs` well under
//! the 1,500-line structural cap (`rules/RULES.md`).

use super::Section;
use super::x86_64::{
    ALLOC_FP, ALLOC_GP, F_SCR0, OFF_FM_PTR, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0,
    SCR1, SCR2, SCR3, X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::ValId;
use crate::lir::Loc;
use ibex_vm::jit_rt::JitHelperId;

impl<'a> X64Emitter<'a> {
    pub(super) fn emit_guard_inline_ascii_str(&mut self, dst: ValId, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.and32_ri(SCR1, 0xFF | C_FLAG_TWO_BYTE);
            let lbl_ok = a.buf.new_label();
            a.cmp32_ri(SCR1, CELL_STRING_INLINE as i32);
            a.jcc(Cc::E, lbl_ok);
            a.cmp32_ri(SCR1, CELL_STRING_EXTERNAL as i32);
            a.jcc(Cc::E, lbl_ok);
            a.cmp32_ri(SCR1, CELL_STRING_SLICE as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, STR_SLICE_OFF_PARENT as i32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR3, 1, 0);
            a.and32_ri(SCR1, 0xFF | C_FLAG_TWO_BYTE);
            a.cmp32_ri(SCR1, CELL_STRING_INLINE as i32);
            a.jcc(Cc::E, lbl_ok);
            a.cmp32_ri(SCR1, CELL_STRING_EXTERNAL as i32);
            a.jcc(Cc::Ne, dlbl);
            a.buf.bind(lbl_ok);
        }
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_guard_obj_shape(
        &mut self,
        dst: ValId,
        val: ValId,
        shape_id: u32,
        min_inline_cap: u16,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
        let lbl_ok = self.buf.new_label();
        let lbl_fn_props = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_fn_props);
            a.shr32_imm(SCR1, 16);
            a.cmp32_ri(SCR1, min_inline_cap as i32);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4);
            a.cmp32_ri(SCR1, shape_id as i32);
            a.jcc(Cc::Ne, dlbl);
        }
        // Cold `fn_props` check (`Array.isArray`, `Object.keys`, etc.) in `farcode` — zero L1i bloat on hot path!
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_fn_props);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(SCR3, CELL_NATIVE_FN as i32);
            let lbl_chk_cl = a.buf.new_label();
            a.jcc(Cc::E, lbl_chk_cl);
            a.cmp32_ri(SCR3, CELL_CLOSURE as i32);
            a.jcc(Cc::Ne, dlbl);
            a.buf.bind(lbl_chk_cl);
            a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, 16);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::E, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.shr32_imm(SCR1, 16);
            a.cmp32_ri(SCR1, min_inline_cap as i32);
            a.jcc(Cc::B, dlbl);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4);
            a.cmp32_ri(SCR1, shape_id as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_ri64(SCR0, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR2);
            a.jmp(lbl_ok);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_ok);
        self.store_gp(dst, SCR0);
    }

    /// Guard `val` is a `CELL_TYPED_ARRAY` with exact `kind` and a live valid EPT buffer,
    /// populating the 4-entry per-frame TypedArray cache (`OFF_TA_CACHE_0`) once per loop!
    /// Deopts cleanly on non-TA, wrong kind, arena handle, or detached/OOB buffer.
    pub(super) fn emit_guard_typed_array(
        &mut self,
        dst: ValId,
        val: ValId,
        kind: u8,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
        let lbl_done = self.buf.new_label();
        let lbl_verify = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            // 1. Check `PTAG_OBJECT` & `CELL_TYPED_ARRAY` & `aux == kind`
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0); // SCR2 = ta_off
            // Fast path: if already in 4-entry per-frame cache with matching `ta_off` & `kind`, DONE!
            a.mov32_rr(SCR1, SCR2);
            a.shr32_imm(SCR1, 5);
            a.and32_ri(SCR1, 3);
            a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
            a.shl32_imm(SCR1, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
            a.mov_rm32(SCR3, Gpr::Rdi, 0);
            a.cmp32_rr(SCR3, SCR2);
            a.jcc(Cc::Ne, lbl_verify);
            a.mov_rm32(SCR3, Gpr::Rdi, 4);
            a.cmp32_ri(SCR3, kind as i32);
            a.jcc(Cc::Ne, lbl_verify);
            a.jmp(lbl_done);
        }
        // Cold verify + populate per-frame TA cache in `farcode` (shrinks hot code by ~170 B per GuardTypedArray!!):
        self.buf.set_section(Section::Far);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // (`Gpr::Rdi` = cache slot, `SCR2` = ta_off)
            a.buf.bind(lbl_verify);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF);
            a.cmp32_ri(SCR3, CELL_TYPED_ARRAY as i32);
            a.jcc(Cc::Ne, dlbl);
            a.shr32_imm(SCR1, 16);
            a.cmp32_ri(SCR1, kind as i32);
            a.jcc(Cc::Ne, dlbl);
            // Resolve & validate EPT buffer
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR1, SCR3);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.mov_rm32(SCR0, R_VM, VM_OFF_EPT_LEN as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(SCR0, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(SCR0, SCR1); // SCR0 = &ept_entries[idx]
            a.shr32_imm(SCR3, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
            a.test32_rr(SCR3, SCR3);
            a.jcc(Cc::E, dlbl);
            a.shl32_imm(SCR3, 16);
            a.mov_ri32(SCR1, ibex_heap::ept_core::EPT_KIND_BUFFER as i32);
            a.or32_rr(SCR3, SCR1);
            a.mov_rm32(SCR1, SCR0, 12);
            a.and32_ri(SCR1, 0x00FF_00FF);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
            a.add_rr(SCR1, SCR3);
            a.mov_rm32(Gpr::Rdi, SCR0, 8);
            a.cmp_rr(Gpr::Rdi, SCR1);
            a.jcc(Cc::B, dlbl);
            // SCR1 = data_ptr = ept.ptr + byte_offset
            a.mov_rm64(SCR1, SCR0, 0);
            a.add_rr(SCR1, SCR3);
            // Store into 4-entry per-frame TA cache!
            a.mov32_rr(SCR0, SCR2);
            a.shr32_imm(SCR0, 5);
            a.and32_ri(SCR0, 3);
            a.lea_sib(SCR0, SCR0, SCR0, 2, 0);
            a.shl32_imm(SCR0, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR0, 1, OFF_TA_CACHE_0 - 72);
            a.mov_mr32(Gpr::Rdi, 0, SCR2); // ta_off
            a.mov_ri32(SCR3, kind as i32);
            a.mov_mr32(Gpr::Rdi, 4, SCR3); // kind
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // len
            a.mov_mr32(Gpr::Rdi, 8, SCR3);
            a.mov_mr64(Gpr::Rdi, 16, SCR1); // data_ptr
            // Re-tag `SCR0 = PTAG_OBJECT | ta_off`
            a.mov_ri64(SCR0, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR2);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Direct unboxed TypedArray element load (`ta` was guarded by `GuardTypedArray`, `idx` is unboxed `i32`!)
    /// Returns unboxed `f64` directly in `F_SCR0` (no NaN-boxing, no `call_rel`, no EPT lookup on cache hit!).
    pub(super) fn emit_load_typed_array_elem(
        &mut self,
        dst: ValId,
        ta: ValId,
        idx: ValId,
        kind: u8,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, ta);
        self.load_gp(SCR3, idx);
        let lbl_cache_miss = self.buf.new_label();
        let lbl_do_load = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR0); // ta_off
            a.mov32_rr(SCR3, SCR3); // zero-extend u32 idx
            // Fast 4-entry per-frame TA cache probe:
            a.mov32_rr(SCR1, SCR2);
            a.shr32_imm(SCR1, 5);
            a.and32_ri(SCR1, 3);
            a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
            a.shl32_imm(SCR1, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
            a.mov_rm32(SCR0, Gpr::Rdi, 0);
            a.cmp32_rr(SCR0, SCR2);
            a.jcc(Cc::Ne, lbl_cache_miss);
            a.mov_rm32(SCR0, Gpr::Rdi, 8); // len
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.mov_rm64(SCR2, Gpr::Rdi, 16); // data_ptr
            a.buf.bind(lbl_do_load);
            match kind {
                8 => {
                    // Float64Array -> unboxed f64 directly into `F_SCR0`!
                    a.mov_rm64_sib(SCR0, SCR2, SCR3, 8, 0);
                    a.movq_xmm_gpr(F_SCR0, SCR0);
                }
                5 => {
                    // Int32Array -> signed i32 -> f64
                    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
                    a.cvtsi2sd_r32(F_SCR0, SCR0);
                }
                6 => {
                    // Uint32Array -> zero-extended u64 -> f64
                    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
                    a.cvtsi2sd_r64(F_SCR0, SCR0);
                }
                0 => {
                    // Uint8Array -> zero-extended u8 -> f64
                    a.movzx_rm8_sib(SCR0, SCR2, SCR3, 1, 0);
                    a.cvtsi2sd_r32(F_SCR0, SCR0);
                }
                _ => a.jmp(dlbl),
            }
        }
        // Cold cache-refill in `farcode` (fires ONLY after `SlowBudget`/GC invalidated the 4-entry TA cache,
        // i.e. 1 in 4096 iterations!): re-resolves EPT & refills cache without deopting!
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_cache_miss);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // `SCR2 = ta_off`, `SCR3 = idx`, `Gpr::Rdi = &cache[slot]`!
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.mov_mr32(Gpr::Rdi, 8, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR0, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(SCR0, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(SCR0, SCR1);
            // Verify buffer still live (`tag_flags` gen matches!)
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.shr32_imm(SCR1, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, dlbl);
            a.shl32_imm(SCR1, 16);
            a.or32_ri(SCR1, ibex_heap::ept_core::EPT_KIND_BUFFER);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3); // save idx
            a.mov_rm32(SCR3, SCR0, 12);
            a.and32_ri(SCR3, 0x00FF_00FF);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm64(SCR1, SCR0, 0);
            a.add_rr(SCR1, SCR3);
            a.mov_mr32(Gpr::Rdi, 0, SCR2);
            a.mov_ri32(SCR0, kind as i32);
            a.mov_mr32(Gpr::Rdi, 4, SCR0);
            a.mov_mr64(Gpr::Rdi, 16, SCR1);
            a.mov_rr(SCR2, SCR1);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.jmp(lbl_do_load);
        }
        self.buf.set_section(Section::Hot);
        self.store_fp(dst, F_SCR0);
    }

    /// Direct unboxed TypedArray element store (`ta` guarded by `GuardTypedArray`, `idx` is `i32`, `val` is unboxed `f64`).
    pub(super) fn emit_store_typed_array_elem(
        &mut self,
        ta: ValId,
        idx: ValId,
        val: ValId,
        kind: u8,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_fp(F_SCR0, val);
        self.load_gp(SCR0, ta);
        self.load_gp(SCR3, idx);
        let lbl_cache_miss = self.buf.new_label();
        let lbl_do_store = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR0);
            a.mov32_rr(SCR3, SCR3);
            a.mov32_rr(SCR1, SCR2);
            a.shr32_imm(SCR1, 5);
            a.and32_ri(SCR1, 3);
            a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
            a.shl32_imm(SCR1, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
            a.mov_rm32(SCR0, Gpr::Rdi, 0);
            a.cmp32_rr(SCR0, SCR2);
            a.jcc(Cc::Ne, lbl_cache_miss);
            a.mov_rm32(SCR0, Gpr::Rdi, 8);
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.mov_rm64(SCR2, Gpr::Rdi, 16);
            a.buf.bind(lbl_do_store);
            match kind {
                8 => {
                    a.movq_gpr_xmm(SCR0, F_SCR0);
                    a.mov_mr64_sib(SCR2, SCR3, 8, 0, SCR0);
                }
                5 | 6 => {
                    a.cvttsd2si_r64(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, i64::MIN as u64);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::E, dlbl);
                    a.mov_mr32_sib(SCR2, SCR3, 4, 0, SCR0);
                }
                0 => {
                    a.cvttsd2si_r64(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, i64::MIN as u64);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::E, dlbl);
                    a.buf.emit_bytes(&[0x88, 0x04, 0x32]); // mov [rdx + rsi], al
                }
                _ => a.jmp(dlbl),
            }
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_cache_miss);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4);
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, dlbl);
            a.mov_mr32(Gpr::Rdi, 8, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR0, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(SCR0, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(SCR0, SCR1);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.shr32_imm(SCR1, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, dlbl);
            a.shl32_imm(SCR1, 16);
            a.or32_ri(SCR1, ibex_heap::ept_core::EPT_KIND_BUFFER);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
            a.mov_rm32(SCR3, SCR0, 12);
            a.and32_ri(SCR3, 0x00FF_00FF);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm64(SCR1, SCR0, 0);
            a.add_rr(SCR1, SCR3);
            a.mov_mr32(Gpr::Rdi, 0, SCR2);
            a.mov_ri32(SCR0, kind as i32);
            a.mov_mr32(Gpr::Rdi, 4, SCR0);
            a.mov_mr64(Gpr::Rdi, 16, SCR1);
            a.mov_rr(SCR2, SCR1);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.jmp(lbl_do_store);
        }
        self.buf.set_section(Section::Hot);
    }

    /// Resolve a guarded TypedArray's raw host data pointer (`ept.ptr + byte_offset`) once in a preheader!
    /// Must NEVER cross an `Effect::MAY_GC` safepoint (verified by `check_lir`).
    pub(super) fn emit_load_ta_data_ptr(&mut self, dst: ValId, ta: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, ta);
        let lbl_done = self.buf.new_label();
        let lbl_miss = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR0); // ta_off
            // Fast path: grab cached `data_ptr` from the 4-entry TA cache populated by `GuardTypedArray`!
            a.mov32_rr(SCR1, SCR2);
            a.shr32_imm(SCR1, 5);
            a.and32_ri(SCR1, 3);
            a.lea_sib(SCR1, SCR1, SCR1, 2, 0);
            a.shl32_imm(SCR1, 3);
            a.lea_sib(Gpr::Rdi, Gpr::Rbp, SCR1, 1, OFF_TA_CACHE_0 - 72);
            a.mov_rm32(SCR3, Gpr::Rdi, 0);
            a.cmp32_rr(SCR3, SCR2);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm64(SCR0, Gpr::Rdi, 16);
            // Cold EPT lookup if cache entry wasn't populated yet (in `farcode` so `LoadTaDataPtr` hot path is 12 insns!)
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.buf.bind(lbl_miss);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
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
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, TA_OFF_BYTE_OFFSET as i32);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, TA_OFF_BYTE_LEN as i32);
            a.add_rr(SCR1, SCR3);
            a.mov_rm32(Gpr::Rdi, SCR0, 8);
            a.cmp_rr(Gpr::Rdi, SCR1);
            a.jcc(Cc::B, dlbl);
            a.mov_rm64(SCR0, SCR0, 0);
            a.add_rr(SCR0, SCR3);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Ultra-tight 2-instruction direct TypedArray element load after `LoadTaDataPtr` + `GuardBounds`!
    pub(super) fn emit_load_ta_elem_fast(
        &mut self,
        dst: ValId,
        data_ptr: ValId,
        idx: ValId,
        kind: u8,
    ) {
        let dp_reg = match self.lir.val_loc[data_ptr.0 as usize] {
            Loc::GpReg(r) => ALLOC_GP[r as usize],
            _ => {
                self.load_gp(SCR2, data_ptr);
                SCR2
            }
        };
        let idx_reg = match self.lir.val_loc[idx.0 as usize] {
            Loc::GpReg(r) => {
                // Zero-extend u32 into `SCR3` (1 cycle, zero overhead if already u32!)
                let gr = ALLOC_GP[r as usize];
                X64Asm::new(&mut self.buf).mov32_rr(SCR3, gr);
                SCR3
            }
            _ => {
                self.load_gp(SCR3, idx);
                X64Asm::new(&mut self.buf).mov32_rr(SCR3, SCR3);
                SCR3
            }
        };
        let dst_xmm = match self.lir.val_loc[dst.0 as usize] {
            Loc::FpReg(r) => Some(ALLOC_FP[r as usize]),
            _ => None,
        };
        let tx = dst_xmm.unwrap_or(F_SCR0);
        {
            let mut a = X64Asm::new(&mut self.buf);
            match kind {
                8 => {
                    // Float64Array -> load directly into XMM!
                    a.mov_rm64_sib(SCR0, dp_reg, idx_reg, 8, 0);
                    a.movq_xmm_gpr(tx, SCR0);
                }
                5 => {
                    a.mov_rm32_sib(SCR0, dp_reg, idx_reg, 4, 0);
                    a.cvtsi2sd_r32(tx, SCR0);
                }
                6 => {
                    a.mov_rm32_sib(SCR0, dp_reg, idx_reg, 4, 0);
                    a.cvtsi2sd_r64(tx, SCR0);
                }
                0 => {
                    a.movzx_rm8_sib(SCR0, dp_reg, idx_reg, 1, 0);
                    a.cvtsi2sd_r32(tx, SCR0);
                }
                _ => {
                    a.xor32_rr(SCR0, SCR0);
                    a.cvtsi2sd_r32(tx, SCR0);
                }
            }
        }
        if dst_xmm.is_none() {
            self.store_fp(dst, F_SCR0);
        }
    }

    /// Ultra-tight direct TypedArray element store after `LoadTaDataPtr` + `GuardBounds`!
    pub(super) fn emit_store_ta_elem_fast(
        &mut self,
        data_ptr: ValId,
        idx: ValId,
        val: ValId,
        kind: u8,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let dp_reg = match self.lir.val_loc[data_ptr.0 as usize] {
            Loc::GpReg(r) => ALLOC_GP[r as usize],
            _ => {
                self.load_gp(SCR2, data_ptr);
                SCR2
            }
        };
        self.load_gp(SCR3, idx);
        let src_xmm = match self.lir.val_loc[val.0 as usize] {
            Loc::FpReg(r) => ALLOC_FP[r as usize],
            _ => {
                self.load_fp(F_SCR0, val);
                F_SCR0
            }
        };
        let mut a = X64Asm::new(&mut self.buf);
        a.mov32_rr(SCR3, SCR3);
        match kind {
            8 => {
                a.movq_gpr_xmm(SCR0, src_xmm);
                a.mov_mr64_sib(dp_reg, SCR3, 8, 0, SCR0);
            }
            5 | 6 => {
                a.cvttsd2si_r64(SCR0, src_xmm);
                a.mov_ri64(SCR1, i64::MIN as u64);
                a.cmp_rr(SCR0, SCR1);
                a.jcc(Cc::E, dlbl);
                a.mov_mr32_sib(dp_reg, SCR3, 4, 0, SCR0);
            }
            0 => {
                a.cvttsd2si_r64(SCR0, src_xmm);
                a.mov_ri64(SCR1, i64::MIN as u64);
                a.cmp_rr(SCR0, SCR1);
                a.jcc(Cc::E, dlbl);
                // Store `al` to `[dp_reg + SCR3]` via `mov [SCR2 + SCR3], al`
                a.mov_rr(SCR2, dp_reg);
                a.buf.emit_bytes(&[0x88, 0x04, 0x32]);
            }
            _ => a.jmp(dlbl),
        }
    }

    pub(super) fn emit_store_obj_slot(&mut self, obj: ValId, slot: u16, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_slow = self.buf.new_label();
        let lbl_wb_done = self.buf.new_label();
        self.load_gp(SCR2, obj);
        self.load_gp(SCR0, val);
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov32_rr(SCR2, SCR2);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.test32_ri(SCR1, C_FLAG_FROZEN);
            a.jcc(Cc::Ne, lbl_slow);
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

        // Cold slow path (non-SMI f64 like `Infinity`/`-Infinity`, BigInt, etc.): call `SlowPutOwnSlot`
        // directly without deopting!
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rcx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_ri32(Gpr::Rdx, slot as i32);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowPutOwnSlot);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_wb_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_wb_done);
    }

    pub(super) fn emit_get_by_val(&mut self, dst: ValId, obj: ValId, key: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let _dlbl = self.alloc_deopt_stub(deopt);
        let stub = match self.get_by_val_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.get_by_val_stub = Some(l);
                l
            }
        };
        self.load_gp(SCR0, obj);
        self.load_gp(SCR1, key);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.call_rel(stub);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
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
        let lbl_gv_miss = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_gv_miss);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
        }
        // Cold `GetByVal` miss (e.g. megamorphic string-key miss / proto lookup): call `SlowGetByVal` without deopting!
        self.buf.bind(lbl_gv_miss);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, key);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowGetByVal);
        self.emit_restore_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).mov_rr(SCR0, Gpr::Rax);
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_put_by_val(&mut self, obj: ValId, key: ValId, val: ValId, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let _dlbl = self.alloc_deopt_stub(deopt);
        let stub = match self.put_by_val_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.put_by_val_stub = Some(l);
                l
            }
        };
        self.load_gp(SCR0, obj);
        self.load_gp(SCR1, key);
        self.load_gp(SCR3, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.call_rel(stub);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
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
        let lbl_pv_miss = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_pv_miss);
            a.jmp(lbl_done);
        }
        self.buf.bind(lbl_pv_miss);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, key);
        self.load_gp(SCR3, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rcx, SCR3);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowPutByVal);
        self.emit_restore_alloc_caller_gprs();
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

    pub(super) fn emit_get_length(&mut self, dst: ValId, obj: ValId, deopt: u32) {
        let lbl_arr = self.buf.new_label();
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let _dlbl = self.alloc_deopt_stub(deopt);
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
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Compact shared-stub `GetById`/`GetGlobalById` (`5`-byte `call_rel(get_by_id_stub)` on the hot path,
    /// shrinking EVERY `GetById` site by ~260 B of hot L1i code!).
    /// `get_by_id_stub` inputs: `SCR0 = obj`, `SCR2 = ic * SIZE_PIC4`.
    /// Outputs: on hit, `SCR0 = val`, `SCR1 = 1`; on miss, `SCR1 = 0`.
    pub(super) fn emit_get_by_id(&mut self, dst: ValId, obj: Option<ValId>, atom: u16, ic: u8, deopt: u32) {
        let _dlbl = self.alloc_deopt_stub(deopt);
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let stub = match self.get_by_id_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.get_by_id_stub = Some(l);
                l
            }
        };
        if let Some(ov) = obj {
            self.load_gp(SCR0, ov);
        } else {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR0, R_VM, VM_OFF_GLOBAL_OBJ as i32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
        }
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri32(SCR2, (ic as i32) * (SIZE_PIC4 as i32));
            a.call_rel(stub);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
        }

        // Cold slow path in `farcode`: reload `ov` and invoke `CompactGetById`
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        if let Some(ov) = obj {
            self.load_gp(SCR0, ov);
        } else {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR0, R_VM, VM_OFF_GLOBAL_OBJ as i32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
        }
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
        let lbl_pic_miss = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, 1);
            a.jcc(Cc::Ne, lbl_pic_miss);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
        }
        self.buf.bind(lbl_pic_miss);
        if let Some(ov) = obj {
            self.load_gp(SCR0, ov);
        } else {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32(SCR0, R_VM, VM_OFF_GLOBAL_OBJ as i32);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR1);
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_ri32(Gpr::Rdx, atom as i32);
            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::Rcx, Gpr::Rcx, FM_OFF_ICS as i32);
            a.add_ri32(Gpr::Rcx, (ic as i32) * (SIZE_PIC4 as i32));
        }
        self.emit_call_helper(if obj.is_some() {
            JitHelperId::SlowGetById
        } else {
            JitHelperId::SlowGetGlobalById
        });
        self.emit_restore_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).mov_rr(SCR0, Gpr::Rax);
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }

    /// Compact shared-stub `PutById` (`5`-byte `call_rel(put_by_id_stub)` on the hot path!).
    /// `put_by_id_stub` inputs: `SCR0 = obj`, `SCR3 = val`, `SCR2 = ic * SIZE_PIC4`.
    /// Outputs: `SCR1 = 1` on inline hit (nursery fast-write or write-barrier done!), `SCR1 = 0` on miss.
    pub(super) fn emit_put_by_id(&mut self, obj: ValId, val: ValId, atom: u16, ic: u8, deopt: u32) {
        let _dlbl = self.alloc_deopt_stub(deopt);
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let stub = match self.put_by_id_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.put_by_id_stub = Some(l);
                l
            }
        };
        self.load_gp(SCR0, obj);
        self.load_gp(SCR3, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri32(SCR2, (ic as i32) * (SIZE_PIC4 as i32));
            a.call_rel(stub);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
        }

        // Cold slow path in `farcode`:
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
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
        let lbl_pi_miss = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_pi_miss);
            a.jmp(lbl_done);
        }
        self.buf.bind(lbl_pi_miss);
        self.load_gp(SCR0, obj);
        self.load_gp(SCR2, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_ri32(Gpr::Rcx, atom as i32);
            a.mov_rm64(Gpr::R8, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::R8, Gpr::R8, FM_OFF_ICS as i32);
            a.add_ri32(Gpr::R8, (ic as i32) * (SIZE_PIC4 as i32));
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowPutById);
        self.emit_restore_alloc_caller_gprs();
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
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

    /// Fast inline `StoreCell(cell, val)` packing SMI / Object / String / Imm directly into
    /// `UpvalCell.value` (`cage[cell_off + UPVAL_OFF_VALUE]`) + generational write barrier check,
    /// falling back to `farcode` `SlowStoreCell` for non-SMI f64 / BigInt / non-cell values!
    pub(super) fn emit_store_cell(&mut self, cell: ValId, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        self.load_gp(SCR2, cell);
        self.load_gp(SCR0, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Verify `cell` is `PTAG_CELL`
            a.mov_rr(SCR1, SCR2);
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.and_rr(SCR1, SCR3);
            a.mov_ri64(SCR3, VAL_PTAG_CELL);
            a.cmp_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR2); // cell_off
        }
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, UPVAL_OFF_VALUE as i32, SCR0);
            // Generational write barrier check on `cell_off` (`SCR2`)
            a.mov32_rr(SCR1, SCR2);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::B, lbl_done);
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
        X64Asm::new(&mut self.buf).jmp(lbl_done);

        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, cell);
        self.load_gp(SCR2, val);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowStoreCell);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, dlbl);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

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
            a.cmp32_ri(SCR3, CELL_MAP as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, COL_OFF_PROTO as i32);
            a.mov_rm32(SCR0, R_VM, VM_OFF_MAP_PROTO as i32);
            a.cmp32_rr(SCR1, SCR0);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_ri32(SCR3, C_SYNTH_SHAPE_MAP as i32);

            a.buf.bind(lbl_synth_probe);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_SHAPE_ID as i32);
            a.cmp32_rr(SCR0, SCR3);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
            a.mov32_rr(SCR3, SCR0);
            a.and32_ri(SCR3, 0xFF);
            a.jmp(lbl_check_proto);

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

    /// Shared per-function `PutById` polymorphic `Pic4` probe subroutine (`Section::Hot`).
    /// Inputs: `SCR0 = obj`, `SCR3 = val`, `SCR2 = ic * SIZE_PIC4`.
    /// Outputs: `SCR1 = 1` on inline hit (nursery write or write-barrier done!), `SCR1 = 0` on miss.
    pub(super) fn emit_put_by_id_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let lbl_miss = self.buf.new_label();
        let lbl_hit = self.buf.new_label();
        let lbl_wb = self.buf.new_label();
        let lbl_ok = self.buf.new_label();
        let pack_lbl = self.pack_sv_stub.unwrap();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR3);
            a.mov_rm64(Gpr::Rdi, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(Gpr::Rdi, Gpr::Rdi, FM_OFF_ICS as i32);
            a.add_rr(Gpr::Rdi, SCR2);

            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.mov32_rr(SCR3, SCR1);
            a.and32_ri(SCR3, 0xFF | C_FLAG_FROZEN);
            a.cmp32_ri(SCR3, CELL_OBJECT as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.shr32_imm(SCR1, 16);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4);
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

            a.buf.bind(lbl_hit);
            a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
            a.and32_ri(SCR0, 0xFF);
            a.cmp32_ri(SCR0, C_PIC_OWN_INLINE as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR3);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.call_rel(pack_lbl);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_miss);
            a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.lea_sib(Gpr::Rdi, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
            a.mov_mr32_sib(Gpr::Rdi, SCR3, 4, 0, SCR0);
            a.mov32_rr(SCR1, SCR2);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_wb);
            a.buf.bind(lbl_ok);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_miss);
            a.xor32_rr(SCR1, SCR1);
            a.ret();
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_wb);
        X64Asm::new(&mut self.buf).sub_ri32(Gpr::Rsp, 8);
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
}
