//! Position-independent VM-wide shared x86-64 runtime stub blob (`LLP 0030.001` §2.3 & `LLP 0030.002` §2.3).
//!
//! Emitted **ONCE** per VM (Arm B runtime W^X JIT slab) or **ONCE** per object file (Arm A `.text` +
//! `ibex_ssa_stubs` table installed into `VmState::jit_stubs`), replacing 3–4 KiB of duplicated
//! per-function stubs in every compiled JS function!
//!
//! ## Caller-Frame & TA-Cache Contract (Pass 2 Panel Lockstep):
//! - Shared stubs NEVER write to caller TA-cache slots (`OFF_TA_CACHE_0`) or `[rbp - 80]`!
//! - Shared stubs read only `[rbp + OFF_FM_PTR]` (read-only) and `[rbp + OFF_TMP_OUT .. -24]` scratch.
//! - Fast paths clobber ZERO allocatable GPRs (`rbx, r8, r9, r10, rcx`) and ZERO allocatable XMMs
//!   (`xmm0..xmm13`); slow C FFI paths (`SlowWriteBarrier`, `SlowStrictEq`) save/restore ALL
//!   caller-saved allocatable GPRs (`r8, r9, r10, rcx`) + XMMs (`xmm0..xmm13`) inside the shared stub
//!   and reload `R_CAGE` from `[R_VM + VM_OFF_CAGE_BASE]`!
//! - `GetByVal` / `PutByVal` receive `has_ta_cache` flag? Even cleaner: `GetByVal`/`PutByVal` probe
//!   the caller's TA cache ONLY when called from a function that has one — wait: `GetByVal`/`PutByVal`
//!   ARE listed in `uses_ta_cache` (`x86_64.rs:127-128`), so ANY function calling `JitStubId::GetByVal`
//!   or `JitStubId::PutByVal` ALWAYS has `uses_ta_cache == true` and valid `OFF_TA_CACHE_0`!
//!
//! @ref LLP 0030.001#23-shared-runtime-stub-blob-archx86_64_vm_stubsrs--unified-across-both-arm-a--arm-b — shared VM stub page

use super::x86_64::{
    ALLOC_FP, ALLOC_GP, F_SCR0, F_SCR1, OFF_FM_PTR, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_VM,
    SCR0, SCR1, SCR2, SCR3,
};
use super::x86_64_enc::{Cc, Gpr, X64Asm};
use super::{CodeBuf, Label, Section};
use crate::abi::*;
use ibex_vm::jit_rt::{JIT_STUB_COUNT, JitHelperId, JitStubId};

/// Compiled position-independent shared stub blob + byte offsets for each `JitStubId`.
pub struct SharedStubBlob {
    pub bytes: Vec<u8>,
    pub offsets: [usize; JIT_STUB_COUNT],
}

/// Emit all caller-saved allocatable regs (`r8, r9, r10, rcx` + `xmm0..xmm13`) onto the stack
/// (`32 + 112 = 144` bytes, multiple of 16, preserving 16-byte stack alignment!).
fn emit_save_all_caller_regs(a: &mut X64Asm<'_>) {
    for &gr in ALLOC_GP.iter().skip(1) {
        a.push(gr);
    }
    a.sub_ri32(Gpr::Rsp, (ALLOC_FP.len() as i32) * 8); // 14 * 8 = 112 (16B aligned)
    for (i, &xr) in ALLOC_FP.iter().enumerate() {
        a.movsd_mr(Gpr::Rsp, (i as i32) * 8, xr);
    }
}

fn emit_restore_all_caller_regs(a: &mut X64Asm<'_>) {
    for (i, &xr) in ALLOC_FP.iter().enumerate() {
        a.movsd_rm(xr, Gpr::Rsp, (i as i32) * 8);
    }
    a.add_ri32(Gpr::Rsp, (ALLOC_FP.len() as i32) * 8);
    for &gr in ALLOC_GP.iter().skip(1).rev() {
        a.pop(gr);
    }
}

fn emit_call_vm_helper_raw(a: &mut X64Asm<'_>, id: JitHelperId) {
    a.mov_rm64(Gpr::R11, R_VM, VM_OFF_JIT_HELPERS as i32);
    a.mov_rm64(Gpr::R11, Gpr::R11, ((id as usize) * 8) as i32);
    a.call_r(Gpr::R11);
    a.mov_rm64(R_CAGE, R_VM, VM_OFF_CAGE_BASE as i32);
}

/// Build the complete position-independent x86-64 shared VM stub blob (`~4 KiB`).
pub fn build_x86_64_shared_stubs() -> SharedStubBlob {
    let mut buf = CodeBuf::new();
    let lbls: [Label; JIT_STUB_COUNT] = core::array::from_fn(|_| buf.new_label());

    let l_unpack = lbls[JitStubId::UnpackSv as usize];
    let l_pack = lbls[JitStubId::PackSv as usize];
    let l_eq = lbls[JitStubId::StrictEq as usize];
    let l_sc = lbls[JitStubId::StoreCell as usize];
    let l_gi = lbls[JitStubId::GetById as usize];
    let l_pi = lbls[JitStubId::PutById as usize];
    let l_gv = lbls[JitStubId::GetByVal as usize];
    let l_pv = lbls[JitStubId::PutByVal as usize];

    emit_unpack_sv(&mut buf, l_unpack);
    emit_pack_sv(&mut buf, l_pack);
    emit_strict_eq(&mut buf, l_eq);
    emit_store_cell(&mut buf, l_sc, l_pack);
    emit_get_by_id(&mut buf, l_gi, l_unpack);
    emit_put_by_id(&mut buf, l_pi, l_pack);
    emit_get_by_val(&mut buf, l_gv, l_unpack);
    emit_put_by_val(&mut buf, l_pv, l_pack);

    let (bytes, offsets_vec) = buf
        .finish_with_labels(&lbls)
        .expect("shared x86_64 VM stub blob assembly must not fail");
    let mut offsets = [0usize; JIT_STUB_COUNT];
    offsets.copy_from_slice(&offsets_vec);
    SharedStubBlob { bytes, offsets }
}

fn align16(buf: &mut CodeBuf) {
    while (buf.cur_buf().len() & 15) != 0 {
        buf.emit_u8(0x90);
    }
}

/// `JitStubId::UnpackSv`: Input `SCR0` = `sv (u32)`. Output `SCR0` = `Value (u64)`.
fn emit_unpack_sv(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let mut a = X64Asm::new(buf);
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

/// `JitStubId::PackSv`: Input `SCR0` = `Value (u64)` (preserves `SCR2`).
/// Output `SCR1 = 1` & `SCR0 = SmallValue (u32)`, or `SCR1 = 0` on miss.
fn emit_pack_sv(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let mut a = X64Asm::new(buf);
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
    let lbl_not_null = a.buf.new_label();
    a.jcc(Cc::Ne, lbl_not_null);
    a.mov_ri32(SCR0, ((2u32 << 3) | SV_TAG_IMMEDIATE) as i32);
    a.jmp(lbl_ok);

    a.buf.bind(lbl_not_null);
    a.mov_rr(SCR3, SCR0);
    a.mov_ri64(SCR1, VAL_ETAG_MASK);
    a.and_rr(SCR3, SCR1);
    a.mov_ri64(SCR1, VAL_ETAG_SYMBOL);
    a.cmp_rr(SCR3, SCR1);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov32_rr(SCR1, SCR0);
    a.cmp32_ri(SCR1, 1 << 28);
    a.jcc(Cc::Ae, lbl_miss);
    a.shl32_imm(SCR1, 4);
    a.or32_ri(SCR1, SV_TAG_SYM_OR_CAP);
    a.mov32_rr(SCR0, SCR1);

    a.buf.bind(lbl_ok);
    a.mov_ri32(SCR1, 1);
    a.ret();
    a.buf.bind(lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.ret();
}

/// `JitStubId::StrictEq`: Inputs `SCR0 = va`, `SCR1 = vb`. Output `SCR0 = 0 | 1`.
fn emit_strict_eq(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_num = buf.new_label();
    let lbl_slow_str = buf.new_label();
    let lbl_slow = buf.new_label();
    let lbl_true = buf.new_label();
    let lbl_false = buf.new_label();
    {
        let mut a = X64Asm::new(buf);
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
        let lbl_check_bigint = a.buf.new_label();
        a.jcc(Cc::Ne, lbl_check_bigint);
        a.mov32_rr(SCR2, SCR0);
        a.mov32_rr(SCR3, SCR1);
        a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4);
        a.mov_rm32_sib(SCR0, R_CAGE, SCR3, 1, 4);
        a.cmp32_rr(Gpr::Rdi, SCR0);
        a.jcc(Cc::Ne, lbl_false);
        a.test32_rr(Gpr::Rdi, Gpr::Rdi);
        a.jcc(Cc::E, lbl_true);
        a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 0);
        a.and32_ri(SCR0, 0x00FF | C_FLAG_TWO_BYTE);
        a.cmp32_ri(SCR0, CELL_STRING_INLINE as i32);
        a.jcc(Cc::Ne, lbl_slow_str);
        a.mov_rm32_sib(SCR0, R_CAGE, SCR3, 1, 0);
        a.and32_ri(SCR0, 0x00FF | C_FLAG_TWO_BYTE);
        a.cmp32_ri(SCR0, CELL_STRING_INLINE as i32);
        a.jcc(Cc::Ne, lbl_slow_str);
        a.lea_sib(SCR2, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
        a.lea_sib(SCR3, R_CAGE, SCR3, 1, STR_INLINE_OFF_DATA as i32);
        let lbl_loop = a.buf.new_label();
        a.xor32_rr(SCR0, SCR0);
        a.buf.bind(lbl_loop);
        a.movzx_rm8_sib(SCR1, SCR2, SCR0, 1, 0);
        a.buf.emit_bytes(&[0x44, 0x38, 0x1C, 0x06]); // cmp [rsi + rax], r11b
        a.jcc(Cc::Ne, lbl_false);
        a.add_ri32(SCR0, 1);
        a.cmp32_rr(SCR0, Gpr::Rdi);
        a.jcc(Cc::B, lbl_loop);
        a.jmp(lbl_true);

        a.buf.bind(lbl_check_bigint);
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

        a.buf.bind(lbl_true);
        a.mov_ri32(SCR0, 1);
        a.ret();
        a.buf.bind(lbl_false);
        a.xor32_rr(SCR0, SCR0);
        a.ret();
    }
    buf.set_section(Section::Far);
    buf.bind(lbl_slow_str);
    {
        let mut a = X64Asm::new(buf);
        a.mov_ri64(SCR0, VAL_PTAG_STRING);
        a.or_rr(SCR0, SCR2);
    }
    buf.bind(lbl_slow);
    {
        // Note: `SCR0` = `va` (`rax`), `SCR1` = `vb` (`r11`). `emit_save_all_caller_regs` preserves
        // `rax` and `r11` (it only pushes `r8, r9, r10, rcx` and saves `xmm0..xmm13`!).
        let mut a = X64Asm::new(buf);
        a.sub_ri32(Gpr::Rsp, 8);
        emit_save_all_caller_regs(&mut a);
        a.mov_rr(Gpr::Rdx, SCR1);
        a.mov_rr(Gpr::Rsi, SCR0);
        a.mov_rr(Gpr::Rdi, R_VM);
        emit_call_vm_helper_raw(&mut a, JitHelperId::SlowStrictEq);
        emit_restore_all_caller_regs(&mut a);
        a.add_ri32(Gpr::Rsp, 8);
        a.test32_rr(Gpr::Rax, Gpr::Rax);
        a.setcc(Cc::Ne, SCR0);
        a.ret();
    }
}

/// `JitStubId::StoreCell`: Inputs `SCR2 = cell_off (u32)`, `SCR0 = tagged val`.
/// Outputs `SCR1 = 1` on inline hit (write + WB done), `SCR1 = 0` on miss (`SlowStoreCell`).
fn emit_store_cell(buf: &mut CodeBuf, lbl: Label, pack_lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_ok = buf.new_label();
    let lbl_wb = buf.new_label();
    {
        let mut a = X64Asm::new(buf);
        a.call_rel(pack_lbl);
        a.test32_rr(SCR1, SCR1);
        a.jcc(Cc::E, lbl_miss);
        a.mov_mr32_sib(R_CAGE, SCR2, 1, UPVAL_OFF_VALUE as i32, SCR0);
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
    buf.set_section(Section::Far);
    buf.bind(lbl_wb);
    {
        let mut a = X64Asm::new(buf);
        a.sub_ri32(Gpr::Rsp, 8);
        a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);
        emit_save_all_caller_regs(&mut a);
        a.mov_rr(Gpr::Rdi, R_VM);
        a.mov_rm32(Gpr::Rsi, Gpr::Rbp, OFF_TMP_OUT - 8);
        emit_call_vm_helper_raw(&mut a, JitHelperId::SlowWriteBarrier);
        emit_restore_all_caller_regs(&mut a);
        a.add_ri32(Gpr::Rsp, 8);
        a.jmp(lbl_ok);
    }
}

/// `JitStubId::GetById`: Inputs `SCR0 = obj`, `SCR2 = ic * SIZE_PIC4`, `Gpr::Rdi = atom (u16)`.
/// Probes all 4 `Pic4` entries + synthetic shapes + 2-way `vm->mega_get` (`LLP 0030.002` §2.3)!
/// Outputs: `SCR1 = 1` & `SCR0 = val` on hit, `SCR1 = 0` on miss.
fn emit_get_by_id(buf: &mut CodeBuf, lbl: Label, unpack_lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_check_str = buf.new_label();
    let lbl_hit = buf.new_label();
    let lbl_check_ov = buf.new_label();
    let lbl_check_proto = buf.new_label();
    let lbl_check_proto_ov = buf.new_label();
    let lbl_unpack = buf.new_label();
    let lbl_mega = buf.new_label();
    let mut a = X64Asm::new(buf);
    // Save `atom` in `[rbp + OFF_TMP_OUT - 32]`? NO — do NOT clobber `[rbp + OFF_TMP_OUT - 24]`!
    // Wait: we only read `atom` on `lbl_mega` (Pic4 miss), and `CallProp` has NOT stored `args[0]`
    // yet (`emit_call_fast_or_slow` writes `OFF_TMP_OUT - 16..` AFTER `GetById`!), so `-24` is safe
    // ONLY when `GetById` itself doesn't collide with `OFF_TMP_OUT - 8` (`tv`). Keep `-24`!
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, Gpr::Rdi);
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
    a.jmp(lbl_mega);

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
    a.mov32_rr(SCR1, SCR0);
    a.and32_ri(SCR1, SV_TAG_MASK);
    let lbl_not_obj_sv = a.buf.new_label();
    a.test32_rr(SCR1, SCR1); // SV_TAG_OBJECT == 0
    a.jcc(Cc::Ne, lbl_not_obj_sv);
    a.mov32_rr(SCR0, SCR0);
    a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
    a.or_rr(SCR0, SCR1);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_not_obj_sv);
    let lbl_not_smi_sv = a.buf.new_label();
    a.cmp32_ri(SCR1, SV_TAG_SMI as i32); // SV_TAG_SMI == 4
    a.jcc(Cc::Ne, lbl_not_smi_sv);
    a.sar32_imm(SCR0, 3);
    a.cvtsi2sd_r32(F_SCR0, SCR0);
    a.movq_gpr_xmm(SCR0, F_SCR0);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_not_smi_sv);
    let lbl_not_str_sv = a.buf.new_label();
    a.cmp32_ri(SCR1, SV_TAG_STRING as i32); // SV_TAG_STRING == 1
    a.jcc(Cc::Ne, lbl_not_str_sv);
    a.and32_ri(SCR0, !7u32);
    a.mov_ri64(SCR1, VAL_PTAG_STRING);
    a.or_rr(SCR0, SCR1);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_not_str_sv);
    a.call_rel(unpack_lbl);
    a.mov_ri32(SCR1, 1);
    a.ret();

    // 2-way `vm->mega_get` probe on `Pic4` miss for `CELL_OBJECT` (`LLP 0030.002` §2.3)!
    // On entry: `SCR2 = obj_off`, `SCR1 = inline_cap`, `SCR3 = shape_id`, `[rbp + OFF_TMP_OUT - 24] = atom`.
    a.buf.bind(lbl_mega);
    a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR1); // save inline_cap
    a.mov_rm32(SCR0, R_VM, VM_OFF_CUR_MODULE_ID as i32);
    a.shl32_imm(SCR0, 16);
    a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 24); // atom
    a.or32_rr(SCR0, SCR1); // SCR0 = mkey = (cur_module_id << 16) | atom
    a.imul32_rri(Gpr::Rdi, SCR3, 2654435761u32);
    a.imul32_rri(SCR1, SCR0, 40503u32);
    a.xor32_rr(Gpr::Rdi, SCR1);
    a.and32_ri(Gpr::Rdi, 4094);
    // Multiply `base` by `SIZE_MEGA_GET_ENTRY (24)` = `(base * 3) << 3`
    a.lea_sib(Gpr::Rdi, Gpr::Rdi, Gpr::Rdi, 2, 0);
    a.shl32_imm(Gpr::Rdi, 3);
    a.mov_rm64(SCR1, R_VM, VM_OFF_MEGA_GET as i32);
    a.add_rr(Gpr::Rdi, SCR1); // Rdi = &vm->mega_get[base]
    let lbl_mg_hit = a.buf.new_label();
    let lbl_mg_way1 = a.buf.new_label();
    a.mov_rm32(SCR1, Gpr::Rdi, MG_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR1, SCR3);
    a.jcc(Cc::Ne, lbl_mg_way1);
    a.mov_rm32(SCR1, Gpr::Rdi, MG_OFF_MOD_KEY as i32);
    a.cmp32_rr(SCR1, SCR0);
    a.jcc(Cc::E, lbl_mg_hit);
    a.buf.bind(lbl_mg_way1);
    a.add_ri32(Gpr::Rdi, SIZE_MEGA_GET_ENTRY as i32);
    a.mov_rm32(SCR1, Gpr::Rdi, MG_OFF_SHAPE_ID as i32);
    a.cmp32_rr(SCR1, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32(SCR1, Gpr::Rdi, MG_OFF_MOD_KEY as i32);
    a.cmp32_rr(SCR1, SCR0);
    a.jcc(Cc::Ne, lbl_miss);

    a.buf.bind(lbl_mg_hit);
    a.mov_rm32(SCR1, Gpr::Rbp, OFF_TMP_OUT - 16); // restore inline_cap
    a.mov_rm32(SCR0, Gpr::Rdi, MG_OFF_KIND_EPOCH as i32);
    a.mov32_rr(SCR3, SCR0);
    a.and32_ri(SCR3, 0xFF);
    let lbl_mg_proto = a.buf.new_label();
    a.cmp32_ri(SCR3, C_PIC_OWN_INLINE as i32);
    a.jcc(Cc::Ne, lbl_mg_proto);
    a.mov_rm32(SCR3, Gpr::Rdi, MG_OFF_SLOT as i32);
    a.cmp32_rr(SCR3, SCR1);
    a.jcc(Cc::Ae, lbl_miss);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.cmp32_ri(SCR0, SV_EMPTY_BITS as i32);
    a.jcc(Cc::E, lbl_miss);
    a.jmp(lbl_unpack);

    a.buf.bind(lbl_mg_proto);
    let lbl_mg_absent = a.buf.new_label();
    a.cmp32_ri(SCR3, C_PIC_PROTO_INLINE as i32);
    a.jcc(Cc::Ne, lbl_mg_absent);
    a.shr32_imm(SCR0, 8);
    a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
    a.and32_ri(SCR3, 0x00FF_FFFF);
    a.cmp32_rr(SCR0, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm32(SCR2, Gpr::Rdi, MG_OFF_AUX_U32 as i32);
    a.mov_rm32(SCR3, Gpr::Rdi, MG_OFF_SLOT as i32);
    a.lea_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
    a.mov_rm32_sib(SCR0, SCR2, SCR3, 4, 0);
    a.jmp(lbl_unpack);

    a.buf.bind(lbl_mg_absent);
    a.cmp32_ri(SCR3, C_PIC_ABSENT as i32);
    a.jcc(Cc::Ne, lbl_miss);
    a.shr32_imm(SCR0, 8);
    a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
    a.and32_ri(SCR3, 0x00FF_FFFF);
    a.cmp32_rr(SCR0, SCR3);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
    a.mov_ri32(SCR1, 1);
    a.ret();

    a.buf.bind(lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.ret();
}

/// `JitStubId::PutById`: Inputs `SCR0 = obj`, `SCR3 = val`, `SCR2 = ic * SIZE_PIC4`.
/// Outputs `SCR1 = 1` on inline hit (write + WB done), `SCR1 = 0` on miss.
fn emit_put_by_id(buf: &mut CodeBuf, lbl: Label, pack_lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_hit = buf.new_label();
    let lbl_wb = buf.new_label();
    let lbl_ok = buf.new_label();
    {
        let mut a = X64Asm::new(buf);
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
        let lbl_check_regexp = a.buf.new_label();
        a.cmp32_ri(SCR3, CELL_OBJECT as i32);
        a.jcc(Cc::Ne, lbl_check_regexp);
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

        a.buf.bind(lbl_check_regexp);
        a.cmp32_ri(SCR3, CELL_REGEXP as i32);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, REGEXP_OFF_PROPS as i32);
        a.test32_rr(SCR1, SCR1);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_SHAPE_ID as i32);
        a.cmp32_ri(SCR0, C_SYNTH_SHAPE_REGEXP as i32);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
        a.and32_ri(SCR0, 0xFF);
        a.cmp32_ri(SCR0, C_PIC_REGEXP_LAST_INDEX as i32);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);
        a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        a.call_rel(pack_lbl);
        a.test32_rr(SCR1, SCR1);
        a.jcc(Cc::E, lbl_miss);
        a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);
        a.mov_mr32_sib(R_CAGE, SCR2, 1, REGEXP_OFF_LAST_INDEX as i32, SCR0);
        let lbl_check_wb = a.buf.new_label();
        a.jmp(lbl_check_wb);

        a.buf.bind(lbl_hit);
        a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
        a.and32_ri(SCR0, 0xFF);
        let lbl_try_ov = a.buf.new_label();
        a.cmp32_ri(SCR0, C_PIC_OWN_INLINE as i32);
        a.jcc(Cc::Ne, lbl_try_ov);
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
        a.jmp(lbl_check_wb);

        a.buf.bind(lbl_try_ov);
        let lbl_try_add = a.buf.new_label();
        a.cmp32_ri(SCR0, C_PIC_OWN_OVERFLOW as i32);
        a.jcc(Cc::Ne, lbl_try_add);
        a.mov_rm32_sib(SCR2, R_CAGE, SCR2, 1, OBJ_OFF_OVERFLOW as i32);
        a.test32_rr(SCR2, SCR2);
        a.jcc(Cc::E, lbl_miss);
        a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
        a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, SVA_OFF_LEN as i32);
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
        a.lea_sib(Gpr::Rdi, R_CAGE, SCR2, 1, SVA_OFF_DATA as i32);
        a.mov_mr32_sib(Gpr::Rdi, SCR3, 4, 0, SCR0);
        a.jmp(lbl_check_wb);

        a.buf.bind(lbl_try_add);
        a.cmp32_ri(SCR0, C_PIC_ADD_INLINE as i32);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_KIND_EPOCH as i32);
        a.shr32_imm(SCR0, 8);
        a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
        a.and32_ri(SCR3, 0x00FF_FFFF);
        a.cmp32_rr(SCR0, SCR3);
        a.jcc(Cc::Ne, lbl_miss);
        a.mov_rm32(SCR3, Gpr::Rdi, PIC_OFF_SLOT as i32);
        a.cmp32_rr(SCR3, SCR1);
        a.jcc(Cc::Ae, lbl_miss);
        a.mov_rm32(SCR0, Gpr::Rdi, PIC_OFF_AUX_U32 as i32);
        a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);
        a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR3);
        a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
        a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        a.call_rel(pack_lbl);
        a.test32_rr(SCR1, SCR1);
        a.jcc(Cc::E, lbl_miss);
        a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);
        a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 16);
        a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 24);
        a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, Gpr::Rdi);
        a.lea_sib(Gpr::Rdi, R_CAGE, SCR2, 1, OBJ_OFF_SLOTS as i32);
        a.mov_mr32_sib(Gpr::Rdi, SCR3, 4, 0, SCR0);

        a.buf.bind(lbl_check_wb);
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
        a.test32_ri(SCR1, 1u32 << 14);
        a.jcc(Cc::E, lbl_wb);
        a.buf.bind(lbl_ok);
        a.mov_ri32(SCR1, 1);
        a.ret();

        a.buf.bind(lbl_miss);
        a.xor32_rr(SCR1, SCR1);
        a.ret();
    }
    buf.set_section(Section::Far);
    buf.bind(lbl_wb);
    {
        let mut a = X64Asm::new(buf);
        a.sub_ri32(Gpr::Rsp, 8);
        emit_save_all_caller_regs(&mut a);
        a.mov_rr(Gpr::Rdi, R_VM);
        a.mov_rm32(Gpr::Rsi, Gpr::Rbp, OFF_TMP_OUT - 8);
        emit_call_vm_helper_raw(&mut a, JitHelperId::SlowWriteBarrier);
        emit_restore_all_caller_regs(&mut a);
        a.add_ri32(Gpr::Rsp, 8);
        a.jmp(lbl_ok);
    }
}

/// `JitStubId::GetByVal`: Inputs `SCR0 = obj`, `SCR1 = key`. Outputs `SCR0 = val`, `SCR1 = 1` on hit; `SCR1 = 0` on miss.
fn emit_get_by_val(buf: &mut CodeBuf, lbl: Label, unpack_lbl: Label) {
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
fn emit_put_by_val(buf: &mut CodeBuf, lbl: Label, pack_lbl: Label) {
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
