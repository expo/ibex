//! Shared VM-wide cold slow-path wrappers (`arch/x86_64_cold_stubs.rs`) for Tier-2 SSA x86-64.
//!
//! Emitted **once** in `VmState::jit_stubs`, replacing ~180–260 bytes of duplicated per-site
//! farcode in `x86_64_mem.rs` and `x86_64_call.rs` (`GetById`, `PutById`, `GetByVal`, `PutByVal`,
//! `Call`, `CallProp`) with ~20–30 byte calls — slashing large-function codegen time & size ~3–4×!
//!
//! ## Caller-Save & Stack Contract:
//! - Every stub saves/restores ALL caller-saved allocatable GPRs (`r8, r9, r10, rcx`) and XMMs
//!   (`xmm0..xmm13`) around the cold C helper calls (144 B = 9×16 B, preserving 16-byte stack
//!   alignment!) and reloads `R_CAGE` from `[R_VM + VM_OFF_CAGE_BASE]`.
//! - Never writes to `OFF_TA_CACHE_0` or `[rbp + OFF_TMP_OUT - 8]` (CallProp `tv`)!

use super::x86_64::{
    ALLOC_FP, ALLOC_GP, OFF_FM_PTR, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0, SCR1, SCR2, SCR3,
};
use super::x86_64_enc::{Cc, Gpr, X64Asm};
use super::{CodeBuf, Label, Section};
use crate::abi::*;
use ibex_vm::jit_rt::JitHelperId;

fn align16(buf: &mut CodeBuf) {
    let cur = match buf.active {
        Section::Hot => &mut buf.hot,
        Section::Far => &mut buf.far,
    };
    while (cur.len() & 15) != 0 {
        cur.push(0x90);
    }
}

/// Save ALL caller-saved allocatable GPRs (`r8, r9, r10, rcx`) + XMMs (`xmm0..xmm13`) = 144 B.
fn save_all_caller_regs(a: &mut X64Asm<'_>) {
    for &gr in ALLOC_GP.iter().skip(1) {
        a.push(gr);
    }
    a.sub_ri32(Gpr::Rsp, (ALLOC_FP.len() as i32) * 8); // 112 B
    for (i, &xr) in ALLOC_FP.iter().enumerate() {
        a.movsd_mr(Gpr::Rsp, (i as i32) * 8, xr);
    }
}

fn restore_all_caller_regs(a: &mut X64Asm<'_>) {
    for (i, &xr) in ALLOC_FP.iter().enumerate() {
        a.movsd_rm(xr, Gpr::Rsp, (i as i32) * 8);
    }
    a.add_ri32(Gpr::Rsp, (ALLOC_FP.len() as i32) * 8);
    for &gr in ALLOC_GP.iter().skip(1).rev() {
        a.pop(gr);
    }
}

fn call_helper_raw(a: &mut X64Asm<'_>, id: JitHelperId) {
    a.mov_rm64(Gpr::R11, R_VM, VM_OFF_JIT_HELPERS as i32);
    a.mov_rm64(Gpr::R11, Gpr::R11, ((id as usize) * 8) as i32);
    a.call_r(Gpr::R11);
    a.mov_rm64(R_CAGE, R_VM, VM_OFF_CAGE_BASE as i32);
}

/// `JitStubId::GetByIdSlow`: Cold `CompactGetById` -> `CompactGetIdSlow` (or `SlowGetGlobalById`).
///
/// Inputs:
/// - `SCR0` (`rax`) = `obj_val`
/// - `Gpr::Rdi`     = `atom | (pic_off << 16)`
/// - `Gpr::Rsi`     = `pc | ((post_pc - pc) << 24)` (ignored if global)
/// - `Gpr::Rdx`     = `dst_bc_reg | (is_global << 8)`
///
/// Outputs:
/// - `SCR0` (`rax`) = loaded `Value`
/// - `vm->status` synced (`CompactGetIdSlow` non-zero return written into `vm->status`),
///   `SCR1` (`r11`) = `vm->status` (`0` = OK, non-zero = error/budget/throw).
pub(super) fn emit_cold_get_by_id_slow(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_global = buf.new_label();
    let lbl_done = buf.new_label();
    let mut a = X64Asm::new(buf);

    // Save caller regs FIRST (144 B), then save 4 input qwords (`sub rsp, 40` -> 144+40+8 = 192 B, 16B aligned!).
    save_all_caller_regs(&mut a);
    a.sub_ri32(Gpr::Rsp, 40);
    a.mov_mr64(Gpr::Rsp, 0, Gpr::Rdi);  // atom | (pic_off << 16)
    a.mov_mr64(Gpr::Rsp, 8, Gpr::Rsi);  // pc | (len << 24)
    a.mov_mr64(Gpr::Rsp, 16, Gpr::Rdx); // dst | (is_global << 8)
    a.mov_mr64(Gpr::Rsp, 24, SCR0);     // ov

    // 1. `CompactGetById(vm, cage, ov, atom, &fm->ics[ic], &OFF_TMP_OUT)`
    a.mov_rm32(SCR2, Gpr::Rsp, 0);
    a.shr32_imm(SCR2, 16); // pic_off
    a.mov_rm64(Gpr::R8, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R8, Gpr::R8, FM_OFF_ICS as i32);
    a.add_rr(Gpr::R8, SCR2); // pic (computed BEFORE clobbering Rdx = SCR2!)
    a.movzx_rm16(Gpr::Rcx, Gpr::Rsp, 0); // atom
    a.mov_rr(Gpr::Rdi, R_VM);
    a.mov_rr(Gpr::Rsi, R_CAGE);
    a.mov_rm64(Gpr::Rdx, Gpr::Rsp, 24); // ov
    a.lea(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
    call_helper_raw(&mut a, JitHelperId::CompactGetById);
    a.cmp32_ri(Gpr::Rax, 1);
    a.jcc(Cc::Ne, lbl_miss);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.xor32_rr(SCR1, SCR1);
    a.jmp(lbl_done);

    // 2. Miss: `CompactGetIdSlow` (non-global) or `SlowGetGlobalById` (global)
    a.buf.bind(lbl_miss);
    a.mov_rm32(SCR1, Gpr::Rsp, 16);
    a.test32_ri(SCR1, 0x100);
    a.jcc(Cc::Ne, lbl_global);

    // Non-global: `CompactGetIdSlow(vm, fp, fm, pc, post_pc, ov, atom, pic, dst, gk, &OFF_TMP_OUT)`
    a.mov32_rr(SCR3, Gpr::Rax); // gk
    a.sub_ri32(Gpr::Rsp, 48); // saved args at [rsp+48..+72]
    a.movzx_rm16(SCR1, Gpr::Rsp, 48); // atom
    a.mov_mr64(Gpr::Rsp, 0, SCR1);
    a.mov_rm32(SCR2, Gpr::Rsp, 48);
    a.shr32_imm(SCR2, 16); // pic_off
    a.mov_rm64(SCR1, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(SCR1, SCR1, FM_OFF_ICS as i32);
    a.add_rr(SCR1, SCR2);
    a.mov_mr64(Gpr::Rsp, 8, SCR1); // pic
    a.movzx_rm8(SCR1, Gpr::Rsp, 64); // dst
    a.mov_mr64(Gpr::Rsp, 16, SCR1);
    a.mov32_rr(SCR1, SCR3); // gk
    a.mov_mr64(Gpr::Rsp, 24, SCR1);
    a.lea(SCR1, Gpr::Rbp, OFF_TMP_OUT);
    a.mov_mr64(Gpr::Rsp, 32, SCR1);
    a.mov_rm32(Gpr::Rcx, Gpr::Rsp, 56);
    a.mov32_rr(Gpr::R8, Gpr::Rcx);
    a.shr32_imm(Gpr::R8, 24);
    a.and32_ri(Gpr::Rcx, 0x00FF_FFFF);
    a.add32_rr(Gpr::R8, Gpr::Rcx);
    a.mov_rr(Gpr::Rdi, R_VM);
    a.mov_rr(Gpr::Rsi, R_FP);
    a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R9, Gpr::Rsp, 72); // ov
    call_helper_raw(&mut a, JitHelperId::CompactGetIdSlow);
    a.add_ri32(Gpr::Rsp, 48);
    let lbl_ok = a.buf.new_label();
    a.test32_rr(Gpr::Rax, Gpr::Rax);
    a.jcc(Cc::E, lbl_ok);
    a.mov_mr32(R_VM, VM_OFF_STATUS as i32, Gpr::Rax);
    a.buf.bind(lbl_ok);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);
    a.jmp(lbl_done);

    // Global: `SlowGetGlobalById(vm, ov, atom, pic)`
    a.buf.bind(lbl_global);
    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
    a.mov_rm32(SCR2, Gpr::Rsp, 0);
    a.shr32_imm(SCR2, 16);
    a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::Rcx, Gpr::Rcx, FM_OFF_ICS as i32);
    a.add_rr(Gpr::Rcx, SCR2); // pic (BEFORE clobbering Rdx = SCR2!)
    a.movzx_rm16(Gpr::Rdx, Gpr::Rsp, 0); // atom
    a.mov_rm64(Gpr::Rsi, Gpr::Rsp, 24); // ov
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::SlowGetGlobalById);
    a.mov_rr(SCR0, Gpr::Rax);
    a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);

    a.buf.bind(lbl_done);
    a.add_ri32(Gpr::Rsp, 40);
    restore_all_caller_regs(&mut a);
    a.ret();
}

/// `JitStubId::PutByIdSlow`: Cold `CompactPutById` -> `SlowPutById`.
///
/// Inputs: `SCR0` = `obj`, `SCR3` = `val`, `Gpr::Rdi` = `atom | (pic_off << 16)`.
/// Output: `SCR1` = `vm->status` (`0` = OK).
pub(super) fn emit_cold_put_by_id_slow(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_done = buf.new_label();
    let mut a = X64Asm::new(buf);

    save_all_caller_regs(&mut a);
    a.sub_ri32(Gpr::Rsp, 24); // 144 + 24 + 8 = 176 (16B aligned!)
    a.mov_mr64(Gpr::Rsp, 0, SCR0);     // obj
    a.mov_mr64(Gpr::Rsp, 8, SCR3);     // val
    a.mov_mr64(Gpr::Rsp, 16, Gpr::Rdi); // atom | (pic_off << 16)

    // 1. `CompactPutById(vm, cage, obj, val, atom, pic)`
    a.mov_rm32(SCR2, Gpr::Rsp, 16);
    a.shr32_imm(SCR2, 16);
    a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R9, Gpr::R9, FM_OFF_ICS as i32);
    a.add_rr(Gpr::R9, SCR2); // pic (BEFORE clobbering Rdx = SCR2!)
    a.movzx_rm16(Gpr::R8, Gpr::Rsp, 16); // atom
    a.mov_rm64(Gpr::Rdx, Gpr::Rsp, 0);   // obj
    a.mov_rm64(Gpr::Rcx, Gpr::Rsp, 8);   // val
    a.mov_rr(Gpr::Rsi, R_CAGE);
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::CompactPutById);
    a.test32_rr(Gpr::Rax, Gpr::Rax);
    a.jcc(Cc::E, lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.jmp(lbl_done);

    // 2. `SlowPutById(vm, obj, val, atom, pic)`
    a.buf.bind(lbl_miss);
    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
    a.mov_rm32(SCR2, Gpr::Rsp, 16);
    a.shr32_imm(SCR2, 16);
    a.mov_rm64(Gpr::R8, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R8, Gpr::R8, FM_OFF_ICS as i32);
    a.add_rr(Gpr::R8, SCR2); // pic (BEFORE clobbering Rdx!)
    a.movzx_rm16(Gpr::Rcx, Gpr::Rsp, 16); // atom
    a.mov_rm64(Gpr::Rsi, Gpr::Rsp, 0);    // obj
    a.mov_rm64(Gpr::Rdx, Gpr::Rsp, 8);    // val
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::SlowPutById);
    a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);

    a.buf.bind(lbl_done);
    a.add_ri32(Gpr::Rsp, 24);
    restore_all_caller_regs(&mut a);
    a.ret();
}

/// `JitStubId::GetByValSlow`: Cold `CompactGetByVal` -> `SlowGetByVal`.
///
/// Inputs: `SCR0` = `obj`, `SCR2` = `key`.
/// Outputs: `SCR0` = `val`, `SCR1` = `vm->status` (`0` = OK).
pub(super) fn emit_cold_get_by_val_slow(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_done = buf.new_label();
    let mut a = X64Asm::new(buf);

    save_all_caller_regs(&mut a);
    a.sub_ri32(Gpr::Rsp, 24); // 144 + 24 + 8 = 176 (16B aligned!)
    a.mov_mr64(Gpr::Rsp, 0, SCR0); // obj
    a.mov_mr64(Gpr::Rsp, 8, SCR2); // key

    // 1. `CompactGetByVal(vm, cage, obj, key, &OFF_TMP_OUT)`
    a.mov_rr(Gpr::Rcx, SCR2);
    a.mov_rr(Gpr::Rdx, SCR0);
    a.mov_rr(Gpr::Rsi, R_CAGE);
    a.mov_rr(Gpr::Rdi, R_VM);
    a.lea(Gpr::R8, Gpr::Rbp, OFF_TMP_OUT);
    call_helper_raw(&mut a, JitHelperId::CompactGetByVal);
    a.test32_rr(Gpr::Rax, Gpr::Rax);
    a.jcc(Cc::E, lbl_miss);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.xor32_rr(SCR1, SCR1);
    a.jmp(lbl_done);

    // 2. `SlowGetByVal(vm, obj, key)`
    a.buf.bind(lbl_miss);
    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
    a.mov_rm64(Gpr::Rsi, Gpr::Rsp, 0);
    a.mov_rm64(Gpr::Rdx, Gpr::Rsp, 8);
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::SlowGetByVal);
    a.mov_rr(SCR0, Gpr::Rax);
    a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);

    a.buf.bind(lbl_done);
    a.add_ri32(Gpr::Rsp, 24);
    restore_all_caller_regs(&mut a);
    a.ret();
}

/// `JitStubId::PutByValSlow`: Cold `CompactPutByVal` -> `SlowPutByVal`.
///
/// Inputs: `SCR0` = `obj`, `SCR2` = `key`, `SCR3` = `val`.
/// Output: `SCR1` = `vm->status` (`0` = OK).
pub(super) fn emit_cold_put_by_val_slow(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_miss = buf.new_label();
    let lbl_done = buf.new_label();
    let mut a = X64Asm::new(buf);

    save_all_caller_regs(&mut a);
    a.sub_ri32(Gpr::Rsp, 24);
    a.mov_mr64(Gpr::Rsp, 0, SCR0); // obj
    a.mov_mr64(Gpr::Rsp, 8, SCR2); // key
    a.mov_mr64(Gpr::Rsp, 16, SCR3); // val

    // 1. `CompactPutByVal(vm, cage, obj, key, val)`
    a.mov_rr(Gpr::R8, SCR3);
    a.mov_rr(Gpr::Rcx, SCR2);
    a.mov_rr(Gpr::Rdx, SCR0);
    a.mov_rr(Gpr::Rsi, R_CAGE);
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::CompactPutByVal);
    a.test32_rr(Gpr::Rax, Gpr::Rax);
    a.jcc(Cc::E, lbl_miss);
    a.xor32_rr(SCR1, SCR1);
    a.jmp(lbl_done);

    // 2. `SlowPutByVal(vm, obj, key, val)`
    a.buf.bind(lbl_miss);
    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
    a.mov_rm64(Gpr::Rsi, Gpr::Rsp, 0);
    a.mov_rm64(Gpr::Rdx, Gpr::Rsp, 8);
    a.mov_rm64(Gpr::Rcx, Gpr::Rsp, 16);
    a.mov_rr(Gpr::Rdi, R_VM);
    call_helper_raw(&mut a, JitHelperId::SlowPutByVal);
    a.mov_rm32(SCR1, R_VM, VM_OFF_STATUS as i32);

    a.buf.bind(lbl_done);
    a.add_ri32(Gpr::Rsp, 24);
    restore_all_caller_regs(&mut a);
    a.ret();
}

/// `JitStubId::CallSlow`: Cold `CompactCallRegNoleaf` (`argc <= 2`) or `CompactCallNoleaf` (`3 <= argc <= 8`).
///
/// Inputs:
/// - `[rbp + OFF_TMP_OUT]`            = `cv`
/// - `[rbp + OFF_TMP_OUT - 8]`        = `tv`
/// - `[rbp + OFF_TMP_OUT - 16 - i*8]` = `args[i]` (`0 <= i < argc <= 8`, with `args[0..2]` undefined-padded if `argc < 2`)
/// - `SCR0` (`rax`) = `argc | (dst_bc_reg << 16)`
/// - `Gpr::Rdi`     = `pc | ((post_pc - pc) << 24)`
///
/// Output: `Gpr::Rax` (`eax`) = `DISPATCH_*` status (`[rbp + OFF_TMP_OUT]` = return value).
pub(super) fn emit_cold_call_slow(buf: &mut CodeBuf, lbl: Label) {
    buf.set_section(Section::Hot);
    align16(buf);
    buf.bind(lbl);
    let lbl_gt2 = buf.new_label();
    let lbl_done = buf.new_label();
    let mut a = X64Asm::new(buf);

    save_all_caller_regs(&mut a);
    a.sub_ri32(Gpr::Rsp, 24); // 144 + 24 + 8 = 176 (16B aligned!)
    a.mov_mr64(Gpr::Rsp, 0, SCR0);     // argc | (dst << 16)
    a.mov_mr64(Gpr::Rsp, 8, Gpr::Rdi); // pc | (len << 24)

    a.movzx_rm16(SCR3, Gpr::Rsp, 0); // argc
    a.cmp32_ri(SCR3, 2);
    a.jcc(Cc::A, lbl_gt2);

    // `CompactCallRegNoleaf(vm, fp, fm, pc, post_pc, cv, tv, a0, a1, argc, dst, &OFF_TMP_OUT)`
    a.sub_ri32(Gpr::Rsp, 48); // saved args at [rsp+48], [rsp+56]
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);  // tv
    a.mov_mr64(Gpr::Rsp, 0, SCR0);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16); // a0
    a.mov_mr64(Gpr::Rsp, 8, SCR0);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 24); // a1
    a.mov_mr64(Gpr::Rsp, 16, SCR0);
    a.mov_mr64(Gpr::Rsp, 24, SCR3); // argc
    a.movzx_rm8(SCR0, Gpr::Rsp, 50); // dst
    a.mov_mr64(Gpr::Rsp, 32, SCR0);
    a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.mov_mr64(Gpr::Rsp, 40, SCR0);
    a.mov_rm32(Gpr::Rcx, Gpr::Rsp, 56);
    a.mov32_rr(Gpr::R8, Gpr::Rcx);
    a.shr32_imm(Gpr::R8, 24);
    a.and32_ri(Gpr::Rcx, 0x00FF_FFFF);
    a.add32_rr(Gpr::R8, Gpr::Rcx);
    a.mov_rr(Gpr::Rdi, R_VM);
    a.mov_rr(Gpr::Rsi, R_FP);
    a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT); // cv
    call_helper_raw(&mut a, JitHelperId::CompactCallRegNoleaf);
    a.add_ri32(Gpr::Rsp, 48);
    a.jmp(lbl_done);

    // `3 <= argc <= 8`: copy args into ascending stack buffer `[rsp+48..+112]` and call `CompactCallNoleaf`!
    a.buf.bind(lbl_gt2);
    a.sub_ri32(Gpr::Rsp, 112); // saved args at [rsp+112], [rsp+120]
    a.lea(SCR2, Gpr::Rbp, OFF_TMP_OUT - 16);
    a.xor32_rr(Gpr::Rdi, Gpr::Rdi);
    let lbl_cp = a.buf.new_label();
    a.buf.bind(lbl_cp);
    a.mov_rm64(SCR0, SCR2, 0);
    a.mov_mr64_sib(Gpr::Rsp, Gpr::Rdi, 8, 48, SCR0);
    a.sub_ri32(SCR2, 8);
    a.add_ri32(Gpr::Rdi, 1);
    a.cmp32_rr(Gpr::Rdi, SCR3);
    a.jcc(Cc::B, lbl_cp);
    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8); // tv
    a.mov_mr64(Gpr::Rsp, 0, SCR0);
    a.lea(SCR0, Gpr::Rsp, 48); // args_ptr
    a.mov_mr64(Gpr::Rsp, 8, SCR0);
    a.mov_mr64(Gpr::Rsp, 16, SCR3); // argc
    a.movzx_rm8(SCR0, Gpr::Rsp, 114); // dst
    a.mov_mr64(Gpr::Rsp, 24, SCR0);
    a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
    a.mov_mr64(Gpr::Rsp, 32, SCR0);
    a.mov_rm32(Gpr::Rcx, Gpr::Rsp, 120);
    a.mov32_rr(Gpr::R8, Gpr::Rcx);
    a.shr32_imm(Gpr::R8, 24);
    a.and32_ri(Gpr::Rcx, 0x00FF_FFFF);
    a.add32_rr(Gpr::R8, Gpr::Rcx);
    a.mov_rr(Gpr::Rdi, R_VM);
    a.mov_rr(Gpr::Rsi, R_FP);
    a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
    a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT); // cv
    call_helper_raw(&mut a, JitHelperId::CompactCallNoleaf);
    a.add_ri32(Gpr::Rsp, 112);

    a.buf.bind(lbl_done);
    a.add_ri32(Gpr::Rsp, 24);
    restore_all_caller_regs(&mut a);
    a.ret();
}
