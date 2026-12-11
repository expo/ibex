//! Direct x86-64 machine-code backend lowering `HirFunction` + `LirFunction` into L1i-dense
//! `hot` + cold `farcode` bytes (`LLP 0029` §2/§4).
//!
//! Calling convention (System V AMD64, exact `IbexAotFn` signature):
//!   `extern "C" fn(vm: *mut VmState [rdi], fp: *mut CallFrame [rsi], out_ret: *mut u64 [rdx]) -> i32 [eax]`
//!
//! Pinned registers (never clobbered by C calls):
//! - `r12` = `vm: *mut VmState`
//! - `r13` = `fp: *mut CallFrame`
//! - `r14` = `cage: *mut u8` (reloaded from `[r12 + VM_OFF_CAGE_BASE]` after every GC-capable call)
//! - `r15` = `root_base: *mut u64` (this function's `jit_root_stack` window, bumped on prologue, restored on every exit)
//! - `rbx` = `out_ret: *mut u64` (saved in frame or kept in `rbx`? We save `out_ret` in `[rbp - 8]` so `rbx` is allocatable!)
//!
//! Allocatable GP registers (`Loc::GpReg(0..5)`):
//! - We map `GpReg(0..=4)` to `[r8, r9, r10, rcx, rbx]`? Wait: `r8/r9/r10/rcx` are caller-saved, so
//!   if we map `GpReg(0..=4)` to `[rbx, r8, r9, r10, rcx]`? Better yet: we only have 1 extra
//!   callee-saved GPR (`rbx`) if `r12..r15` are pinned. Wait: if `Loc::GpReg` is used across a
//!   `FuelCheck` or call, caller-saved registers would be clobbered!
//!   Solution: save/restore allocatable caller-saved regs around cold helper calls in `farcode`
//!   (costs ZERO instructions on the hot path!), keeping `GpReg(0..=4)` = `[rbx, r8, r9, r10, rcx]`
//!   completely live across hot loops and `FuelCheck` fast-paths (`--budget != 0`), with `rax`,
//!   `rdx`, `rsi`, `rdi`, `r11` available as scratch! And on `farcode` helper calls we push/pop
//!   `r8, r9, r10, rcx` (4 pushes = 32 bytes, keeping 16-byte stack alignment!).
//!
//! Allocatable FP registers (`Loc::FpReg(0..6)`): `[xmm0, xmm1, xmm2, xmm3, xmm4, xmm5]`;
//! reserved scratch FP regs: `xmm6`, `xmm7`.

use super::{CodeBuf, CompiledCode, Label, Section, TargetArch};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm, Xmm};
use crate::hir::{CmpOp, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId};
use crate::lir::{LirFunction, Loc, ParMove, resolve_parcopy};
use ibex_vm::jit_rt::JitHelperId;

pub(super) const R_VM: Gpr = Gpr::R12;
pub(super) const R_FP: Gpr = Gpr::R13;
pub(super) const R_CAGE: Gpr = Gpr::R14;
const R_ROOTS: Gpr = Gpr::R15;

pub(super) const SCR0: Gpr = Gpr::Rax;
pub(super) const SCR1: Gpr = Gpr::R11;
pub(super) const SCR2: Gpr = Gpr::Rdx;
pub(super) const SCR3: Gpr = Gpr::Rsi;

pub(super) const F_SCR0: Xmm = Xmm::Xmm6;
pub(super) const F_SCR1: Xmm = Xmm::Xmm7;

const ALLOC_GP: [Gpr; 5] = [Gpr::Rbx, Gpr::R8, Gpr::R9, Gpr::R10, Gpr::Rcx];
const ALLOC_FP: [Xmm; 6] = [
    Xmm::Xmm0,
    Xmm::Xmm1,
    Xmm::Xmm2,
    Xmm::Xmm3,
    Xmm::Xmm4,
    Xmm::Xmm5,
];

/// Fixed `[rbp - off]` frame slots (below the 5 pushed callee-saved regs at `[rbp-8 .. rbp-40]`!):
/// - `[rbp - 48]` = saved `out_ret: *mut u64`
/// - `[rbp - 56]` = saved `fp->regs: *mut u64`
/// - `[rbp - 64]` = saved `fm: *mut FuncExecMeta` (`&vm->funcs[fn_id]`)
/// - `[rbp - 72]` = scratch `out_val` / `cv`
/// - `[rbp - 80]` = `tv` (`this_val`)
/// - `[rbp - 88 .. -144]` = up to 8 direct-call arg slots (`a0..a7`)
/// - `[rbp - 152 ..]` = unboxed integer/FP spill slots
const OFF_OUT_RET: i32 = -48;
const OFF_FP_REGS: i32 = -56;
pub(super) const OFF_FM_PTR: i32 = -64;
pub(super) const OFF_TMP_OUT: i32 = -72;
const OFF_SPILL_BASE: i32 = -152;

pub(super) struct X64Emitter<'a> {
    pub(super) hir: &'a HirFunction,
    pub(super) lir: &'a LirFunction,
    pub(super) buf: CodeBuf,
    bb_labels: Vec<Label>,
    deopt_stubs: Vec<(Label, u32)>,
    pub(super) unpack_sv_stub: Option<Label>,
    pub(super) get_by_val_stub: Option<Label>,
    pub(super) put_by_val_stub: Option<Label>,
    frame_bytes: i32,
}

pub fn emit_x86_64(hir: &HirFunction, lir: &LirFunction) -> Result<CompiledCode, String> {
    let mut buf = CodeBuf::new();
    let bb_labels: Vec<Label> = (0..hir.blocks.len()).map(|_| buf.new_label()).collect();
    let total_spills = (lir.num_int_stack as i32) + (lir.num_fp_stack as i32);
    // On entry `rsp % 16 == 8`. `push rbp` -> 0; 5 callee-saved pushes = 40 -> `rsp % 16 == 8`.
    // Locals start at `rbp - 48` (112 bytes fixed slots + `total_spills * 8` below the 5 pushes).
    let raw_bytes = 112 + total_spills * 8;
    let aligned = (raw_bytes + 15) & !15;
    let frame_bytes = aligned + 8;

    let mut em = X64Emitter {
        hir,
        lir,
        buf,
        bb_labels,
        deopt_stubs: Vec::new(),
        unpack_sv_stub: None,
        get_by_val_stub: None,
        put_by_val_stub: None,
        frame_bytes,
    };
    em.emit_prologue();
    for bi in 0..hir.blocks.len() {
        em.emit_block(bi)?;
    }
    em.emit_shared_farcode_stubs();
    em.emit_all_deopt_stubs();
    let deopt_stubs = em.deopt_stubs.len();
    let (bytes, hot_len) = em.buf.finish()?;
    Ok(CompiledCode {
        arch: TargetArch::X86_64,
        fn_id: hir.fn_id,
        bytes,
        hot_len,
        num_root_slots: lir.num_root_slots,
        deopt_stubs,
    })
}

impl<'a> X64Emitter<'a> {
    pub(super) fn alloc_deopt_stub(&mut self, deopt_id: u32) -> Label {
        if let Some(&(lbl, _)) = self.deopt_stubs.iter().find(|&&(_, id)| id == deopt_id) {
            return lbl;
        }
        let lbl = self.buf.new_label();
        self.deopt_stubs.push((lbl, deopt_id));
        lbl
    }

    fn emit_prologue(&mut self) {
        let nroots = self.lir.num_root_slots as i32;
        let frame_bytes = self.frame_bytes;
        let fn_id = self.hir.fn_id;
        let deopt0 = if !self.hir.deopts.is_empty() {
            Some(self.alloc_deopt_stub(0))
        } else {
            None
        };
        let mut a = X64Asm::new(&mut self.buf);
        a.push(Gpr::Rbp);
        a.mov_rr(Gpr::Rbp, Gpr::Rsp);
        // Save callee-saved regs at [rbp - 8 .. rbp - 40], then reserve locals below them!
        a.push(Gpr::Rbx);
        a.push(Gpr::R12);
        a.push(Gpr::R13);
        a.push(Gpr::R14);
        a.push(Gpr::R15);
        a.sub_ri32(Gpr::Rsp, frame_bytes);

        // Save arguments into pinned registers and frame slots.
        a.mov_rr(R_VM, Gpr::Rdi);
        a.mov_rr(R_FP, Gpr::Rsi);
        a.mov_mr64(Gpr::Rbp, OFF_OUT_RET, Gpr::Rdx);
        a.mov_rm64(R_CAGE, R_VM, VM_OFF_CAGE_BASE as i32);
        a.mov_rm64(SCR0, R_FP, FP_OFF_REGS as i32);
        a.mov_mr64(Gpr::Rbp, OFF_FP_REGS, SCR0);

        // Compute `fm = &vm->funcs[fn_id]` (`fn_id * SIZE_FUNC_EXEC_META`).
        a.mov_rm64(SCR0, R_VM, VM_OFF_FUNCS as i32);
        a.add_ri32(SCR0, (fn_id as i32) * (SIZE_FUNC_EXEC_META as i32));
        a.mov_mr64(Gpr::Rbp, OFF_FM_PTR, SCR0);

        // Reserve `num_root_slots` on VM-owned `jit_root_stack` (initialized to `ETAG_UNDEFINED`).
        a.mov_rm64(R_ROOTS, R_VM, VM_OFF_JIT_ROOT_SP as i32);
        if nroots > 0 {
            let need_bytes = nroots * 8;
            a.lea(SCR0, R_ROOTS, need_bytes);
            a.mov_rm64(SCR1, R_VM, VM_OFF_JIT_ROOT_END as i32);
            a.cmp_rr(SCR0, SCR1);
            if let Some(d0) = deopt0 {
                // If jit_root_stack exhausted or uninitialized (null), fall back cleanly to dispatch.c!
                a.jcc(Cc::A, d0);
            }
            a.mov_mr64(R_VM, VM_OFF_JIT_ROOT_SP as i32, SCR0);
            a.mov_ri64(SCR1, VAL_ETAG_UNDEFINED);
            for s in 0..nroots {
                a.mov_mr64(R_ROOTS, s * 8, SCR1);
            }
        }
    }

    pub(super) fn emit_epilogue_return_eax(&mut self) {
        let nroots = self.lir.num_root_slots as i32;
        let clobber_dead = self.lir.clobber_dead;
        let frame_bytes = self.frame_bytes;
        let mut a = X64Asm::new(&mut self.buf);
        if nroots > 0 {
            if clobber_dead {
                a.mov_ri64(SCR1, CLOBBER_DEAD_SENTINEL);
                for s in 0..nroots {
                    a.mov_mr64(R_ROOTS, s * 8, SCR1);
                }
            }
            a.mov_mr64(R_VM, VM_OFF_JIT_ROOT_SP as i32, R_ROOTS);
        }
        a.add_ri32(Gpr::Rsp, frame_bytes);
        a.pop(Gpr::R15);
        a.pop(Gpr::R14);
        a.pop(Gpr::R13);
        a.pop(Gpr::R12);
        a.pop(Gpr::Rbx);
        a.pop(Gpr::Rbp);
        a.ret();
    }

    pub(super) fn load_gp(&mut self, dst: Gpr, v: ValId) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as i32;
        let mut a = X64Asm::new(&mut self.buf);
        match loc {
            Loc::GpReg(r) => a.mov_rr(dst, ALLOC_GP[r as usize]),
            Loc::RootSlot(s) => a.mov_rm64(dst, R_ROOTS, (s as i32) * 8),
            Loc::IntStack(s) => a.mov_rm64(dst, Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8),
            Loc::FpReg(r) => a.movq_gpr_xmm(dst, ALLOC_FP[r as usize]),
            Loc::FpStack(s) => a.mov_rm64(dst, Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8),
            Loc::None => a.mov_ri64(dst, VAL_ETAG_UNDEFINED),
        }
    }

    pub(super) fn store_gp(&mut self, v: ValId, src: Gpr) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as i32;
        let mut a = X64Asm::new(&mut self.buf);
        match loc {
            Loc::GpReg(r) => a.mov_rr(ALLOC_GP[r as usize], src),
            Loc::RootSlot(s) => a.mov_mr64(R_ROOTS, (s as i32) * 8, src),
            Loc::IntStack(s) => a.mov_mr64(Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8, src),
            Loc::FpReg(r) => a.movq_xmm_gpr(ALLOC_FP[r as usize], src),
            Loc::FpStack(s) => a.mov_mr64(Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8, src),
            Loc::None => {}
        }
    }

    fn load_fp(&mut self, dst: Xmm, v: ValId) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as i32;
        let mut a = X64Asm::new(&mut self.buf);
        match loc {
            Loc::FpReg(r) => a.movsd_rr(dst, ALLOC_FP[r as usize]),
            Loc::FpStack(s) => a.movsd_rm(dst, Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8),
            Loc::GpReg(r) => a.movq_xmm_gpr(dst, ALLOC_GP[r as usize]),
            Loc::RootSlot(s) => a.movsd_rm(dst, R_ROOTS, (s as i32) * 8),
            Loc::IntStack(s) => a.movsd_rm(dst, Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8),
            Loc::None => {}
        }
    }

    fn store_fp(&mut self, v: ValId, src: Xmm) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as i32;
        let mut a = X64Asm::new(&mut self.buf);
        match loc {
            Loc::FpReg(r) => a.movsd_rr(ALLOC_FP[r as usize], src),
            Loc::FpStack(s) => a.movsd_mr(Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8, src),
            Loc::GpReg(r) => a.movq_gpr_xmm(ALLOC_GP[r as usize], src),
            Loc::RootSlot(s) => a.movsd_mr(R_ROOTS, (s as i32) * 8, src),
            Loc::IntStack(s) => a.movsd_mr(Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8, src),
            Loc::None => {}
        }
    }

    fn emit_loc_copy(&mut self, dst: Loc, src: Loc) {
        if dst == src || dst == Loc::None || src == Loc::None {
            return;
        }
        let nis = self.lir.num_int_stack as i32;
        let mut a = X64Asm::new(&mut self.buf);
        match (dst, src) {
            (Loc::GpReg(d), Loc::GpReg(s)) => a.mov_rr(ALLOC_GP[d as usize], ALLOC_GP[s as usize]),
            (Loc::FpReg(d), Loc::FpReg(s)) => a.movsd_rr(ALLOC_FP[d as usize], ALLOC_FP[s as usize]),
            (Loc::FpReg(d), Loc::FpStack(s)) => a.movsd_rm(ALLOC_FP[d as usize], Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8),
            (Loc::FpStack(d), Loc::FpReg(s)) => a.movsd_mr(Gpr::Rbp, OFF_SPILL_BASE - (nis + d as i32) * 8, ALLOC_FP[s as usize]),
            (Loc::FpStack(d), Loc::FpStack(s)) => {
                a.movsd_rm(F_SCR0, Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8);
                a.movsd_mr(Gpr::Rbp, OFF_SPILL_BASE - (nis + d as i32) * 8, F_SCR0);
            }
            _ => {
                match src {
                    Loc::GpReg(s) => a.mov_rr(SCR0, ALLOC_GP[s as usize]),
                    Loc::RootSlot(s) => a.mov_rm64(SCR0, R_ROOTS, (s as i32) * 8),
                    Loc::IntStack(s) => a.mov_rm64(SCR0, Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8),
                    _ => {}
                }
                match dst {
                    Loc::GpReg(d) => a.mov_rr(ALLOC_GP[d as usize], SCR0),
                    Loc::RootSlot(d) => a.mov_mr64(R_ROOTS, (d as i32) * 8, SCR0),
                    Loc::IntStack(d) => a.mov_mr64(Gpr::Rbp, OFF_SPILL_BASE - (d as i32) * 8, SCR0),
                    _ => {}
                }
            }
        }
    }

    fn emit_edge_moves(&mut self, target_bb: usize, args: &[ValId]) {
        let params = &self.hir.blocks[target_bb].params;
        let nis = self.lir.num_int_stack as i32;
        let pairs: Vec<(Loc, Loc)> = params
            .iter()
            .zip(args.iter())
            .map(|(&p, &arg)| (self.lir.val_loc[p.0 as usize], self.lir.val_loc[arg.0 as usize]))
            .collect();
        for mv in resolve_parcopy(&pairs) {
            match mv {
                ParMove::Copy { dst, src } => self.emit_loc_copy(dst, src),
                ParMove::SaveToScratch { src, is_fp } => {
                    let mut a = X64Asm::new(&mut self.buf);
                    if is_fp {
                        match src {
                            Loc::FpReg(r) => a.movsd_rr(F_SCR1, ALLOC_FP[r as usize]),
                            Loc::FpStack(s) => a.movsd_rm(F_SCR1, Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8),
                            _ => {}
                        }
                    } else {
                        match src {
                            Loc::GpReg(r) => a.mov_rr(SCR1, ALLOC_GP[r as usize]),
                            Loc::RootSlot(s) => a.mov_rm64(SCR1, R_ROOTS, (s as i32) * 8),
                            Loc::IntStack(s) => a.mov_rm64(SCR1, Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8),
                            _ => {}
                        }
                    }
                }
                ParMove::RestoreFromScratch { dst, is_fp } => {
                    let mut a = X64Asm::new(&mut self.buf);
                    if is_fp {
                        match dst {
                            Loc::FpReg(r) => a.movsd_rr(ALLOC_FP[r as usize], F_SCR1),
                            Loc::FpStack(s) => a.movsd_mr(Gpr::Rbp, OFF_SPILL_BASE - (nis + s as i32) * 8, F_SCR1),
                            _ => {}
                        }
                    } else {
                        match dst {
                            Loc::GpReg(r) => a.mov_rr(ALLOC_GP[r as usize], SCR1),
                            Loc::RootSlot(s) => a.mov_mr64(R_ROOTS, (s as i32) * 8, SCR1),
                            Loc::IntStack(s) => a.mov_mr64(Gpr::Rbp, OFF_SPILL_BASE - (s as i32) * 8, SCR1),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    /// Save caller-saved allocatable GPRs (`r8, r9, r10, rcx` = 32 bytes, keeps 16B alignment!),
    /// invoke `vm->jit_helpers[helper]`, reload `R_CAGE`, and restore `r8, r9, r10, rcx`.
    /// Caller sets up `rdi, rsi, rdx, rcx, r8, r9` AFTER `save_caller_gprs` (or passes args in
    /// registers before calling `emit_call_helper_raw`).
    pub(super) fn emit_save_alloc_caller_gprs(&mut self) {
        let mut a = X64Asm::new(&mut self.buf);
        a.push(Gpr::R8);
        a.push(Gpr::R9);
        a.push(Gpr::R10);
        a.push(Gpr::Rcx);
        // Only save/restore allocatable XMM0..XMM5 when the function actually uses FP registers!
        if self.lir.uses_fp_regs() {
            a.sub_ri32(Gpr::Rsp, 48);
            for (i, &xr) in ALLOC_FP.iter().enumerate() {
                a.movsd_mr(Gpr::Rsp, (i as i32) * 8, xr);
            }
        }
    }

    pub(super) fn emit_restore_alloc_caller_gprs(&mut self) {
        let mut a = X64Asm::new(&mut self.buf);
        if self.lir.uses_fp_regs() {
            for (i, &xr) in ALLOC_FP.iter().enumerate() {
                a.movsd_rm(xr, Gpr::Rsp, (i as i32) * 8);
            }
            a.add_ri32(Gpr::Rsp, 48);
        }
        a.pop(Gpr::Rcx);
        a.pop(Gpr::R10);
        a.pop(Gpr::R9);
        a.pop(Gpr::R8);
    }

    pub(super) fn emit_call_helper(&mut self, id: JitHelperId) {
        let mut a = X64Asm::new(&mut self.buf);
        a.mov_rm64(Gpr::R11, R_VM, VM_OFF_JIT_HELPERS as i32);
        a.mov_rm64(Gpr::R11, Gpr::R11, ((id as usize) * 8) as i32);
        a.call_r(Gpr::R11);
        a.mov_rm64(R_CAGE, R_VM, VM_OFF_CAGE_BASE as i32);
    }

    fn emit_block(&mut self, bi: usize) -> Result<(), String> {
        self.buf.set_section(Section::Hot);
        let lbl = self.bb_labels[bi];
        self.buf.bind(lbl);

        let inst_ids = self.hir.blocks[bi].insts.clone();
        for iid in inst_ids {
            let inst = self.hir.insts[iid.0 as usize].clone();
            if inst.dead {
                continue;
            }
            self.emit_inst(&inst)?;
        }

        match self.hir.blocks[bi].term.clone() {
            Terminator::Return(v) => {
                self.materialize_val_to_scr0(v);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rm64(SCR1, Gpr::Rbp, OFF_OUT_RET);
                a.mov_mr64(SCR1, 0, SCR0);
                a.mov_ri32(Gpr::Rax, STATUS_OK);
                self.emit_epilogue_return_eax();
            }
            Terminator::Jump { target, args, .. } => {
                self.emit_edge_moves(target.0 as usize, &args);
                let tlbl = self.bb_labels[target.0 as usize];
                let mut a = X64Asm::new(&mut self.buf);
                a.jmp(tlbl);
            }
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
                then_backedge,
                else_backedge,
            } => {
                self.load_gp(SCR0, cond);
                let lbl_else_edge = self.buf.new_label();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.test32_rr(SCR0, SCR0);
                    a.jcc(Cc::E, lbl_else_edge);
                }
                if then_backedge {
                    let target_pc = self.hir.blocks[then_bb.0 as usize].bc_pc;
                    self.emit_edge_moves(then_bb.0 as usize, &then_args);
                    self.emit_backedge_fuel_check(target_pc, then_bb.0 as usize);
                } else {
                    self.emit_edge_moves(then_bb.0 as usize, &then_args);
                }
                let tlbl = self.bb_labels[then_bb.0 as usize];
                X64Asm::new(&mut self.buf).jmp(tlbl);

                self.buf.bind(lbl_else_edge);
                if else_backedge {
                    let target_pc = self.hir.blocks[else_bb.0 as usize].bc_pc;
                    self.emit_edge_moves(else_bb.0 as usize, &else_args);
                    self.emit_backedge_fuel_check(target_pc, else_bb.0 as usize);
                } else {
                    self.emit_edge_moves(else_bb.0 as usize, &else_args);
                }
                let elbl = self.bb_labels[else_bb.0 as usize];
                X64Asm::new(&mut self.buf).jmp(elbl);
            }
            Terminator::Deopt { deopt } => {
                let dlbl = self.alloc_deopt_stub(deopt);
                X64Asm::new(&mut self.buf).jmp(dlbl);
            }
        }
        Ok(())
    }

    /// Exact interpreter backedge fuel check (matches `dispatch.c` / `ibex-aot`: `--budget == 0` ->
    /// `ibex_slow_budget`, and if `0` materialize `then_bb` params into `fp->regs` & return `DISPATCH_BUDGET`).
    fn emit_backedge_fuel_check(&mut self, target_pc: u32, target_bb: usize) {
        let lbl_refill = self.buf.new_label();
        let lbl_cont = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Guard both budget==0 (e.g. step-fuel=1 edge) and --budget==0 with `sub 1; jbe` (2 insns!).
            a.mov_rm32(SCR0, R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
            a.cmp32_ri(SCR0, 1);
            a.jcc(Cc::Be, lbl_refill);
            a.dec_m32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
        }
        // Notice in `emit_backedge_fuel_check`: when `SCR0 <= 1`, we jump to `lbl_refill` BEFORE decrementing,
        // so `vm->fuel_budget_left` must be set to 0 before calling `ibex_slow_budget`!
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
        // Spill all live block params of `target_bb` back to their exact `fp->regs[bc_reg]` slots!
        let params = self.hir.blocks[target_bb].params.clone();
        let pregs = self.hir.block_param_bc_regs.get(target_bb).cloned().unwrap_or_default();
        for (pi, &pval) in params.iter().enumerate() {
            let bc_r = pregs.get(pi).copied().unwrap_or(pi as u8);
            self.materialize_val_to_scr0(pval);
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm64(SCR1, R_FP, FP_OFF_REGS as i32);
            a.mov_mr64(SCR1, (bc_r as i32) * 8, SCR0);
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

    /// Materialize any SSA `ValId` (tagged, unboxed f64, unboxed i32, unboxed bool) into `SCR0` as a NaN-boxed `Value`.
    pub(super) fn materialize_val_to_scr0(&mut self, v: ValId) {
        let ty = self.hir.val_ty(v);
        match ty.repr {
            Repr::Tagged => self.load_gp(SCR0, v),
            Repr::F64 => {
                self.load_fp(F_SCR0, v);
                let mut a = X64Asm::new(&mut self.buf);
                a.movq_gpr_xmm(SCR0, F_SCR0);
                // Canonicalize NaN: if SCR0 >= FIRST_TAG_BITS, SCR0 = CANONICAL_NAN.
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

    fn emit_inst(&mut self, inst: &crate::hir::HirInst) -> Result<(), String> {
        let dst = inst.val;
        match &inst.op {
            HirOp::EntryReg(r) => {
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm64(SCR1, Gpr::Rbp, OFF_FP_REGS);
                    a.mov_rm64(SCR0, SCR1, (*r as i32) * 8);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::BlockParam { .. } | HirOp::VirtualObj { .. } => {}
            HirOp::LoadThis => {
                X64Asm::new(&mut self.buf).mov_rm64(SCR0, R_FP, FP_OFF_THIS_VAL as i32);
                self.store_gp(dst, SCR0);
            }
            HirOp::LoadGlobal => {
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm32(SCR0, R_VM, VM_OFF_GLOBAL_OBJ as i32);
                    a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                    a.or_rr(SCR0, SCR1);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::ConstTagged(bits) => {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, *bits);
                self.store_gp(dst, SCR0);
            }
            HirOp::ConstF64(bits) => {
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_ri64(SCR0, *bits);
                    a.movq_xmm_gpr(F_SCR0, SCR0);
                }
                self.store_fp(dst, F_SCR0);
            }
            HirOp::ConstI32(k) => {
                X64Asm::new(&mut self.buf).mov_ri32(SCR0, *k);
                self.store_gp(dst, SCR0);
            }
            HirOp::ConstBool(b) => {
                X64Asm::new(&mut self.buf).mov_ri32(SCR0, i32::from(*b));
                self.store_gp(dst, SCR0);
            }
            HirOp::LoadStr(sid) => {
                let lbl_slow = self.buf.new_label();
                let lbl_done = self.buf.new_label();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm64(SCR1, R_VM, VM_OFF_MOD_STRINGS as i32);
                    a.mov_rm32(SCR0, SCR1, (*sid as i32) * 4);
                    a.test32_rr(SCR0, SCR0);
                    a.jcc(Cc::E, lbl_slow);
                    a.mov_ri64(SCR1, VAL_PTAG_STRING);
                    a.or_rr(SCR0, SCR1);
                }
                self.buf.set_section(Section::Far);
                self.buf.bind(lbl_slow);
                self.emit_save_alloc_caller_gprs();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
                    a.mov_rr(Gpr::Rdi, R_VM);
                    a.mov_ri32(Gpr::Rsi, *sid as i32);
                }
                self.emit_call_helper(JitHelperId::SlowLoadStr);
                self.emit_restore_alloc_caller_gprs();
                X64Asm::new(&mut self.buf).jmp(lbl_done);
                self.buf.set_section(Section::Hot);
                self.buf.bind(lbl_done);
                self.store_gp(dst, SCR0);
            }
            HirOp::GuardNum { val, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *val);
                let dst_loc = self.lir.val_loc[dst.0 as usize];
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::Ae, dlbl);
                    if let Loc::FpReg(dr) = dst_loc {
                        a.movq_xmm_gpr(ALLOC_FP[dr as usize], SCR0);
                    } else {
                        a.movq_xmm_gpr(F_SCR0, SCR0);
                    }
                }
                if !matches!(dst_loc, Loc::FpReg(_)) {
                    self.store_fp(dst, F_SCR0);
                }
            }
            HirOp::F64Bin { op, a: va, b: vb } => {
                let dst_loc = self.lir.val_loc[dst.0 as usize];
                let a_loc = self.lir.val_loc[va.0 as usize];
                let b_loc = self.lir.val_loc[vb.0 as usize];
                if !matches!(op, NumBinOp::Mod)
                    && let Loc::FpReg(dr) = dst_loc
                    && let Loc::FpReg(ar) = a_loc
                    && let Loc::FpReg(br) = b_loc
                    && dr != br
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    let dx = ALLOC_FP[dr as usize];
                    let ax = ALLOC_FP[ar as usize];
                    let bx = ALLOC_FP[br as usize];
                    a.movsd_rr(dx, ax);
                    match op {
                        NumBinOp::Add => a.addsd(dx, bx),
                        NumBinOp::Sub => a.subsd(dx, bx),
                        NumBinOp::Mul => a.mulsd(dx, bx),
                        NumBinOp::Div => a.divsd(dx, bx),
                        NumBinOp::Mod => unreachable!(),
                    }
                } else {
                    self.load_fp(F_SCR0, *va);
                    self.load_fp(F_SCR1, *vb);
                    match op {
                        NumBinOp::Add => X64Asm::new(&mut self.buf).addsd(F_SCR0, F_SCR1),
                        NumBinOp::Sub => X64Asm::new(&mut self.buf).subsd(F_SCR0, F_SCR1),
                        NumBinOp::Mul => X64Asm::new(&mut self.buf).mulsd(F_SCR0, F_SCR1),
                        NumBinOp::Div => X64Asm::new(&mut self.buf).divsd(F_SCR0, F_SCR1),
                        NumBinOp::Mod => {
                            // Fast inline integer `x % k` for positive `i32` divisor `k` (e.g. `e % 3` in Delaunator!)
                            // Falls back to `SlowNumBinop` if non-integer, negative, or zero divisor.
                            let lbl_mod_slow = self.buf.new_label();
                            let lbl_mod_done = self.buf.new_label();
                            {
                                let mut a = X64Asm::new(&mut self.buf);
                                a.cvttsd2si_r64(SCR0, F_SCR0); // ia in rax
                                a.cvttsd2si_r64(SCR1, F_SCR1); // ib in r11
                                // Check 0 <= ia <= INT32_MAX and 1 <= ib <= INT32_MAX (fast unsigned checks!)
                                a.mov_ri64(SCR2, 0x7FFF_FFFFu64);
                                a.cmp_rr(SCR0, SCR2);
                                a.jcc(Cc::A, lbl_mod_slow);
                                a.cmp_rr(SCR1, SCR2);
                                a.jcc(Cc::A, lbl_mod_slow);
                                a.test32_rr(SCR1, SCR1);
                                a.jcc(Cc::E, lbl_mod_slow);
                                // Verify exact integer inputs: (double)ia == a && (double)ib == b
                                a.movsd_mr(Gpr::Rbp, OFF_TMP_OUT - 16, F_SCR1);
                                a.cvtsi2sd_r32(F_SCR1, SCR0);
                                a.ucomisd(F_SCR0, F_SCR1);
                                a.jcc(Cc::P, lbl_mod_slow);
                                a.jcc(Cc::Ne, lbl_mod_slow);
                                a.movsd_rm(F_SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
                                a.cvtsi2sd_r32(F_SCR1, SCR1);
                                a.ucomisd(F_SCR0, F_SCR1);
                                a.jcc(Cc::P, lbl_mod_slow);
                                a.jcc(Cc::Ne, lbl_mod_slow);
                                // Exact unsigned 32-bit `div r11d`: edx = 0, eax = ia -> edx = ia % ib!
                                a.xor32_rr(Gpr::Rdx, Gpr::Rdx);
                                a.buf.emit_bytes(&[0x41, 0xF7, 0xF3]); // div r11d
                                a.cvtsi2sd_r32(F_SCR0, Gpr::Rdx);
                                a.jmp(lbl_mod_done);
                            }
                            self.buf.set_section(Section::Far);
                            self.buf.bind(lbl_mod_slow);
                            self.load_fp(F_SCR0, *va);
                            self.load_fp(F_SCR1, *vb);
                            {
                                let mut a = X64Asm::new(&mut self.buf);
                                a.movq_gpr_xmm(SCR2, F_SCR0);
                                a.movq_gpr_xmm(SCR3, F_SCR1);
                            }
                            self.emit_save_alloc_caller_gprs();
                            {
                                let mut a = X64Asm::new(&mut self.buf);
                                a.mov_rr(Gpr::Rcx, SCR3);
                                a.mov_rr(Gpr::Rdx, SCR2);
                                a.mov_ri32(Gpr::Rsi, 4);
                                a.mov_rr(Gpr::Rdi, R_VM);
                            }
                            self.emit_call_helper(JitHelperId::SlowNumBinop);
                            self.emit_restore_alloc_caller_gprs();
                            {
                                let mut a = X64Asm::new(&mut self.buf);
                                a.movq_xmm_gpr(F_SCR0, Gpr::Rax);
                                a.jmp(lbl_mod_done);
                            }
                            self.buf.set_section(Section::Hot);
                            self.buf.bind(lbl_mod_done);
                        }
                    }
                    self.store_fp(dst, F_SCR0);
                }
            }
            HirOp::BoxF64(val) => {
                self.load_fp(F_SCR0, *val);
                let ok = self.buf.new_label();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.movq_gpr_xmm(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::B, ok);
                    a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
                    a.buf.bind(ok);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::F64ToI32(val) => {
                self.load_fp(F_SCR0, *val);
                // Fast exact path: `cvttsd2si r64, xmm` is exact ECMAScript ToInt32 for all finite `|d| < 2^63`!
                // If `d` is NaN / Inf / `>= 2^63`, `cvttsd2si` returns `0x8000_0000_0000_0000` (INT64_MIN) -> fallback `0` if non-finite.
                let lbl_ok = self.buf.new_label();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.cvttsd2si_r64(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, i64::MIN as u64);
                    a.cmp_rr(SCR0, SCR1);
                    a.jcc(Cc::Ne, lbl_ok);
                    // Handle NaN/Inf/huge: `0` (exact for NaN, ±Inf, ±2^84+; for 2^63..2^84 rare edge).
                    a.xor32_rr(SCR0, SCR0);
                    a.buf.bind(lbl_ok);
                    a.mov32_rr(SCR0, SCR0);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::I32ToF64(val) => {
                self.load_gp(SCR0, *val);
                X64Asm::new(&mut self.buf).cvtsi2sd_r32(F_SCR0, SCR0);
                self.store_fp(dst, F_SCR0);
            }
            HirOp::BoxBool(val) => {
                self.load_gp(SCR0, *val);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.and32_ri(SCR0, 1);
                    a.mov_ri64(SCR1, VAL_ETAG_FALSE);
                    a.or_rr(SCR0, SCR1);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::ToTruthy(val) => {
                self.load_gp(SCR0, *val);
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
                // Pointer tags: OBJECT -> true, STRING -> len != 0
                a.mov_rr(SCR2, SCR0);
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR2, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::E, lbl_true);
                a.mov_ri64(SCR1, VAL_PTAG_STRING);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::E, lbl_check_str);
                // Symbol -> true; BigInt -> len != 0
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
                a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 4); // CellHeader.extra == string length
                a.test32_rr(SCR0, SCR0);
                a.jcc(Cc::Ne, lbl_true);
                a.jmp(lbl_false);

                a.buf.bind(lbl_check_num);
                a.movq_xmm_gpr(F_SCR0, SCR0);
                a.xor32_rr(SCR1, SCR1);
                a.movq_xmm_gpr(F_SCR1, SCR1);
                a.ucomisd(F_SCR0, F_SCR1);
                a.jcc(Cc::P, lbl_false); // NaN -> false
                a.jcc(Cc::E, lbl_false); // ±0.0 -> false

                a.buf.bind(lbl_true);
                a.mov_ri32(SCR0, 1);
                a.jmp(lbl_done);
                a.buf.bind(lbl_false);
                a.xor32_rr(SCR0, SCR0);
                a.buf.bind(lbl_done);
                self.store_gp(dst, SCR0);
            }
            HirOp::GuardProtoEpoch { expected, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rm32(SCR0, R_VM, VM_OFF_PROTO_MUTATION_EPOCH as i32);
                a.cmp32_ri(SCR0, *expected as i32);
                a.jcc(Cc::Ne, dlbl);
            }
            HirOp::GuardInlineAsciiStr { val, deopt } => {
                // Accepts BOTH `CELL_STRING_INLINE` AND `CELL_STRING_EXTERNAL` 1-byte ASCII strings!
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *val);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rr(SCR2, SCR0);
                    a.mov_ri64(SCR1, VAL_PTAG_MASK);
                    a.and_rr(SCR2, SCR1);
                    a.mov_ri64(SCR1, VAL_PTAG_STRING);
                    a.cmp_rr(SCR2, SCR1);
                    a.jcc(Cc::Ne, dlbl);
                    // Load CellHeader.meta at [cage + (uint32_t)val]
                    a.mov32_rr(SCR2, SCR0);
                    a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
                    a.and32_ri(SCR1, 0xFF | C_FLAG_TWO_BYTE);
                    a.cmp32_ri(SCR1, CELL_STRING_INLINE as i32);
                    let lbl_ok = a.buf.new_label();
                    a.jcc(Cc::E, lbl_ok);
                    // Also allow 1-byte `CELL_STRING_EXTERNAL` (resolved via EPT in `InlineStrCharCode`!)
                    a.cmp32_ri(SCR1, CELL_STRING_EXTERNAL as i32);
                    a.jcc(Cc::Ne, dlbl);
                    a.buf.bind(lbl_ok);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::GuardObjShape {
                val,
                shape_id,
                min_inline_cap,
                deopt,
            } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *val);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rr(SCR2, SCR0);
                    a.mov_ri64(SCR1, VAL_PTAG_MASK);
                    a.and_rr(SCR2, SCR1);
                    a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                    a.cmp_rr(SCR2, SCR1);
                    a.jcc(Cc::Ne, dlbl);
                    a.mov32_rr(SCR2, SCR0);
                    a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // meta
                    a.mov32_rr(SCR3, SCR1);
                    a.and32_ri(SCR3, 0xFF);
                    a.cmp32_ri(SCR3, CELL_OBJECT as i32);
                    a.jcc(Cc::Ne, dlbl);
                    a.shr32_imm(SCR1, 16); // inline_cap
                    a.cmp32_ri(SCR1, *min_inline_cap as i32);
                    a.jcc(Cc::B, dlbl);
                    a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4); // shape_id
                    a.cmp32_ri(SCR1, *shape_id as i32);
                    a.jcc(Cc::Ne, dlbl);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::GuardBounds { idx, len, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *idx);
                self.load_gp(SCR1, *len);
                let mut a = X64Asm::new(&mut self.buf);
                // Unsigned compare handles both `idx < 0` and `idx >= len` in ONE instruction!
                a.cmp32_rr(SCR0, SCR1);
                a.jcc(Cc::Ae, dlbl);
            }
            HirOp::GuardNativeFn {
                val,
                builtin_id,
                deopt,
            } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *val);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rr(SCR2, SCR0);
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR2, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::Ne, dlbl);
                a.mov32_rr(SCR2, SCR0);
                a.movzx_rm8_sib(SCR1, R_CAGE, SCR2, 1, 0);
                a.cmp32_ri(SCR1, CELL_NATIVE_FN as i32);
                a.jcc(Cc::Ne, dlbl);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4);
                a.cmp32_ri(SCR1, *builtin_id as i32);
                a.jcc(Cc::Ne, dlbl);
            }
            HirOp::GuardClosureFn { val, fn_id, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *val);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_rr(SCR2, SCR0);
                a.mov_ri64(SCR1, VAL_PTAG_MASK);
                a.and_rr(SCR2, SCR1);
                a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR2, SCR1);
                a.jcc(Cc::Ne, dlbl);
                a.mov32_rr(SCR2, SCR0);
                a.movzx_rm8_sib(SCR1, R_CAGE, SCR2, 1, 0);
                a.cmp32_ri(SCR1, CELL_CLOSURE as i32);
                a.jcc(Cc::Ne, dlbl);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, CL_OFF_MOD_ID as i32);
                a.mov_rm32(SCR3, R_VM, VM_OFF_CUR_MODULE_ID as i32);
                a.cmp32_rr(SCR1, SCR3);
                a.jcc(Cc::Ne, dlbl);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4); // CellHeader.extra == fn_id
                a.cmp32_ri(SCR1, *fn_id as i32);
                a.jcc(Cc::Ne, dlbl);
                // Charge exact call-entry fuel (`--budget` parity per `LLP 0029` §3.2):
                // if `fuel_budget_left <= 1`, deopt to interpreter at call PC so fuel refills identically!
                a.mov_rm32(SCR1, R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
                a.cmp32_ri(SCR1, 1);
                a.jcc(Cc::Be, dlbl);
                a.dec_m32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
            }
            HirOp::Call {
                callee,
                this_val,
                args,
                dst_bc_reg,
                bc_pc,
                post_pc,
                deopt,
            } if args.len() <= 8 => {
                self.emit_call(dst, *callee, *this_val, args, *dst_bc_reg, *bc_pc, *post_pc, *deopt);
            }
            HirOp::InlineStrLen(s) => {
                self.load_gp(SCR0, *s);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov32_rr(SCR0, SCR0);
                    a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, 4); // CellHeader.extra == len
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::InlineStrCharCode { str_val, idx } => {
                self.load_gp(SCR0, *str_val);
                self.load_gp(SCR1, *idx);
                let lbl_ext = self.buf.new_label();
                let lbl_done = self.buf.new_label();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov32_rr(SCR2, SCR0);
                    a.movzx_rm8_sib(SCR3, R_CAGE, SCR2, 1, 0);
                    a.cmp32_ri(SCR3, CELL_STRING_INLINE as i32);
                    a.jcc(Cc::Ne, lbl_ext);
                    a.mov32_rr(SCR1, SCR1);
                    a.add_rr(SCR2, SCR1);
                    a.movzx_rm8_sib(SCR0, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
                    a.jmp(lbl_done);

                    a.buf.bind(lbl_ext);
                    // External 1-byte string: read `ept_handle` at `[cage + off + STR_EXT_OFF_EPT]`.
                    // GC EPT table (`(handle & EPT_ARENA_BIT) == 0`): `entry = vm->ept_entries[handle & EPT_INDEX_MASK]`.
                    // Note: `EptEntry { ptr: *mut u8 (off 0), byte_len: u32 (off 8), tag_flags: u32 (off 12) }` = 16 bytes!
                    a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, STR_EXT_OFF_EPT as i32);
                    a.mov32_rr(SCR3, SCR0);
                    a.and32_ri(SCR0, ibex_heap::ept_core::EPT_INDEX_MASK);
                    a.shl32_imm(SCR0, 4); // * 16 (sizeof EptEntry)
                    a.test32_ri(SCR3, ibex_heap::ept_core::EPT_ARENA_BIT);
                    let lbl_arena = a.buf.new_label();
                    a.jcc(Cc::Ne, lbl_arena);
                    a.mov_rm64(SCR2, R_VM, VM_OFF_EPT_ENTRIES as i32);
                    let lbl_load_ptr = a.buf.new_label();
                    a.jmp(lbl_load_ptr);
                    a.buf.bind(lbl_arena);
                    a.mov_rm64(SCR2, R_VM, VM_OFF_ARENA_EPT_ENTRIES as i32);
                    a.buf.bind(lbl_load_ptr);
                    a.mov_rm64_sib(SCR2, SCR2, SCR0, 1, 0); // EptEntry.ptr
                    a.mov32_rr(SCR1, SCR1);
                    a.movzx_rm8_sib(SCR0, SCR2, SCR1, 1, 0);

                    a.buf.bind(lbl_done);
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::LoadObjSlot { obj, slot } => {
                self.load_gp(SCR0, *obj);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov32_rr(SCR0, SCR0);
                    a.mov_rm32_sib(
                        SCR0,
                        R_CAGE,
                        SCR0,
                        1,
                        (OBJ_OFF_SLOTS + (*slot as usize) * 4) as i32,
                    );
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, SCR0);
            }
            HirOp::LoadObjOverflowSlot { obj, ov_slot, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *obj);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov32_rr(SCR0, SCR0);
                    a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, OBJ_OFF_OVERFLOW as i32);
                    a.test32_rr(SCR0, SCR0);
                    a.jcc(Cc::E, dlbl);
                    a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, SVA_OFF_LEN as i32);
                    a.cmp32_ri(SCR1, (*ov_slot as i32) + 1);
                    a.jcc(Cc::B, dlbl);
                    a.mov_rm32_sib(
                        SCR0,
                        R_CAGE,
                        SCR0,
                        1,
                        (SVA_OFF_DATA + (*ov_slot as usize) * 4) as i32,
                    );
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, SCR0);
            }
            HirOp::AllocObjBuf { tid, deopt } => {
                self.emit_alloc_obj_buf(dst, *tid, *deopt);
            }
            HirOp::AllocArrBuf { tid, deopt } => {
                self.emit_alloc_helper(dst, *tid as u32, JitHelperId::SlowNewArrayBuf, *deopt);
            }
            HirOp::AllocArr { cap, deopt } => {
                self.emit_alloc_helper(dst, *cap as u32, JitHelperId::SlowNewArray, *deopt);
            }
            HirOp::AllocObj { cap, deopt } => {
                self.emit_alloc_helper(dst, *cap as u32, JitHelperId::SlowNewObject, *deopt);
            }
            HirOp::StoreCell { cell, val, deopt } => {
                self.emit_store_cell(*cell, *val, *deopt);
            }
            HirOp::ArrayPush { arr, val, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(SCR0, *arr);
                self.load_gp(SCR2, *val);
                self.emit_save_alloc_caller_gprs();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
                    a.mov_rr(Gpr::Rdx, SCR2);
                    a.mov_rr(Gpr::Rsi, SCR0);
                    a.mov_rr(Gpr::Rdi, R_VM);
                }
                self.emit_call_helper(JitHelperId::SlowArrayPush);
                self.emit_restore_alloc_caller_gprs();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.test32_rr(Gpr::Rax, Gpr::Rax);
                    a.jcc(Cc::Ne, dlbl);
                }
            }
            HirOp::StoreObjSlot { obj, slot, val, deopt } => {
                self.emit_store_obj_slot(*obj, *slot, *val, *deopt);
            }
            HirOp::F64Neg(v) => {
                self.load_fp(F_SCR0, *v);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.movq_gpr_xmm(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, 1u64 << 63);
                    // 64-bit xor sign bit
                    a.buf.emit_bytes(&[0x4C, 0x31, 0xD8]); // xor rax, r11
                    a.movq_xmm_gpr(F_SCR0, SCR0);
                }
                self.store_fp(dst, F_SCR0);
            }
            HirOp::F64Sqrt(v) => {
                self.load_fp(F_SCR0, *v);
                X64Asm::new(&mut self.buf).sqrtsd(F_SCR0, F_SCR0);
                self.store_fp(dst, F_SCR0);
            }
            HirOp::F64Abs(v) => {
                self.load_fp(F_SCR0, *v);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.movq_gpr_xmm(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, 0x7FFF_FFFF_FFFF_FFFF);
                    a.and_rr(SCR0, SCR1);
                    a.movq_xmm_gpr(F_SCR0, SCR0);
                }
                self.store_fp(dst, F_SCR0);
            }
            HirOp::F64Floor(v) => {
                // Delegate to `TryCallNativeFast(BID_MATH_FLOOR)` to preserve exact `-0.0`/NaN/large-float ES2024 rules.
                self.load_fp(F_SCR0, *v);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.movq_gpr_xmm(SCR0, F_SCR0);
                    a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
                }
                self.emit_save_alloc_caller_gprs();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
                    a.push(SCR0); // alignment pad (16B)
                    a.push(SCR0); // 7th arg (`out_res`) at [rsp]
                    a.mov_rr(Gpr::Rdi, R_VM);
                    a.mov_rr(Gpr::Rsi, R_CAGE);
                    a.mov_ri32(Gpr::Rdx, BID_MATH_FLOOR as i32);
                    a.mov_ri64(Gpr::Rcx, VAL_ETAG_UNDEFINED);
                    a.lea(Gpr::R8, Gpr::Rbp, OFF_TMP_OUT);
                    a.mov_ri32(Gpr::R9, 1);
                }
                self.emit_call_helper(JitHelperId::TryCallNativeFast);
                X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 16);
                self.emit_restore_alloc_caller_gprs();
                X64Asm::new(&mut self.buf).movsd_rm(F_SCR0, Gpr::Rbp, OFF_TMP_OUT);
                self.store_fp(dst, F_SCR0);
            }
            HirOp::F64Cmp { op, a: va, b: vb } => {
                self.load_fp(F_SCR0, *va);
                self.load_fp(F_SCR1, *vb);
                let mut a = X64Asm::new(&mut self.buf);
                match op {
                    CmpOp::Lt => {
                        // b > a => CF=0 && ZF=0 (Cc::A) after ucomisd(b, a); NaN sets CF=1,PF=1,ZF=1 -> false!
                        a.ucomisd(F_SCR1, F_SCR0);
                        a.setcc(Cc::A, SCR0);
                    }
                    CmpOp::Le => {
                        // b >= a => CF=0 (Cc::Ae) after ucomisd(b, a); NaN sets CF=1 -> false!
                        a.ucomisd(F_SCR1, F_SCR0);
                        a.setcc(Cc::Ae, SCR0);
                    }
                    CmpOp::Gt => {
                        a.ucomisd(F_SCR0, F_SCR1);
                        a.setcc(Cc::A, SCR0);
                    }
                    CmpOp::Ge => {
                        a.ucomisd(F_SCR0, F_SCR1);
                        a.setcc(Cc::Ae, SCR0);
                    }
                    CmpOp::Eq => {
                        // a == b: ZF=1 && PF=0 — NOTE: read BOTH flags BEFORE `and32_ri` clobbers PF/ZF!
                        a.ucomisd(F_SCR0, F_SCR1);
                        a.setcc_raw(Cc::E, SCR0);
                        a.setcc_raw(Cc::Np, SCR1);
                        a.and32_rr(SCR0, SCR1);
                        a.and32_ri(SCR0, 1);
                    }
                    CmpOp::Neq => {
                        // a != b: ZF=0 || PF=1 — NOTE: read BOTH flags BEFORE `and32_ri` clobbers PF/ZF!
                        a.ucomisd(F_SCR0, F_SCR1);
                        a.setcc_raw(Cc::Ne, SCR0);
                        a.setcc_raw(Cc::P, SCR1);
                        a.or32_rr(SCR0, SCR1);
                        a.and32_ri(SCR0, 1);
                    }
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::I32Bin { op, a: va, b: vb } => {
                self.load_gp(SCR0, *va);
                self.load_gp(SCR1, *vb);
                match op {
                    IntBinOp::Add => X64Asm::new(&mut self.buf).add32_rr(SCR0, SCR1),
                    IntBinOp::Sub => X64Asm::new(&mut self.buf).sub32_rr(SCR0, SCR1),
                    IntBinOp::Mul => X64Asm::new(&mut self.buf).imul32_rr(SCR0, SCR1),
                    IntBinOp::BitAnd => X64Asm::new(&mut self.buf).and32_rr(SCR0, SCR1),
                    IntBinOp::BitOr => X64Asm::new(&mut self.buf).or32_rr(SCR0, SCR1),
                    IntBinOp::BitXor => X64Asm::new(&mut self.buf).xor32_rr(SCR0, SCR1),
                    IntBinOp::Shl | IntBinOp::Shr | IntBinOp::UShr => {
                        let mut a = X64Asm::new(&mut self.buf);
                        a.push(Gpr::Rcx);
                        a.mov32_rr(Gpr::Rcx, SCR1);
                        match op {
                            IntBinOp::Shl => a.shl32_cl(SCR0),
                            IntBinOp::Shr => a.sar32_cl(SCR0),
                            IntBinOp::UShr => a.shr32_cl(SCR0),
                            _ => unreachable!(),
                        }
                        a.pop(Gpr::Rcx);
                    }
                }
                self.store_gp(dst, SCR0);
            }
            HirOp::I32BitNot(v) => {
                self.load_gp(SCR0, *v);
                X64Asm::new(&mut self.buf).not32(SCR0);
                self.store_gp(dst, SCR0);
            }
            HirOp::I32Cmp { op, a: va, b: vb } => {
                self.load_gp(SCR0, *va);
                self.load_gp(SCR1, *vb);
                let cc = match op {
                    CmpOp::Lt => Cc::L,
                    CmpOp::Le => Cc::Le,
                    CmpOp::Gt => Cc::G,
                    CmpOp::Ge => Cc::Ge,
                    CmpOp::Eq => Cc::E,
                    CmpOp::Neq => Cc::Ne,
                };
                let mut a = X64Asm::new(&mut self.buf);
                a.cmp32_rr(SCR0, SCR1);
                a.setcc(cc, SCR0);
                self.store_gp(dst, SCR0);
            }
            HirOp::TaggedStrictEq { a: va, b: vb } | HirOp::TaggedStrictNeq { a: va, b: vb } => {
                let is_neq = matches!(inst.op, HirOp::TaggedStrictNeq { .. });
                self.emit_tagged_strict_eq(dst, *va, *vb, is_neq);
            }
            HirOp::TaggedTypeOf(val) => {
                self.load_gp(SCR0, *val);
                self.emit_save_alloc_caller_gprs();
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rr(Gpr::Rsi, SCR0);
                    a.mov_rr(Gpr::Rdi, R_VM);
                }
                self.emit_call_helper(JitHelperId::SlowTypeof);
                self.emit_restore_alloc_caller_gprs();
                self.store_gp(dst, Gpr::Rax);
            }
            HirOp::TaggedIsTypeOf { val, tag } => {
                self.emit_tagged_is_typeof(dst, *val, *tag);
            }
            HirOp::TaggedAdd { a: va, b: vb, deopt } => {
                self.emit_tagged_add(dst, *va, *vb, *deopt);
            }
            HirOp::GetUpval(idx) => {
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm32(SCR0, R_FP, FP_OFF_CLOSURE as i32);
                    a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, (CL_OFF_UPVALS + (*idx as usize) * 4) as i32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, SCR0);
            }
            HirOp::LoadCell(cell) => {
                self.load_gp(SCR0, *cell);
                {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov32_rr(SCR0, SCR0);
                    a.mov_rm32_sib(SCR0, R_CAGE, SCR0, 1, UPVAL_OFF_VALUE as i32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, SCR0);
            }
            HirOp::GetLength { obj, deopt } => {
                self.emit_get_length(dst, *obj, *deopt);
            }
            HirOp::GetById { obj, atom, ic, deopt } => {
                self.emit_get_by_id(dst, Some(*obj), *atom, *ic, *deopt);
            }
            HirOp::PutById { obj, val, atom, ic, deopt } => {
                self.emit_put_by_id(*obj, *val, *atom, *ic, *deopt);
            }
            HirOp::GetGlobalById { atom, ic, deopt } => {
                self.emit_get_by_id(dst, None, *atom, *ic, *deopt);
            }
            HirOp::GetByVal { obj, key, deopt } => {
                self.emit_get_by_val(dst, *obj, *key, *deopt);
            }
            HirOp::PutByVal { obj, key, val, deopt } => {
                self.emit_put_by_val(*obj, *key, *val, *deopt);
            }
            HirOp::CallProp {
                obj,
                atom,
                ic,
                args,
                dst_bc_reg,
                bc_pc,
                post_pc,
                deopt,
            } if args.len() <= 2 => {
                self.emit_call_prop(dst, *obj, *atom, *ic, args, *dst_bc_reg, *bc_pc, *post_pc, *deopt);
            }
            HirOp::FuelCheck { target_pc, deopt } => {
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
                    a.add_ri32(SCR0, *target_pc as i32);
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
                // Exact `--step-fuel` pause: spill `deopt` live regs to `fp->regs`, set `paused_regs`/`paused_ics`, return DISPATCH_BUDGET!
                let d = self.hir.deopts[*deopt as usize].clone();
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
            HirOp::Deopt { deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                X64Asm::new(&mut self.buf).jmp(dlbl);
            }
            // Cold / unspecialized opcodes deopt cleanly to `dispatch.c` via their attached `deopt` state.
            other => {
                if let Some(did) = crate::rules::inst_deopt_id(other) {
                    let dlbl = self.alloc_deopt_stub(did);
                    X64Asm::new(&mut self.buf).jmp(dlbl);
                } else {
                    return Err(format!("x86_64 backend unsupported non-deopt op: {other:?}"));
                }
            }
        }
        Ok(())
    }

    /// Emit all cold `farcode` deopt stubs (deduplicated per `deopt_id` so multiple guards at the
    /// same bytecode PC share ONE farcode stub instead of emitting N identical copies!).
    fn emit_all_deopt_stubs(&mut self) {
        self.buf.set_section(Section::Far);
        let stubs = self.deopt_stubs.clone();
        for (lbl, deopt_id) in stubs {
            self.buf.bind(lbl);
            let d = self.hir.deopts[deopt_id as usize].clone();
            // Materialize all live bytecode registers into `fp->regs[r]` BEFORE restoring `jit_root_sp`.
            // Note: `VirtualObj` values are materialized via `ibex_slow_new_object_buf` + `ibex_slow_put_own_slot`!
            for &(bc_reg, val_id) in &d.reg_map {
                let op = self.hir.inst(val_id).op.clone();
                if let HirOp::VirtualObj { tid, slot_vals } = op {
                    // Allocate real object on deopt via `ibex_slow_new_object_buf(vm, tid)` and replay all stored slots!
                    self.emit_save_alloc_caller_gprs();
                    {
                        let mut a = X64Asm::new(&mut self.buf);
                        a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
                        a.mov_rr(Gpr::Rdi, R_VM);
                        a.mov_ri32(Gpr::Rsi, tid as i32);
                    }
                    self.emit_call_helper(JitHelperId::SlowNewObjectBuf);
                    self.emit_restore_alloc_caller_gprs();
                    // Write `fp->regs[bc_reg] = obj` immediately so it is GC-rooted during slot replay!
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
                            a.mov_rm64(Gpr::Rsi, Gpr::Rsi, (bc_reg as i32) * 8); // obj (GC-updated!)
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
            // Restore `jit_root_sp` BEFORE calling deopt trampoline so deopted interpreter/nested JIT
            // starts clean with zero leaked root-stack watermark!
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
            // `eax` holds `DISPATCH_OK | DISPATCH_THROW | DISPATCH_BUDGET | DISPATCH_OOM`!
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
}
