//! Direct AArch64 (ARM64) machine-code backend (`LLP 0029` Phase 2 — Apple Silicon `darwin/arm64`
//! & Linux `aarch64` compatible, zero external assembler!).
//!
//! Calling convention (AAPCS64, exact `IbexAotFn` signature):
//!   `extern "C" fn(vm: *mut VmState [x0], fp: *mut CallFrame [x1], out_ret: *mut u64 [x2]) -> i32 [w0]`
//!
//! Pinned callee-saved registers:
//! - `x19` = `vm: *mut VmState`
//! - `x20` = `fp: *mut CallFrame`
//! - `x21` = `cage: *mut u8`
//! - `x22` = `root_base: *mut u64` (`jit_root_stack` window)
//! - `x23` = `out_ret: *mut u64`
//! - `x24..=x28` = `ALLOC_GP[0..5]` (ALL 5 allocatable GP registers are CALLEE-SAVED on ARM64 — zero caller-save spills across helpers!)
//! - `d8..=d13` = `ALLOC_FP[0..6]` (ALL 6 allocatable FP registers are CALLEE-SAVED on ARM64!)
//! - `x9..=x15` = scratch GP registers (`SCR0=x9, SCR1=x10, SCR2=x11, SCR3=x12`)
//! - `d0, d1` = scratch FP registers (`F_SCR0=d0, F_SCR1=d1`)

use super::{CodeBuf, CompiledCode, FixupKind, Label, Section, TargetArch};
use crate::abi::*;
use crate::hir::{CmpOp, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId};
use crate::lir::{LirFunction, Loc, ParMove, resolve_parcopy};
use ibex_vm::jit_rt::JitHelperId;

const X_VM: u32 = 19;
const X_FP: u32 = 20;
const X_CAGE: u32 = 21;
const X_ROOTS: u32 = 22;
const X_OUT: u32 = 23;
const X_FP_REGS: u32 = 14; // reloaded from [X_FP, #FP_OFF_REGS] when needed
const X_SCR0: u32 = 9;
const X_SCR1: u32 = 10;
const X_SCR2: u32 = 11;
const X_SCR3: u32 = 12;
const X_TMP: u32 = 13;
const X_ZR: u32 = 31;
const X_SP: u32 = 31;
const X_FP_REG: u32 = 29;
const X_LR: u32 = 30;

const ALLOC_GP: [u32; 5] = [24, 25, 26, 27, 28];
const ALLOC_FP: [u32; 6] = [8, 9, 10, 11, 12, 13];
const D_SCR0: u32 = 0;
const D_SCR1: u32 = 1;

#[derive(Copy, Clone, Debug)]
#[repr(u32)]
pub enum ArmCond {
    Eq = 0x0,
    Ne = 0x1,
    Cs = 0x2, // unsigned >=
    Cc = 0x3, // unsigned <
    Vs = 0x6, // unordered NaN
    Vc = 0x7, // ordered
    Hi = 0x8, // unsigned >
    Ls = 0x9, // unsigned <=
    Ge = 0xA, // signed >=
    Lt = 0xB, // signed <
    Gt = 0xC, // signed >
    Le = 0xD, // signed <=
}

pub struct Arm64Asm<'a> {
    pub buf: &'a mut CodeBuf,
}

impl<'a> Arm64Asm<'a> {
    pub fn new(buf: &'a mut CodeBuf) -> Self {
        Self { buf }
    }

    #[inline]
    fn ins(&mut self, word: u32) {
        self.buf.emit_u32(word);
    }

    pub fn ret(&mut self) {
        self.ins(0xD65F_03C0);
    }

    pub fn mov_x(&mut self, rd: u32, rm: u32) {
        if rd == rm {
            return;
        }
        // ORR Xd, XZR, Xm
        self.ins(0xAA00_03E0 | (rm << 16) | rd);
    }

    pub fn mov_w(&mut self, rd: u32, rm: u32) {
        // ORR Wd, WZR, Wm (zero-extends to 64-bit!)
        self.ins(0x2A00_03E0 | (rm << 16) | rd);
    }

    pub fn movz_x(&mut self, rd: u32, imm16: u16, shift: u32) {
        let hw = (shift / 16) & 3;
        self.ins(0xD280_0000 | (hw << 21) | ((imm16 as u32) << 5) | rd);
    }

    pub fn movk_x(&mut self, rd: u32, imm16: u16, shift: u32) {
        let hw = (shift / 16) & 3;
        self.ins(0xF280_0000 | (hw << 21) | ((imm16 as u32) << 5) | rd);
    }

    pub fn mov_imm64(&mut self, rd: u32, val: u64) {
        self.movz_x(rd, (val & 0xFFFF) as u16, 0);
        let h1 = ((val >> 16) & 0xFFFF) as u16;
        let h2 = ((val >> 32) & 0xFFFF) as u16;
        let h3 = ((val >> 48) & 0xFFFF) as u16;
        if h1 != 0 {
            self.movk_x(rd, h1, 16);
        }
        if h2 != 0 {
            self.movk_x(rd, h2, 32);
        }
        if h3 != 0 {
            self.movk_x(rd, h3, 48);
        }
    }

    pub fn add_x_imm(&mut self, rd: u32, rn: u32, imm12: u32) {
        debug_assert!(imm12 < 4096);
        self.ins(0x9100_0000 | (imm12 << 10) | (rn << 5) | rd);
    }

    pub fn sub_x_imm(&mut self, rd: u32, rn: u32, imm12: u32) {
        debug_assert!(imm12 < 4096);
        self.ins(0xD100_0000 | (imm12 << 10) | (rn << 5) | rd);
    }

    pub fn add_x(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x8B00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn add_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x0B00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn sub_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x4B00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn sub_w_imm(&mut self, rd: u32, rn: u32, imm12: u32) {
        debug_assert!(imm12 < 4096);
        self.ins(0x5100_0000 | (imm12 << 10) | (rn << 5) | rd);
    }

    pub fn mul_w(&mut self, rd: u32, rn: u32, rm: u32) {
        // MADD Wd, Wn, Wm, WZR
        self.ins(0x1B00_7C00 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn and_x(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x8A00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn orr_x(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0xAA00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn eor_x(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0xCA00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn and_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x0A00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn orr_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x2A00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn eor_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x4A00_0000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn mvn_w(&mut self, rd: u32, rm: u32) {
        // ORN Wd, WZR, Wm
        self.ins(0x2A20_03E0 | (rm << 16) | rd);
    }

    pub fn lslv_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x1AC0_2000 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn asrv_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x1AC0_2800 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn lsrv_w(&mut self, rd: u32, rn: u32, rm: u32) {
        self.ins(0x1AC0_2400 | (rm << 16) | (rn << 5) | rd);
    }

    pub fn lsr_w_imm(&mut self, rd: u32, rn: u32, shift: u32) {
        debug_assert!(shift < 32);
        // UBFM Wd, Wn, #shift, #31
        self.ins(0x5300_7C00 | (shift << 16) | (rn << 5) | rd);
    }

    pub fn asr_w_imm(&mut self, rd: u32, rn: u32, shift: u32) {
        debug_assert!(shift < 32);
        // SBFM Wd, Wn, #shift, #31
        self.ins(0x1300_7C00 | (shift << 16) | (rn << 5) | rd);
    }

    pub fn lsl_w_imm(&mut self, rd: u32, rn: u32, shift: u32) {
        debug_assert!(shift > 0 && shift < 32);
        let immr = (32 - shift) & 31;
        let imms = 31 - shift;
        self.ins(0x5300_0000 | (immr << 16) | (imms << 10) | (rn << 5) | rd);
    }

    pub fn cmp_x(&mut self, rn: u32, rm: u32) {
        // SUBS XZR, Xn, Xm
        self.ins(0xEB00_001F | (rm << 16) | (rn << 5));
    }

    pub fn cmp_w(&mut self, rn: u32, rm: u32) {
        // SUBS WZR, Wn, Wm
        self.ins(0x6B00_001F | (rm << 16) | (rn << 5));
    }

    pub fn cmp_w_imm(&mut self, rn: u32, imm12: u32) {
        debug_assert!(imm12 < 4096);
        self.ins(0x7100_001F | (imm12 << 10) | (rn << 5));
    }

    pub fn cset_w(&mut self, rd: u32, cond: ArmCond) {
        // CSINC Wd, WZR, WZR, invert(cond)
        let inv = (cond as u32) ^ 1;
        self.ins(0x1A9F_07E0 | (inv << 12) | rd);
    }

    /// Unsigned offset loads/stores (`off` must be a multiple of access width and `< 4096 * width`).
    pub fn ldr_x(&mut self, rt: u32, rn: u32, byte_off: u32) {
        if byte_off < 32768 && (byte_off & 7) == 0 {
            self.ins(0xF940_0000 | ((byte_off >> 3) << 10) | (rn << 5) | rt);
        } else {
            self.mov_imm64(X_TMP, byte_off as u64);
            self.add_x(X_TMP, rn, X_TMP);
            self.ins(0xF940_0000 | (X_TMP << 5) | rt);
        }
    }

    pub fn str_x(&mut self, rt: u32, rn: u32, byte_off: u32) {
        if byte_off < 32768 && (byte_off & 7) == 0 {
            self.ins(0xF900_0000 | ((byte_off >> 3) << 10) | (rn << 5) | rt);
        } else {
            self.mov_imm64(X_TMP, byte_off as u64);
            self.add_x(X_TMP, rn, X_TMP);
            self.ins(0xF900_0000 | (X_TMP << 5) | rt);
        }
    }

    pub fn ldr_w(&mut self, rt: u32, rn: u32, byte_off: u32) {
        if byte_off < 16384 && (byte_off & 3) == 0 {
            self.ins(0xB940_0000 | ((byte_off >> 2) << 10) | (rn << 5) | rt);
        } else {
            self.mov_imm64(X_TMP, byte_off as u64);
            self.add_x(X_TMP, rn, X_TMP);
            self.ins(0xB940_0000 | (X_TMP << 5) | rt);
        }
    }

    pub fn str_w(&mut self, rt: u32, rn: u32, byte_off: u32) {
        if byte_off < 16384 && (byte_off & 3) == 0 {
            self.ins(0xB900_0000 | ((byte_off >> 2) << 10) | (rn << 5) | rt);
        } else {
            self.mov_imm64(X_TMP, byte_off as u64);
            self.add_x(X_TMP, rn, X_TMP);
            self.ins(0xB900_0000 | (X_TMP << 5) | rt);
        }
    }

    pub fn ldrb_w(&mut self, rt: u32, rn: u32, byte_off: u32) {
        debug_assert!(byte_off < 4096);
        self.ins(0x3940_0000 | (byte_off << 10) | (rn << 5) | rt);
    }

    pub fn ldr_d(&mut self, dt: u32, rn: u32, byte_off: u32) {
        debug_assert!(byte_off < 32768 && (byte_off & 7) == 0);
        self.ins(0xFD40_0000 | ((byte_off >> 3) << 10) | (rn << 5) | dt);
    }

    pub fn str_d(&mut self, dt: u32, rn: u32, byte_off: u32) {
        debug_assert!(byte_off < 32768 && (byte_off & 7) == 0);
        self.ins(0xFD00_0000 | ((byte_off >> 3) << 10) | (rn << 5) | dt);
    }

    pub fn stp_x_pre(&mut self, rt1: u32, rt2: u32, rn: u32, imm7_bytes: i32) {
        let imm7 = ((imm7_bytes >> 3) as u32) & 0x7F;
        self.ins(0xA980_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
    }

    pub fn ldp_x_post(&mut self, rt1: u32, rt2: u32, rn: u32, imm7_bytes: i32) {
        let imm7 = ((imm7_bytes >> 3) as u32) & 0x7F;
        self.ins(0xA8C0_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
    }

    pub fn stp_d_pre(&mut self, dt1: u32, dt2: u32, rn: u32, imm7_bytes: i32) {
        let imm7 = ((imm7_bytes >> 3) as u32) & 0x7F;
        self.ins(0x6D80_0000 | (imm7 << 15) | (dt2 << 10) | (rn << 5) | dt1);
    }

    pub fn ldp_d_post(&mut self, dt1: u32, dt2: u32, rn: u32, imm7_bytes: i32) {
        let imm7 = ((imm7_bytes >> 3) as u32) & 0x7F;
        self.ins(0x6CC0_0000 | (imm7 << 15) | (dt2 << 10) | (rn << 5) | dt1);
    }

    pub fn b(&mut self, target: Label) {
        let off = self.buf.cur_buf().len();
        self.ins(0x1400_0000);
        self.buf.record_fixup(off, target, FixupKind::Arm64Branch26);
    }

    pub fn b_cond(&mut self, cond: ArmCond, target: Label) {
        let off = self.buf.cur_buf().len();
        self.ins(0x5400_0000 | (cond as u32));
        self.buf.record_fixup(off, target, FixupKind::Arm64Cond19);
    }

    pub fn cbz_w(&mut self, rt: u32, target: Label) {
        let off = self.buf.cur_buf().len();
        self.ins(0x3400_0000 | rt);
        self.buf.record_fixup(off, target, FixupKind::Arm64Cond19);
    }

    pub fn cbnz_w(&mut self, rt: u32, target: Label) {
        let off = self.buf.cur_buf().len();
        self.ins(0x3500_0000 | rt);
        self.buf.record_fixup(off, target, FixupKind::Arm64Cond19);
    }

    pub fn blr(&mut self, rn: u32) {
        self.ins(0xD63F_0000 | (rn << 5));
    }

    // --- ARMv8 Scalar Double FP Instructions (including `FJCVTZS` for ARMv8.3 Apple Silicon!) ---
    pub fn fmov_d_x(&mut self, dd: u32, xn: u32) {
        self.ins(0x9E67_0000 | (xn << 5) | dd);
    }

    pub fn fmov_x_d(&mut self, xd: u32, dn: u32) {
        self.ins(0x9E66_0000 | (dn << 5) | xd);
    }

    pub fn fmov_d(&mut self, dd: u32, dn: u32) {
        if dd == dn {
            return;
        }
        self.ins(0x1E60_4000 | (dn << 5) | dd);
    }

    pub fn fadd_d(&mut self, dd: u32, dn: u32, dm: u32) {
        self.ins(0x1E60_2800 | (dm << 16) | (dn << 5) | dd);
    }

    pub fn fsub_d(&mut self, dd: u32, dn: u32, dm: u32) {
        self.ins(0x1E60_3800 | (dm << 16) | (dn << 5) | dd);
    }

    pub fn fmul_d(&mut self, dd: u32, dn: u32, dm: u32) {
        self.ins(0x1E60_0800 | (dm << 16) | (dn << 5) | dd);
    }

    pub fn fdiv_d(&mut self, dd: u32, dn: u32, dm: u32) {
        self.ins(0x1E60_1800 | (dm << 16) | (dn << 5) | dd);
    }

    pub fn fneg_d(&mut self, dd: u32, dn: u32) {
        self.ins(0x1E61_4000 | (dn << 5) | dd);
    }

    pub fn fabs_d(&mut self, dd: u32, dn: u32) {
        self.ins(0x1E60_C000 | (dn << 5) | dd);
    }

    pub fn fsqrt_d(&mut self, dd: u32, dn: u32) {
        self.ins(0x1E61_C000 | (dn << 5) | dd);
    }

    pub fn frintm_d(&mut self, dd: u32, dn: u32) {
        // Exact IEEE-754 floor(d) in one instruction!
        self.ins(0x1E65_4000 | (dn << 5) | dd);
    }

    pub fn fcmp_d(&mut self, dn: u32, dm: u32) {
        self.ins(0x1E60_2000 | (dm << 16) | (dn << 5));
    }

    pub fn scvtf_d_w(&mut self, dd: u32, wn: u32) {
        self.ins(0x1E62_0000 | (wn << 5) | dd);
    }

    /// ARMv8.3 `FJCVTZS Wd, Dn` (exact ECMAScript `ToInt32` in a single cycle on Apple Silicon!).
    pub fn fjcvtzs_w_d(&mut self, wd: u32, dn: u32) {
        self.ins(0x1E7E_0000 | (dn << 5) | wd);
    }

    /// Baseline ARMv8.0 `FCVTZS Xd, Dn` (portable across all ARM64 CPUs including Linux Neoverse/Cortex).
    pub fn fcvtzs_x_d(&mut self, xd: u32, dn: u32) {
        self.ins(0x9E78_0000 | (dn << 5) | xd);
    }
}

struct Arm64Emitter<'a> {
    hir: &'a HirFunction,
    lir: &'a LirFunction,
    buf: CodeBuf,
    bb_labels: Vec<Label>,
    deopt_stubs: Vec<(Label, u32)>,
    frame_bytes: u32,
    use_jscvt: bool,
}

/// Emit AArch64 machine code (`use_jscvt = true` emits ARMv8.3 `FJCVTZS` for Apple Silicon).
pub fn emit_aarch64(
    hir: &HirFunction,
    lir: &LirFunction,
    use_jscvt: bool,
) -> Result<CompiledCode, String> {
    let mut buf = CodeBuf::new();
    let bb_labels: Vec<Label> = (0..hir.blocks.len()).map(|_| buf.new_label()).collect();
    let total_spills = (lir.num_int_stack as u32) + (lir.num_fp_stack as u32);
    let frame_bytes = (32 + total_spills * 8 + 15) & !15;
    let mut em = Arm64Emitter {
        hir,
        lir,
        buf,
        bb_labels,
        deopt_stubs: Vec::new(),
        frame_bytes,
        use_jscvt,
    };
    em.emit_prologue();
    for bi in 0..hir.blocks.len() {
        em.emit_block(bi)?;
    }
    em.emit_all_deopt_stubs();
    let deopt_stubs = em.deopt_stubs.len();
    let (bytes, hot_len) = em.buf.finish()?;
    Ok(CompiledCode {
        arch: TargetArch::Aarch64,
        fn_id: hir.fn_id,
        bytes,
        hot_len,
        num_root_slots: lir.num_root_slots,
        deopt_stubs,
    })
}

impl<'a> Arm64Emitter<'a> {
    fn alloc_deopt_stub(&mut self, deopt_id: u32) -> Label {
        if let Some(&(lbl, _)) = self.deopt_stubs.iter().find(|&&(_, id)| id == deopt_id) {
            return lbl;
        }
        let lbl = self.buf.new_label();
        self.deopt_stubs.push((lbl, deopt_id));
        lbl
    }

    fn emit_prologue(&mut self) {
        let nroots = self.lir.num_root_slots as u32;
        let frame_bytes = self.frame_bytes;
        let deopt0 = if !self.hir.deopts.is_empty() {
            Some(self.alloc_deopt_stub(0))
        } else {
            None
        };
        let mut a = Arm64Asm::new(&mut self.buf);
        // Save frame/link + callee-saved x19..x28 + d8..d13 (16-byte aligned).
        a.stp_x_pre(X_FP_REG, X_LR, X_SP, -16);
        a.add_x_imm(X_FP_REG, X_SP, 0); // mov x29, sp (ORR uses XZR for reg 31!)
        a.stp_x_pre(19, 20, X_SP, -16);
        a.stp_x_pre(21, 22, X_SP, -16);
        a.stp_x_pre(23, 24, X_SP, -16);
        a.stp_x_pre(25, 26, X_SP, -16);
        a.stp_x_pre(27, 28, X_SP, -16);
        a.stp_d_pre(8, 9, X_SP, -16);
        a.stp_d_pre(10, 11, X_SP, -16);
        a.stp_d_pre(12, 13, X_SP, -16);
        if frame_bytes > 0 {
            a.sub_x_imm(X_SP, X_SP, frame_bytes);
        }
        a.mov_x(X_VM, 0);
        a.mov_x(X_FP, 1);
        a.mov_x(X_OUT, 2);
        a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
        a.ldr_x(X_ROOTS, X_VM, VM_OFF_JIT_ROOT_SP as u32);
        if nroots > 0 {
            let need = nroots * 8;
            a.add_x_imm(X_SCR0, X_ROOTS, need);
            a.ldr_x(X_SCR1, X_VM, VM_OFF_JIT_ROOT_END as u32);
            a.cmp_x(X_SCR0, X_SCR1);
            if let Some(d0) = deopt0 {
                a.b_cond(ArmCond::Hi, d0);
            }
            a.str_x(X_SCR0, X_VM, VM_OFF_JIT_ROOT_SP as u32);
            a.mov_imm64(X_SCR1, VAL_ETAG_UNDEFINED);
            for s in 0..nroots {
                a.str_x(X_SCR1, X_ROOTS, s * 8);
            }
        }
    }

    fn emit_epilogue_return_w0(&mut self) {
        let nroots = self.lir.num_root_slots as u32;
        let clobber = self.lir.clobber_dead;
        let frame_bytes = self.frame_bytes;
        let mut a = Arm64Asm::new(&mut self.buf);
        if nroots > 0 {
            if clobber {
                a.mov_imm64(X_SCR1, CLOBBER_DEAD_SENTINEL);
                for s in 0..nroots {
                    a.str_x(X_SCR1, X_ROOTS, s * 8);
                }
            }
            a.str_x(X_ROOTS, X_VM, VM_OFF_JIT_ROOT_SP as u32);
        }
        if frame_bytes > 0 {
            a.add_x_imm(X_SP, X_SP, frame_bytes);
        }
        a.ldp_d_post(12, 13, X_SP, 16);
        a.ldp_d_post(10, 11, X_SP, 16);
        a.ldp_d_post(8, 9, X_SP, 16);
        a.ldp_x_post(27, 28, X_SP, 16);
        a.ldp_x_post(25, 26, X_SP, 16);
        a.ldp_x_post(23, 24, X_SP, 16);
        a.ldp_x_post(21, 22, X_SP, 16);
        a.ldp_x_post(19, 20, X_SP, 16);
        a.ldp_x_post(X_FP_REG, X_LR, X_SP, 16);
        a.ret();
    }

    fn load_gp(&mut self, dst: u32, v: ValId) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as u32;
        let mut a = Arm64Asm::new(&mut self.buf);
        match loc {
            Loc::GpReg(r) => a.mov_x(dst, ALLOC_GP[r as usize]),
            Loc::RootSlot(s) => a.ldr_x(dst, X_ROOTS, (s as u32) * 8),
            Loc::IntStack(s) => a.ldr_x(dst, X_SP, 16 + (s as u32) * 8),
            Loc::FpReg(r) => a.fmov_x_d(dst, ALLOC_FP[r as usize]),
            Loc::FpStack(s) => a.ldr_x(dst, X_SP, 16 + (nis + s as u32) * 8),
            Loc::None => a.mov_imm64(dst, VAL_ETAG_UNDEFINED),
        }
    }

    fn store_gp(&mut self, v: ValId, src: u32) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as u32;
        let mut a = Arm64Asm::new(&mut self.buf);
        match loc {
            Loc::GpReg(r) => a.mov_x(ALLOC_GP[r as usize], src),
            Loc::RootSlot(s) => a.str_x(src, X_ROOTS, (s as u32) * 8),
            Loc::IntStack(s) => a.str_x(src, X_SP, 16 + (s as u32) * 8),
            Loc::FpReg(r) => a.fmov_d_x(ALLOC_FP[r as usize], src),
            Loc::FpStack(s) => a.str_x(src, X_SP, 16 + (nis + s as u32) * 8),
            Loc::None => {}
        }
    }

    fn load_fp(&mut self, dst: u32, v: ValId) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as u32;
        let mut a = Arm64Asm::new(&mut self.buf);
        match loc {
            Loc::FpReg(r) => a.fmov_d(dst, ALLOC_FP[r as usize]),
            Loc::FpStack(s) => a.ldr_d(dst, X_SP, 16 + (nis + s as u32) * 8),
            Loc::GpReg(r) => a.fmov_d_x(dst, ALLOC_GP[r as usize]),
            Loc::RootSlot(s) => a.ldr_d(dst, X_ROOTS, (s as u32) * 8),
            Loc::IntStack(s) => a.ldr_d(dst, X_SP, 16 + (s as u32) * 8),
            Loc::None => {}
        }
    }

    fn store_fp(&mut self, v: ValId, src: u32) {
        let loc = self.lir.val_loc[v.0 as usize];
        let nis = self.lir.num_int_stack as u32;
        let mut a = Arm64Asm::new(&mut self.buf);
        match loc {
            Loc::FpReg(r) => a.fmov_d(ALLOC_FP[r as usize], src),
            Loc::FpStack(s) => a.str_d(src, X_SP, 16 + (nis + s as u32) * 8),
            Loc::GpReg(r) => a.fmov_x_d(ALLOC_GP[r as usize], src),
            Loc::RootSlot(s) => a.str_d(src, X_ROOTS, (s as u32) * 8),
            Loc::IntStack(s) => a.str_d(src, X_SP, 16 + (s as u32) * 8),
            Loc::None => {}
        }
    }

    fn emit_call_helper(&mut self, id: JitHelperId) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_x(X_TMP, X_VM, VM_OFF_JIT_HELPERS as u32);
        a.ldr_x(X_TMP, X_TMP, ((id as usize) * 8) as u32);
        a.blr(X_TMP);
        a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
    }

    fn emit_edge_moves(&mut self, target_bb: usize, args: &[ValId]) {
        let params = &self.hir.blocks[target_bb].params;
        let nis = self.lir.num_int_stack as u32;
        let pairs: Vec<(Loc, Loc)> = params
            .iter()
            .zip(args.iter())
            .map(|(&p, &arg)| (self.lir.val_loc[p.0 as usize], self.lir.val_loc[arg.0 as usize]))
            .collect();
        for mv in resolve_parcopy(&pairs) {
            let mut a = Arm64Asm::new(&mut self.buf);
            match mv {
                ParMove::Copy { dst, src } => match (dst, src) {
                    (Loc::GpReg(d), Loc::GpReg(s)) => a.mov_x(ALLOC_GP[d as usize], ALLOC_GP[s as usize]),
                    (Loc::FpReg(d), Loc::FpReg(s)) => a.fmov_d(ALLOC_FP[d as usize], ALLOC_FP[s as usize]),
                    (Loc::FpReg(d), Loc::FpStack(s)) => a.ldr_d(ALLOC_FP[d as usize], X_SP, 16 + (nis + s as u32) * 8),
                    (Loc::FpStack(d), Loc::FpReg(s)) => a.str_d(ALLOC_FP[s as usize], X_SP, 16 + (nis + d as u32) * 8),
                    _ => {
                        match src {
                            Loc::GpReg(s) => a.mov_x(X_SCR0, ALLOC_GP[s as usize]),
                            Loc::RootSlot(s) => a.ldr_x(X_SCR0, X_ROOTS, (s as u32) * 8),
                            Loc::IntStack(s) => a.ldr_x(X_SCR0, X_SP, 16 + (s as u32) * 8),
                            Loc::FpStack(s) => a.ldr_x(X_SCR0, X_SP, 16 + (nis + s as u32) * 8),
                            _ => {}
                        }
                        match dst {
                            Loc::GpReg(d) => a.mov_x(ALLOC_GP[d as usize], X_SCR0),
                            Loc::RootSlot(d) => a.str_x(X_SCR0, X_ROOTS, (d as u32) * 8),
                            Loc::IntStack(d) => a.str_x(X_SCR0, X_SP, 16 + (d as u32) * 8),
                            Loc::FpStack(d) => a.str_x(X_SCR0, X_SP, 16 + (nis + d as u32) * 8),
                            _ => {}
                        }
                    }
                },
                ParMove::SaveToScratch { src, is_fp } => {
                    if is_fp {
                        match src {
                            Loc::FpReg(r) => a.fmov_d(D_SCR1, ALLOC_FP[r as usize]),
                            Loc::FpStack(s) => a.ldr_d(D_SCR1, X_SP, 16 + (nis + s as u32) * 8),
                            _ => {}
                        }
                    } else {
                        match src {
                            Loc::GpReg(r) => a.mov_x(X_SCR1, ALLOC_GP[r as usize]),
                            Loc::RootSlot(s) => a.ldr_x(X_SCR1, X_ROOTS, (s as u32) * 8),
                            Loc::IntStack(s) => a.ldr_x(X_SCR1, X_SP, 16 + (s as u32) * 8),
                            _ => {}
                        }
                    }
                }
                ParMove::RestoreFromScratch { dst, is_fp } => {
                    if is_fp {
                        match dst {
                            Loc::FpReg(r) => a.fmov_d(ALLOC_FP[r as usize], D_SCR1),
                            Loc::FpStack(s) => a.str_d(D_SCR1, X_SP, 16 + (nis + s as u32) * 8),
                            _ => {}
                        }
                    } else {
                        match dst {
                            Loc::GpReg(r) => a.mov_x(ALLOC_GP[r as usize], X_SCR1),
                            Loc::RootSlot(s) => a.str_x(X_SCR1, X_ROOTS, (s as u32) * 8),
                            Loc::IntStack(s) => a.str_x(X_SCR1, X_SP, 16 + (s as u32) * 8),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn materialize_val_to_scr0(&mut self, v: ValId) {
        let ty = self.hir.val_ty(v);
        match ty.repr {
            Repr::Tagged => self.load_gp(X_SCR0, v),
            Repr::F64 => {
                self.load_fp(D_SCR0, v);
                let ok = self.buf.new_label();
                let mut a = Arm64Asm::new(&mut self.buf);
                a.fmov_x_d(X_SCR0, D_SCR0);
                a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
                a.cmp_x(X_SCR0, X_SCR1);
                a.b_cond(ArmCond::Cc, ok);
                a.mov_imm64(X_SCR0, VAL_CANONICAL_NAN);
                a.buf.bind(ok);
            }
            Repr::I32 => {
                self.load_gp(X_SCR0, v);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.scvtf_d_w(D_SCR0, X_SCR0);
                a.fmov_x_d(X_SCR0, D_SCR0);
            }
            Repr::Bool => {
                self.load_gp(X_SCR0, v);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.mov_imm64(X_SCR1, 1);
                a.and_w(X_SCR0, X_SCR0, X_SCR1);
                a.mov_imm64(X_SCR1, VAL_ETAG_FALSE);
                a.orr_x(X_SCR0, X_SCR0, X_SCR1);
            }
            Repr::RawPtr | Repr::Void => {
                Arm64Asm::new(&mut self.buf).mov_imm64(X_SCR0, VAL_ETAG_UNDEFINED);
            }
        }
    }

    fn emit_unpack_sv_scr0(&mut self) {
        let lbl_far = self.buf.new_label();
        let lbl_not_smi = self.buf.new_label();
        let lbl_not_obj = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = Arm64Asm::new(&mut self.buf);
            a.mov_imm64(X_SCR1, SV_TAG_MASK as u64);
            a.and_w(X_SCR1, X_SCR0, X_SCR1);
            a.cmp_w_imm(X_SCR1, SV_TAG_SMI);
            a.b_cond(ArmCond::Ne, lbl_not_smi);
            a.asr_w_imm(X_SCR0, X_SCR0, 3);
            a.scvtf_d_w(D_SCR0, X_SCR0);
            a.fmov_x_d(X_SCR0, D_SCR0);
            a.b(lbl_done);

            a.buf.bind(lbl_not_smi);
            a.cmp_w_imm(X_SCR1, SV_TAG_OBJECT);
            a.b_cond(ArmCond::Ne, lbl_not_obj);
            a.mov_imm64(X_SCR2, (!7u32) as u64);
            a.and_w(X_SCR0, X_SCR0, X_SCR2);
            a.mov_imm64(X_SCR2, VAL_PTAG_OBJECT);
            a.orr_x(X_SCR0, X_SCR0, X_SCR2);
            a.b(lbl_done);

            a.buf.bind(lbl_not_obj);
            a.cmp_w_imm(X_SCR1, SV_TAG_STRING);
            a.b_cond(ArmCond::Ne, lbl_far);
            a.mov_imm64(X_SCR2, (!7u32) as u64);
            a.and_w(X_SCR0, X_SCR0, X_SCR2);
            a.mov_imm64(X_SCR2, VAL_PTAG_STRING);
            a.orr_x(X_SCR0, X_SCR0, X_SCR2);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_far);
        {
            let mut a = Arm64Asm::new(&mut self.buf);
            let lbl_not_bd = a.buf.new_label();
            let lbl_imm = a.buf.new_label();
            a.cmp_w_imm(X_SCR1, SV_TAG_BOXED_DOUBLE);
            a.b_cond(ArmCond::Ne, lbl_not_bd);
            a.mov_imm64(X_SCR2, (!7u32) as u64);
            a.and_w(X_SCR0, X_SCR0, X_SCR2);
            a.add_x(X_SCR0, X_CAGE, X_SCR0);
            a.ldr_x(X_SCR0, X_SCR0, BD_OFF_VAL as u32);
            a.b(lbl_done);

            a.buf.bind(lbl_not_bd);
            a.cmp_w_imm(X_SCR1, SV_TAG_IMMEDIATE);
            a.b_cond(ArmCond::Eq, lbl_imm);
            a.mov_imm64(X_SCR2, (!7u32) as u64);
            a.and_w(X_SCR0, X_SCR0, X_SCR2);
            a.mov_imm64(X_SCR2, VAL_PTAG_CELL);
            a.orr_x(X_SCR0, X_SCR0, X_SCR2);
            a.b(lbl_done);

            a.buf.bind(lbl_imm);
            a.lsr_w_imm(X_SCR0, X_SCR0, 3);
            let l1 = a.buf.new_label();
            let l2 = a.buf.new_label();
            let l3 = a.buf.new_label();
            let l4 = a.buf.new_label();
            a.cmp_w_imm(X_SCR0, 1);
            a.b_cond(ArmCond::Eq, l1);
            a.cmp_w_imm(X_SCR0, 2);
            a.b_cond(ArmCond::Eq, l2);
            a.cmp_w_imm(X_SCR0, 3);
            a.b_cond(ArmCond::Eq, l3);
            a.cmp_w_imm(X_SCR0, 4);
            a.b_cond(ArmCond::Eq, l4);
            a.mov_imm64(X_SCR0, VAL_ETAG_EMPTY);
            a.b(lbl_done);
            a.buf.bind(l1);
            a.mov_imm64(X_SCR0, VAL_ETAG_UNDEFINED);
            a.b(lbl_done);
            a.buf.bind(l2);
            a.mov_imm64(X_SCR0, VAL_ETAG_NULL);
            a.b(lbl_done);
            a.buf.bind(l3);
            a.mov_imm64(X_SCR0, VAL_ETAG_FALSE);
            a.b(lbl_done);
            a.buf.bind(l4);
            a.mov_imm64(X_SCR0, VAL_ETAG_TRUE);
            a.b(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

    fn emit_block(&mut self, bi: usize) -> Result<(), String> {
        self.buf.set_section(Section::Hot);
        let lbl = self.bb_labels[bi];
        self.buf.bind(lbl);
        let inst_ids = self.hir.blocks[bi].insts.clone();
        for iid in inst_ids {
            let inst = self.hir.insts[iid.0 as usize].clone();
            if !inst.dead {
                self.emit_inst(&inst)?;
            }
        }
        match self.hir.blocks[bi].term.clone() {
            Terminator::Return(v) => {
                self.materialize_val_to_scr0(v);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.str_x(X_SCR0, X_OUT, 0);
                    a.mov_imm64(0, STATUS_OK as u64);
                }
                self.emit_epilogue_return_w0();
            }
            Terminator::Jump { target, args, .. } => {
                self.emit_edge_moves(target.0 as usize, &args);
                let tlbl = self.bb_labels[target.0 as usize];
                Arm64Asm::new(&mut self.buf).b(tlbl);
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
                self.load_gp(X_SCR0, cond);
                let lbl_else = self.buf.new_label();
                Arm64Asm::new(&mut self.buf).cbz_w(X_SCR0, lbl_else);
                self.emit_edge_moves(then_bb.0 as usize, &then_args);
                if then_backedge {
                    let target_pc = self.hir.blocks[then_bb.0 as usize].bc_pc;
                    self.emit_backedge_fuel(target_pc, then_bb.0 as usize);
                }
                let tlbl = self.bb_labels[then_bb.0 as usize];
                Arm64Asm::new(&mut self.buf).b(tlbl);

                self.buf.bind(lbl_else);
                self.emit_edge_moves(else_bb.0 as usize, &else_args);
                if else_backedge {
                    let target_pc = self.hir.blocks[else_bb.0 as usize].bc_pc;
                    self.emit_backedge_fuel(target_pc, else_bb.0 as usize);
                }
                let elbl = self.bb_labels[else_bb.0 as usize];
                Arm64Asm::new(&mut self.buf).b(elbl);
            }
            Terminator::Deopt { deopt } => {
                let dlbl = self.alloc_deopt_stub(deopt);
                Arm64Asm::new(&mut self.buf).b(dlbl);
            }
        }
        Ok(())
    }

    fn emit_backedge_fuel(&mut self, target_pc: u32, target_bb: usize) {
        let lbl_refill = self.buf.new_label();
        let lbl_cont = self.buf.new_label();
        {
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldr_w(X_SCR0, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            a.cbz_w(X_SCR0, lbl_refill);
            a.sub_w_imm(X_SCR0, X_SCR0, 1);
            a.str_w(X_SCR0, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            a.cbz_w(X_SCR0, lbl_refill);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_refill);
        {
            let fn_id = self.hir.fn_id;
            let mut a = Arm64Asm::new(&mut self.buf);
            a.str_x(X_FP, X_VM, VM_OFF_FP as u32);
            a.ldr_x(X_SCR0, X_VM, VM_OFF_FUNCS as u32);
            a.mov_imm64(X_SCR1, (fn_id as u64) * (SIZE_FUNC_EXEC_META as u64));
            a.add_x(X_SCR0, X_SCR0, X_SCR1);
            a.ldr_x(X_SCR0, X_SCR0, FM_OFF_CODE as u32);
            a.mov_imm64(X_SCR1, target_pc as u64);
            a.add_x(X_SCR0, X_SCR0, X_SCR1);
            a.str_x(X_SCR0, X_VM, VM_OFF_CUR_IP as u32);
            a.mov_x(0, X_VM);
        }
        self.emit_call_helper(JitHelperId::SlowBudget);
        let lbl_paused = self.buf.new_label();
        {
            let mut a = Arm64Asm::new(&mut self.buf);
            a.cbz_w(0, lbl_paused);
            a.str_w(0, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            a.b(lbl_cont);
            a.buf.bind(lbl_paused);
        }
        let params = self.hir.blocks[target_bb].params.clone();
        let pregs = self.hir.block_param_bc_regs.get(target_bb).cloned().unwrap_or_default();
        for (pi, &pv) in params.iter().enumerate() {
            let bc_r = pregs.get(pi).copied().unwrap_or(pi as u8);
            self.materialize_val_to_scr0(pv);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldr_x(X_FP_REGS, X_FP, FP_OFF_REGS as u32);
            a.str_x(X_SCR0, X_FP_REGS, (bc_r as u32) * 8);
        }
        {
            let fn_id = self.hir.fn_id;
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldr_x(X_SCR0, X_FP, FP_OFF_REGS as u32);
            a.str_x(X_SCR0, X_VM, VM_OFF_PAUSED_REGS as u32);
            a.ldr_x(X_SCR0, X_VM, VM_OFF_FUNCS as u32);
            a.mov_imm64(X_SCR1, (fn_id as u64) * (SIZE_FUNC_EXEC_META as u64));
            a.add_x(X_SCR0, X_SCR0, X_SCR1);
            a.ldr_x(X_SCR0, X_SCR0, FM_OFF_ICS as u32);
            a.str_x(X_SCR0, X_VM, VM_OFF_PAUSED_ICS as u32);
            a.str_w(X_ZR, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            a.mov_imm64(0, STATUS_BUDGET as u64);
        }
        self.emit_epilogue_return_w0();
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_cont);
    }

    fn emit_inst(&mut self, inst: &crate::hir::HirInst) -> Result<(), String> {
        let dst = inst.val;
        match &inst.op {
            HirOp::EntryReg(r) => {
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.ldr_x(X_FP_REGS, X_FP, FP_OFF_REGS as u32);
                    a.ldr_x(X_SCR0, X_FP_REGS, (*r as u32) * 8);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::BlockParam { .. } | HirOp::VirtualObj { .. } => {}
            HirOp::LoadThis => {
                Arm64Asm::new(&mut self.buf).ldr_x(X_SCR0, X_FP, FP_OFF_THIS_VAL as u32);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::LoadGlobal => {
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.ldr_w(X_SCR0, X_VM, VM_OFF_GLOBAL_OBJ as u32);
                    a.mov_imm64(X_SCR1, VAL_PTAG_OBJECT);
                    a.orr_x(X_SCR0, X_SCR0, X_SCR1);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::ConstTagged(bits) => {
                Arm64Asm::new(&mut self.buf).mov_imm64(X_SCR0, *bits);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::ConstF64(bits) => {
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR0, *bits);
                    a.fmov_d_x(D_SCR0, X_SCR0);
                }
                self.store_fp(dst, D_SCR0);
            }
            HirOp::ConstI32(k) => {
                Arm64Asm::new(&mut self.buf).mov_imm64(X_SCR0, (*k as u32) as u64);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::ConstBool(b) => {
                Arm64Asm::new(&mut self.buf).mov_imm64(X_SCR0, u64::from(*b));
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GuardNum { val, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *val);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
                    a.cmp_x(X_SCR0, X_SCR1);
                    a.b_cond(ArmCond::Cs, dlbl);
                    a.fmov_d_x(D_SCR0, X_SCR0);
                }
                self.store_fp(dst, D_SCR0);
            }
            HirOp::BoxF64(val) => {
                self.load_fp(D_SCR0, *val);
                let ok = self.buf.new_label();
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.fmov_x_d(X_SCR0, D_SCR0);
                    a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
                    a.cmp_x(X_SCR0, X_SCR1);
                    a.b_cond(ArmCond::Cc, ok);
                    a.mov_imm64(X_SCR0, VAL_CANONICAL_NAN);
                    a.buf.bind(ok);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::F64ToI32(val) => {
                self.load_fp(D_SCR0, *val);
                {
                    let use_jscvt = self.use_jscvt;
                    let mut a = Arm64Asm::new(&mut self.buf);
                    if use_jscvt {
                        a.fjcvtzs_w_d(X_SCR0, D_SCR0);
                    } else {
                        a.fcvtzs_x_d(X_SCR0, D_SCR0);
                        a.mov_w(X_SCR0, X_SCR0);
                    }
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::I32ToF64(val) => {
                self.load_gp(X_SCR0, *val);
                Arm64Asm::new(&mut self.buf).scvtf_d_w(D_SCR0, X_SCR0);
                self.store_fp(dst, D_SCR0);
            }
            HirOp::BoxBool(val) => {
                self.load_gp(X_SCR0, *val);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, 1);
                    a.and_w(X_SCR0, X_SCR0, X_SCR1);
                    a.mov_imm64(X_SCR1, VAL_ETAG_FALSE);
                    a.orr_x(X_SCR0, X_SCR0, X_SCR1);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GuardProtoEpoch { expected, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.ldr_w(X_SCR0, X_VM, VM_OFF_PROTO_MUTATION_EPOCH as u32);
                a.mov_imm64(X_SCR1, *expected as u64);
                a.cmp_w(X_SCR0, X_SCR1);
                a.b_cond(ArmCond::Ne, dlbl);
            }
            HirOp::GuardInlineAsciiStr { val, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *val);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                    a.and_x(X_SCR2, X_SCR0, X_SCR1);
                    a.mov_imm64(X_SCR1, VAL_PTAG_STRING);
                    a.cmp_x(X_SCR2, X_SCR1);
                    a.b_cond(ArmCond::Ne, dlbl);
                    a.mov_w(X_SCR2, X_SCR0);
                    a.add_x(X_SCR2, X_CAGE, X_SCR2);
                    a.ldr_w(X_SCR1, X_SCR2, 0);
                    a.mov_imm64(X_SCR3, (0xFF | C_FLAG_TWO_BYTE) as u64);
                    a.and_w(X_SCR1, X_SCR1, X_SCR3);
                    let lbl_ok = a.buf.new_label();
                    a.cmp_w_imm(X_SCR1, CELL_STRING_INLINE as u32);
                    a.b_cond(ArmCond::Eq, lbl_ok);
                    a.cmp_w_imm(X_SCR1, CELL_STRING_EXTERNAL as u32);
                    a.b_cond(ArmCond::Ne, dlbl);
                    a.buf.bind(lbl_ok);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GuardObjShape {
                val,
                shape_id,
                min_inline_cap,
                deopt,
            } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *val);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                    a.and_x(X_SCR2, X_SCR0, X_SCR1);
                    a.mov_imm64(X_SCR1, VAL_PTAG_OBJECT);
                    a.cmp_x(X_SCR2, X_SCR1);
                    a.b_cond(ArmCond::Ne, dlbl);
                    a.mov_w(X_SCR2, X_SCR0);
                    a.add_x(X_SCR2, X_CAGE, X_SCR2);
                    a.ldr_w(X_SCR1, X_SCR2, 0);
                    a.mov_imm64(X_SCR3, 0xFF);
                    a.and_w(X_SCR3, X_SCR1, X_SCR3);
                    a.cmp_w_imm(X_SCR3, CELL_OBJECT as u32);
                    a.b_cond(ArmCond::Ne, dlbl);
                    a.lsr_w_imm(X_SCR1, X_SCR1, 16);
                    a.cmp_w_imm(X_SCR1, *min_inline_cap as u32);
                    a.b_cond(ArmCond::Cc, dlbl);
                    a.ldr_w(X_SCR1, X_SCR2, 4);
                    a.mov_imm64(X_SCR3, *shape_id as u64);
                    a.cmp_w(X_SCR1, X_SCR3);
                    a.b_cond(ArmCond::Ne, dlbl);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GuardBounds { idx, len, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *idx);
                self.load_gp(X_SCR1, *len);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.cmp_w(X_SCR0, X_SCR1);
                a.b_cond(ArmCond::Cs, dlbl);
            }
            HirOp::GuardNativeFn {
                val,
                builtin_id,
                deopt,
            } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *val);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                a.and_x(X_SCR2, X_SCR0, X_SCR1);
                a.mov_imm64(X_SCR1, VAL_PTAG_OBJECT);
                a.cmp_x(X_SCR2, X_SCR1);
                a.b_cond(ArmCond::Ne, dlbl);
                a.mov_w(X_SCR2, X_SCR0);
                a.add_x(X_SCR2, X_CAGE, X_SCR2);
                a.ldrb_w(X_SCR1, X_SCR2, 0);
                a.cmp_w_imm(X_SCR1, CELL_NATIVE_FN as u32);
                a.b_cond(ArmCond::Ne, dlbl);
                a.ldr_w(X_SCR1, X_SCR2, 4);
                a.mov_imm64(X_SCR3, *builtin_id as u64);
                a.cmp_w(X_SCR1, X_SCR3);
                a.b_cond(ArmCond::Ne, dlbl);
            }
            HirOp::InlineStrLen(s) => {
                self.load_gp(X_SCR0, *s);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_w(X_SCR0, X_SCR0);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, 4);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::InlineStrCharCode { str_val, idx } => {
                self.load_gp(X_SCR0, *str_val);
                self.load_gp(X_SCR1, *idx);
                let lbl_ext = self.buf.new_label();
                let lbl_done = self.buf.new_label();
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_w(X_SCR2, X_SCR0);
                    a.add_x(X_SCR2, X_CAGE, X_SCR2);
                    a.ldrb_w(X_SCR3, X_SCR2, 0);
                    a.cmp_w_imm(X_SCR3, CELL_STRING_INLINE as u32);
                    a.b_cond(ArmCond::Ne, lbl_ext);
                    a.mov_w(X_SCR1, X_SCR1);
                    a.add_x(X_SCR2, X_SCR2, X_SCR1);
                    a.ldrb_w(X_SCR0, X_SCR2, STR_INLINE_OFF_DATA as u32);
                    a.b(lbl_done);

                    a.buf.bind(lbl_ext);
                    a.ldr_w(X_SCR0, X_SCR2, STR_EXT_OFF_EPT as u32);
                    a.mov_imm64(X_SCR3, ibex_heap::ept_core::EPT_INDEX_MASK as u64);
                    a.and_w(X_SCR3, X_SCR0, X_SCR3);
                    a.lsl_w_imm(X_SCR3, X_SCR3, 4);
                    a.mov_imm64(X_SCR2, ibex_heap::ept_core::EPT_ARENA_BIT as u64);
                    a.and_w(X_SCR0, X_SCR0, X_SCR2);
                    let lbl_arena = a.buf.new_label();
                    let lbl_load = a.buf.new_label();
                    a.cbnz_w(X_SCR0, lbl_arena);
                    a.ldr_x(X_SCR2, X_VM, VM_OFF_EPT_ENTRIES as u32);
                    a.b(lbl_load);
                    a.buf.bind(lbl_arena);
                    a.ldr_x(X_SCR2, X_VM, VM_OFF_ARENA_EPT_ENTRIES as u32);
                    a.buf.bind(lbl_load);
                    a.add_x(X_SCR2, X_SCR2, X_SCR3);
                    a.ldr_x(X_SCR2, X_SCR2, 0);
                    a.mov_w(X_SCR1, X_SCR1);
                    a.add_x(X_SCR2, X_SCR2, X_SCR1);
                    a.ldrb_w(X_SCR0, X_SCR2, 0);
                    a.buf.bind(lbl_done);
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::LoadObjSlot { obj, slot } => {
                self.load_gp(X_SCR0, *obj);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_w(X_SCR0, X_SCR0);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, (OBJ_OFF_SLOTS + (*slot as usize) * 4) as u32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, X_SCR0);
            }
            HirOp::LoadObjOverflowSlot { obj, ov_slot, deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *obj);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_w(X_SCR0, X_SCR0);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, OBJ_OFF_OVERFLOW as u32);
                    a.cbz_w(X_SCR0, dlbl);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR1, X_SCR0, SVA_OFF_LEN as u32);
                    a.cmp_w_imm(X_SCR1, (*ov_slot as u32) + 1);
                    a.b_cond(ArmCond::Cc, dlbl);
                    a.ldr_w(X_SCR0, X_SCR0, (SVA_OFF_DATA + (*ov_slot as usize) * 4) as u32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GetUpval(idx) => {
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.ldr_w(X_SCR0, X_FP, FP_OFF_CLOSURE as u32);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, (CL_OFF_UPVALS + (*idx as usize) * 4) as u32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, X_SCR0);
            }
            HirOp::LoadCell(cell) => {
                self.load_gp(X_SCR0, *cell);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_w(X_SCR0, X_SCR0);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, UPVAL_OFF_VALUE as u32);
                }
                self.emit_unpack_sv_scr0();
                self.store_gp(dst, X_SCR0);
            }
            HirOp::GetLength { obj, deopt } => {
                let lbl_slow = self.buf.new_label();
                let lbl_done = self.buf.new_label();
                let dlbl = self.alloc_deopt_stub(*deopt);
                self.load_gp(X_SCR0, *obj);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                    a.and_x(X_SCR2, X_SCR0, X_SCR1);
                    a.mov_imm64(X_SCR1, VAL_PTAG_STRING);
                    a.cmp_x(X_SCR2, X_SCR1);
                    a.b_cond(ArmCond::Ne, lbl_slow);
                    a.mov_w(X_SCR0, X_SCR0);
                    a.add_x(X_SCR0, X_CAGE, X_SCR0);
                    a.ldr_w(X_SCR0, X_SCR0, 4);
                    a.scvtf_d_w(D_SCR0, X_SCR0);
                    a.fmov_x_d(X_SCR0, D_SCR0);
                    a.b(lbl_done);
                }
                self.buf.set_section(Section::Far);
                self.buf.bind(lbl_slow);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.str_x(X_FP, X_VM, VM_OFF_FP as u32);
                    a.mov_x(1, X_SCR0);
                    a.mov_x(0, X_VM);
                }
                self.emit_call_helper(JitHelperId::SlowGetLength);
                {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.ldr_w(X_SCR1, X_VM, VM_OFF_STATUS as u32);
                    a.cbnz_w(X_SCR1, dlbl);
                    a.mov_x(X_SCR0, 0);
                    a.b(lbl_done);
                }
                self.buf.set_section(Section::Hot);
                self.buf.bind(lbl_done);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::F64Bin { op, a: va, b: vb } => {
                self.load_fp(D_SCR0, *va);
                self.load_fp(D_SCR1, *vb);
                match op {
                    NumBinOp::Add => Arm64Asm::new(&mut self.buf).fadd_d(D_SCR0, D_SCR0, D_SCR1),
                    NumBinOp::Sub => Arm64Asm::new(&mut self.buf).fsub_d(D_SCR0, D_SCR0, D_SCR1),
                    NumBinOp::Mul => Arm64Asm::new(&mut self.buf).fmul_d(D_SCR0, D_SCR0, D_SCR1),
                    NumBinOp::Div => Arm64Asm::new(&mut self.buf).fdiv_d(D_SCR0, D_SCR0, D_SCR1),
                    NumBinOp::Mod => {
                        {
                            let mut a = Arm64Asm::new(&mut self.buf);
                            a.mov_x(0, X_VM);
                            a.mov_imm64(1, 4);
                            a.fmov_x_d(2, D_SCR0);
                            a.fmov_x_d(3, D_SCR1);
                        }
                        self.emit_call_helper(JitHelperId::SlowNumBinop);
                        Arm64Asm::new(&mut self.buf).fmov_d_x(D_SCR0, 0);
                    }
                }
                self.store_fp(dst, D_SCR0);
            }
            HirOp::F64Neg(v) => {
                self.load_fp(D_SCR0, *v);
                Arm64Asm::new(&mut self.buf).fneg_d(D_SCR0, D_SCR0);
                self.store_fp(dst, D_SCR0);
            }
            HirOp::F64Abs(v) => {
                self.load_fp(D_SCR0, *v);
                Arm64Asm::new(&mut self.buf).fabs_d(D_SCR0, D_SCR0);
                self.store_fp(dst, D_SCR0);
            }
            HirOp::F64Sqrt(v) => {
                self.load_fp(D_SCR0, *v);
                Arm64Asm::new(&mut self.buf).fsqrt_d(D_SCR0, D_SCR0);
                self.store_fp(dst, D_SCR0);
            }
            HirOp::F64Floor(v) => {
                self.load_fp(D_SCR0, *v);
                Arm64Asm::new(&mut self.buf).frintm_d(D_SCR0, D_SCR0);
                self.store_fp(dst, D_SCR0);
            }
            HirOp::F64Cmp { op, a: va, b: vb } => {
                self.load_fp(D_SCR0, *va);
                self.load_fp(D_SCR1, *vb);
                let mut a = Arm64Asm::new(&mut self.buf);
                match op {
                    CmpOp::Lt => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Cc); // MI (N=1) = signed/ordered less; actually on ARM64 FCMP sets N=1,C=0,V=0 for <, N=0,C=1,V=1 for NaN! Cc (C=0) is true ONLY for <!
                    }
                    CmpOp::Le => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Ls); // C=0 || Z=1 -> true for <=, false for NaN (C=1,Z=0)!
                    }
                    CmpOp::Gt => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Gt); // Z=0 && N==V -> true for >, false for NaN (N=0,V=1)!
                    }
                    CmpOp::Ge => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Ge); // N==V -> true for >=, false for NaN!
                    }
                    CmpOp::Eq => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Eq); // Z=1 -> true for ==, false for NaN (Z=0)!
                    }
                    CmpOp::Neq => {
                        a.fcmp_d(D_SCR0, D_SCR1);
                        a.cset_w(X_SCR0, ArmCond::Ne); // Z=0 -> true for != AND NaN!
                    }
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::I32Bin { op, a: va, b: vb } => {
                self.load_gp(X_SCR0, *va);
                self.load_gp(X_SCR1, *vb);
                let mut a = Arm64Asm::new(&mut self.buf);
                match op {
                    IntBinOp::Add => a.add_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::Sub => a.sub_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::Mul => a.mul_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::BitAnd => a.and_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::BitOr => a.orr_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::BitXor => a.eor_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::Shl => a.lslv_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::Shr => a.asrv_w(X_SCR0, X_SCR0, X_SCR1),
                    IntBinOp::UShr => a.lsrv_w(X_SCR0, X_SCR0, X_SCR1),
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::I32BitNot(v) => {
                self.load_gp(X_SCR0, *v);
                Arm64Asm::new(&mut self.buf).mvn_w(X_SCR0, X_SCR0);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::I32Cmp { op, a: va, b: vb } => {
                self.load_gp(X_SCR0, *va);
                self.load_gp(X_SCR1, *vb);
                let cc = match op {
                    CmpOp::Lt => ArmCond::Lt,
                    CmpOp::Le => ArmCond::Le,
                    CmpOp::Gt => ArmCond::Gt,
                    CmpOp::Ge => ArmCond::Ge,
                    CmpOp::Eq => ArmCond::Eq,
                    CmpOp::Neq => ArmCond::Ne,
                };
                let mut a = Arm64Asm::new(&mut self.buf);
                a.cmp_w(X_SCR0, X_SCR1);
                a.cset_w(X_SCR0, cc);
                self.store_gp(dst, X_SCR0);
            }
            HirOp::TaggedTypeOf(val) => {
                self.load_gp(1, *val);
                Arm64Asm::new(&mut self.buf).mov_x(0, X_VM);
                self.emit_call_helper(JitHelperId::SlowTypeof);
                self.store_gp(dst, 0);
            }
            HirOp::TaggedIsTypeOf { val, tag } => {
                use ibex_bc::spec::*;
                let negate = (*tag & TYPEOF_TAG_NEGATE) != 0;
                let base_tag = *tag & !TYPEOF_TAG_NEGATE;
                self.load_gp(X_SCR0, *val);
                let mut a = Arm64Asm::new(&mut self.buf);
                match base_tag {
                    TYPEOF_TAG_NUMBER => {
                        a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
                        a.cmp_x(X_SCR0, X_SCR1);
                        a.cset_w(X_SCR0, if negate { ArmCond::Cs } else { ArmCond::Cc });
                    }
                    TYPEOF_TAG_UNDEFINED => {
                        a.mov_imm64(X_SCR1, VAL_ETAG_UNDEFINED);
                        a.cmp_x(X_SCR0, X_SCR1);
                        a.cset_w(X_SCR0, if negate { ArmCond::Ne } else { ArmCond::Eq });
                    }
                    TYPEOF_TAG_BOOLEAN => {
                        a.mov_imm64(X_SCR1, !1u64);
                        a.and_x(X_SCR0, X_SCR0, X_SCR1);
                        a.mov_imm64(X_SCR1, VAL_ETAG_FALSE);
                        a.cmp_x(X_SCR0, X_SCR1);
                        a.cset_w(X_SCR0, if negate { ArmCond::Ne } else { ArmCond::Eq });
                    }
                    TYPEOF_TAG_STRING => {
                        a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                        a.and_x(X_SCR0, X_SCR0, X_SCR1);
                        a.mov_imm64(X_SCR1, VAL_PTAG_STRING);
                        a.cmp_x(X_SCR0, X_SCR1);
                        a.cset_w(X_SCR0, if negate { ArmCond::Ne } else { ArmCond::Eq });
                    }
                    TYPEOF_TAG_IS_OBJECT => {
                        a.mov_imm64(X_SCR1, VAL_PTAG_MASK);
                        a.and_x(X_SCR0, X_SCR0, X_SCR1);
                        a.mov_imm64(X_SCR1, VAL_PTAG_OBJECT);
                        a.cmp_x(X_SCR0, X_SCR1);
                        a.cset_w(X_SCR0, if negate { ArmCond::Ne } else { ArmCond::Eq });
                    }
                    _ => a.mov_imm64(X_SCR0, u64::from(negate)),
                }
                self.store_gp(dst, X_SCR0);
            }
            HirOp::TaggedStrictEq { a: va, b: vb } | HirOp::TaggedStrictNeq { a: va, b: vb } => {
                let is_neq = matches!(inst.op, HirOp::TaggedStrictNeq { .. });
                self.load_gp(1, *va);
                self.load_gp(2, *vb);
                Arm64Asm::new(&mut self.buf).mov_x(0, X_VM);
                self.emit_call_helper(JitHelperId::SlowStrictEq);
                if is_neq {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.mov_imm64(X_SCR1, 1);
                    a.eor_w(0, 0, X_SCR1);
                }
                self.store_gp(dst, 0);
            }
            HirOp::ToTruthy(val) => {
                self.load_gp(1, *val);
                Arm64Asm::new(&mut self.buf).mov_x(0, X_VM);
                self.emit_call_helper(JitHelperId::SlowToBool);
                self.store_gp(dst, 0);
            }
            HirOp::FuelCheck { deopt, .. } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.ldr_w(X_SCR0, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
                a.cbz_w(X_SCR0, dlbl);
                a.sub_w_imm(X_SCR0, X_SCR0, 1);
                a.str_w(X_SCR0, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
                a.cbz_w(X_SCR0, dlbl);
            }
            HirOp::Deopt { deopt } => {
                let dlbl = self.alloc_deopt_stub(*deopt);
                Arm64Asm::new(&mut self.buf).b(dlbl);
            }
            other => {
                if let Some(did) = crate::rules::inst_deopt_id(other) {
                    let dlbl = self.alloc_deopt_stub(did);
                    Arm64Asm::new(&mut self.buf).b(dlbl);
                } else {
                    return Err(format!("aarch64 backend unsupported non-deopt op: {other:?}"));
                }
            }
        }
        Ok(())
    }

    fn emit_all_deopt_stubs(&mut self) {
        self.buf.set_section(Section::Far);
        let stubs = self.deopt_stubs.clone();
        for (lbl, deopt_id) in stubs {
            self.buf.bind(lbl);
            let d = self.hir.deopts[deopt_id as usize].clone();
            for &(bc_reg, val_id) in &d.reg_map {
                self.materialize_val_to_scr0(val_id);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.ldr_x(X_FP_REGS, X_FP, FP_OFF_REGS as u32);
                a.str_x(X_SCR0, X_FP_REGS, (bc_reg as u32) * 8);
            }
            let nroots = self.lir.num_root_slots as u32;
            {
                let mut a = Arm64Asm::new(&mut self.buf);
                if nroots > 0 {
                    a.str_x(X_ROOTS, X_VM, VM_OFF_JIT_ROOT_SP as u32);
                }
                a.mov_x(0, X_VM);
                a.mov_x(1, X_FP);
                a.mov_imm64(2, d.bc_pc as u64);
                a.mov_x(3, X_OUT);
            }
            self.emit_call_helper(JitHelperId::DeoptToInterp);
            self.emit_epilogue_return_w0();
        }
    }
}
