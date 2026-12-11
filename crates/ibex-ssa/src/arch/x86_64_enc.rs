//! Low-level x86-64 machine-code instruction encoder primitives (`arch/x86_64_enc.rs`).
//!
//! Kept in a dedicated file alongside `arch/x86_64.rs` so both stay well under the 1,500-line cap.

use super::{CodeBuf, FixupKind, Label};

/// x86-64 64-bit general-purpose register encoding (`0..=15`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Gpr {
    Rax = 0,
    Rcx = 1,
    Rdx = 2,
    Rbx = 3,
    Rsp = 4,
    Rbp = 5,
    Rsi = 6,
    Rdi = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
}

/// x86-64 XMM register encoding (`0..=15`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Xmm {
    Xmm0 = 0,
    Xmm1 = 1,
    Xmm2 = 2,
    Xmm3 = 3,
    Xmm4 = 4,
    Xmm5 = 5,
    Xmm6 = 6,
    Xmm7 = 7,
    Xmm8 = 8,
    Xmm9 = 9,
    Xmm10 = 10,
    Xmm11 = 11,
    Xmm12 = 12,
    Xmm13 = 13,
    Xmm14 = 14,
    Xmm15 = 15,
}

/// x86-64 condition codes (`0x0..=0xF`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cc {
    B = 0x2,  // unsigned < (CF=1)
    Ae = 0x3, // unsigned >= (CF=0)
    E = 0x4,  // == (ZF=1)
    Ne = 0x5, // != (ZF=0)
    Be = 0x6, // unsigned <= (CF=1 || ZF=1)
    A = 0x7,  // unsigned > (CF=0 && ZF=0)
    P = 0xA,  // parity / unordered NaN (PF=1)
    Np = 0xB, // not parity (PF=0)
    L = 0xC,  // signed <
    Ge = 0xD, // signed >=
    Le = 0xE, // signed <=
    G = 0xF,  // signed >
}

pub struct X64Asm<'a> {
    pub buf: &'a mut CodeBuf,
}

impl<'a> X64Asm<'a> {
    pub fn new(buf: &'a mut CodeBuf) -> Self {
        Self { buf }
    }

    #[inline]
    fn rex(&mut self, w: bool, r: u8, x: u8, b: u8) {
        let mut byte = 0x40u8;
        if w { byte |= 0x08; }
        if (r & 8) != 0 { byte |= 0x04; }
        if (x & 8) != 0 { byte |= 0x02; }
        if (b & 8) != 0 { byte |= 0x01; }
        if byte != 0x40 {
            self.buf.emit_u8(byte);
        }
    }

    #[inline]
    fn rex_force(&mut self, w: bool, r: u8, x: u8, b: u8) {
        let mut byte = 0x40u8;
        if w { byte |= 0x08; }
        if (r & 8) != 0 { byte |= 0x04; }
        if (x & 8) != 0 { byte |= 0x02; }
        if (b & 8) != 0 { byte |= 0x01; }
        self.buf.emit_u8(byte);
    }

    /// Emit ModRM + SIB + disp for `[base + disp]`.
    fn emit_modrm_disp(&mut self, reg: u8, base: Gpr, disp: i32) {
        let r = reg & 7;
        let b = (base as u8) & 7;
        let needs_sib = b == 4; // rsp / r12
        if disp == 0 && b != 5 {
            // rbp / r13 requires disp8=0
            self.buf.emit_u8((r << 3) | b);
            if needs_sib {
                self.buf.emit_u8(0x24);
            }
        } else if (-128..=127).contains(&disp) {
            self.buf.emit_u8(0x40 | (r << 3) | b);
            if needs_sib {
                self.buf.emit_u8(0x24);
            }
            self.buf.emit_u8(disp as i8 as u8);
        } else {
            self.buf.emit_u8(0x80 | (r << 3) | b);
            if needs_sib {
                self.buf.emit_u8(0x24);
            }
            self.buf.emit_i32(disp);
        }
    }

    /// Emit ModRM + SIB + disp for `[base + idx * scale + disp]` (`scale` in `{1,2,4,8}`, `idx != Rsp`).
    fn emit_modrm_sib(&mut self, reg: u8, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        debug_assert!(idx != Gpr::Rsp);
        let r = reg & 7;
        let b = (base as u8) & 7;
        let ix = (idx as u8) & 7;
        let sc = match scale {
            1 => 0u8,
            2 => 1u8,
            4 => 2u8,
            8 => 3u8,
            _ => panic!("bad SIB scale {scale}"),
        };
        let sib = (sc << 6) | (ix << 3) | b;
        if disp == 0 && b != 5 {
            self.buf.emit_u8((r << 3) | 4);
            self.buf.emit_u8(sib);
        } else if (-128..=127).contains(&disp) {
            self.buf.emit_u8(0x40 | (r << 3) | 4);
            self.buf.emit_u8(sib);
            self.buf.emit_u8(disp as i8 as u8);
        } else {
            self.buf.emit_u8(0x80 | (r << 3) | 4);
            self.buf.emit_u8(sib);
            self.buf.emit_i32(disp);
        }
    }

    pub fn push(&mut self, r: Gpr) {
        self.rex(false, 0, 0, r as u8);
        self.buf.emit_u8(0x50 | ((r as u8) & 7));
    }

    pub fn pop(&mut self, r: Gpr) {
        self.rex(false, 0, 0, r as u8);
        self.buf.emit_u8(0x58 | ((r as u8) & 7));
    }

    pub fn ret(&mut self) {
        self.buf.emit_u8(0xC3);
    }

    pub fn mov_rr(&mut self, dst: Gpr, src: Gpr) {
        if dst == src {
            return;
        }
        self.rex(true, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x89);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn mov32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x89);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn mov_ri64(&mut self, dst: Gpr, imm: u64) {
        if imm == 0 {
            self.xor32_rr(dst, dst);
        } else if imm <= u32::MAX as u64 {
            self.rex(false, 0, 0, dst as u8);
            self.buf.emit_u8(0xB8 | ((dst as u8) & 7));
            self.buf.emit_u32(imm as u32);
        } else if (imm as i64) >= i32::MIN as i64 && (imm as i64) <= i32::MAX as i64 {
            self.rex(true, 0, 0, dst as u8);
            self.buf.emit_u8(0xC7);
            self.buf.emit_u8(0xC0 | ((dst as u8) & 7));
            self.buf.emit_i32(imm as i32);
        } else {
            self.rex(true, 0, 0, dst as u8);
            self.buf.emit_u8(0xB8 | ((dst as u8) & 7));
            self.buf.emit_u64(imm);
        }
    }

    pub fn mov_ri32(&mut self, dst: Gpr, imm: i32) {
        if imm == 0 {
            self.xor32_rr(dst, dst);
        } else {
            self.rex(false, 0, 0, dst as u8);
            self.buf.emit_u8(0xB8 | ((dst as u8) & 7));
            self.buf.emit_u32(imm as u32);
        }
    }

    pub fn mov_rm64(&mut self, dst: Gpr, base: Gpr, disp: i32) {
        self.rex(true, dst as u8, 0, base as u8);
        self.buf.emit_u8(0x8B);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn mov_rm32(&mut self, dst: Gpr, base: Gpr, disp: i32) {
        self.rex(false, dst as u8, 0, base as u8);
        self.buf.emit_u8(0x8B);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn movzx_rm8(&mut self, dst: Gpr, base: Gpr, disp: i32) {
        self.rex(false, dst as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, 0xB6]);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn movzx_rm16(&mut self, dst: Gpr, base: Gpr, disp: i32) {
        self.rex(false, dst as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, 0xB7]);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn movzx_rm8_sib(&mut self, dst: Gpr, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        self.rex(false, dst as u8, idx as u8, base as u8);
        self.buf.emit_bytes(&[0x0F, 0xB6]);
        self.emit_modrm_sib(dst as u8, base, idx, scale, disp);
    }

    pub fn movzx_rm16_sib(&mut self, dst: Gpr, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        self.rex(false, dst as u8, idx as u8, base as u8);
        self.buf.emit_bytes(&[0x0F, 0xB7]);
        self.emit_modrm_sib(dst as u8, base, idx, scale, disp);
    }

    pub fn mov_mr16_sib(&mut self, base: Gpr, idx: Gpr, scale: u8, disp: i32, src: Gpr) {
        self.buf.emit_u8(0x66);
        self.rex(false, src as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x89);
        self.emit_modrm_sib(src as u8, base, idx, scale, disp);
    }

    /// `rol r16, 8` (16-bit byte swap for big-endian `DataView.getUint16` / `setUint16`!).
    pub fn rol16_8(&mut self, dst: Gpr) {
        self.buf.emit_u8(0x66);
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xC1);
        self.buf.emit_u8(0xC0 | ((dst as u8) & 7));
        self.buf.emit_u8(8);
    }

    /// `bswap r64` (64-bit byte swap for big-endian `DataView.getFloat64` / `setFloat64`!).
    pub fn bswap64(&mut self, dst: Gpr) {
        self.rex(true, 0, 0, dst as u8);
        self.buf.emit_u8(0x0F);
        self.buf.emit_u8(0xC8 | ((dst as u8) & 7));
    }

    pub fn mov_rm32_sib(&mut self, dst: Gpr, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        self.rex(false, dst as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x8B);
        self.emit_modrm_sib(dst as u8, base, idx, scale, disp);
    }

    pub fn mov_rm64_sib(&mut self, dst: Gpr, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        self.rex(true, dst as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x8B);
        self.emit_modrm_sib(dst as u8, base, idx, scale, disp);
    }

    pub fn mov_mr64(&mut self, base: Gpr, disp: i32, src: Gpr) {
        self.rex(true, src as u8, 0, base as u8);
        self.buf.emit_u8(0x89);
        self.emit_modrm_disp(src as u8, base, disp);
    }

    pub fn mov_mr32(&mut self, base: Gpr, disp: i32, src: Gpr) {
        self.rex(false, src as u8, 0, base as u8);
        self.buf.emit_u8(0x89);
        self.emit_modrm_disp(src as u8, base, disp);
    }

    pub fn mov_mr32_sib(&mut self, base: Gpr, idx: Gpr, scale: u8, disp: i32, src: Gpr) {
        self.rex(false, src as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x89);
        self.emit_modrm_sib(src as u8, base, idx, scale, disp);
    }

    pub fn mov_mr64_sib(&mut self, base: Gpr, idx: Gpr, scale: u8, disp: i32, src: Gpr) {
        self.rex(true, src as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x89);
        self.emit_modrm_sib(src as u8, base, idx, scale, disp);
    }

    pub fn or32_ri(&mut self, dst: Gpr, imm: u32) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0x81);
        self.buf.emit_u8(0xC8 | ((dst as u8) & 7));
        self.buf.emit_u32(imm);
    }

    pub fn lea(&mut self, dst: Gpr, base: Gpr, disp: i32) {
        self.rex(true, dst as u8, 0, base as u8);
        self.buf.emit_u8(0x8D);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn lea_sib(&mut self, dst: Gpr, base: Gpr, idx: Gpr, scale: u8, disp: i32) {
        self.rex(true, dst as u8, idx as u8, base as u8);
        self.buf.emit_u8(0x8D);
        self.emit_modrm_sib(dst as u8, base, idx, scale, disp);
    }

    pub fn add_ri32(&mut self, dst: Gpr, imm: i32) {
        if imm == 0 {
            return;
        }
        self.rex(true, 0, 0, dst as u8);
        if (-128..=127).contains(&imm) {
            self.buf.emit_u8(0x83);
            self.buf.emit_u8(0xC0 | ((dst as u8) & 7));
            self.buf.emit_u8(imm as i8 as u8);
        } else {
            self.buf.emit_u8(0x81);
            self.buf.emit_u8(0xC0 | ((dst as u8) & 7));
            self.buf.emit_i32(imm);
        }
    }

    pub fn sub_ri32(&mut self, dst: Gpr, imm: i32) {
        if imm == 0 {
            return;
        }
        self.rex(true, 0, 0, dst as u8);
        if (-128..=127).contains(&imm) {
            self.buf.emit_u8(0x83);
            self.buf.emit_u8(0xE8 | ((dst as u8) & 7));
            self.buf.emit_u8(imm as i8 as u8);
        } else {
            self.buf.emit_u8(0x81);
            self.buf.emit_u8(0xE8 | ((dst as u8) & 7));
            self.buf.emit_i32(imm);
        }
    }

    /// `lea dst, [rip + target_label]` (7-byte RIP-relative address load, position-independent!).
    pub fn lea_rip_label(&mut self, dst: Gpr, target: Label) {
        self.rex(true, dst as u8, 0, 0);
        self.buf.emit_u8(0x8D);
        // ModRM: mod=00, reg=dst&7, rm=101 (RIP+disp32)
        self.buf.emit_u8((((dst as u8) & 7) << 3) | 0x05);
        let patch_off = self.buf.cur_buf().len();
        self.buf.emit_i32(0);
        self.buf.record_fixup(patch_off, target, FixupKind::X86Rel32);
    }

    pub fn add_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(true, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x01);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn or_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(true, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x09);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn and_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(true, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x21);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn xor32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x31);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn add32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x01);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn sub32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x29);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn and32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x21);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn or32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, src as u8, 0, dst as u8);
        self.buf.emit_u8(0x09);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn imul32_rr(&mut self, dst: Gpr, src: Gpr) {
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0xAF]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    pub fn imul32_rri(&mut self, dst: Gpr, src: Gpr, imm: u32) {
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_u8(0x69);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
        self.buf.emit_u32(imm);
    }

    pub fn not32(&mut self, dst: Gpr) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xF7);
        self.buf.emit_u8(0xD0 | ((dst as u8) & 7));
    }

    pub fn shl32_cl(&mut self, dst: Gpr) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xD3);
        self.buf.emit_u8(0xE0 | ((dst as u8) & 7));
    }

    pub fn sar32_cl(&mut self, dst: Gpr) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xD3);
        self.buf.emit_u8(0xF8 | ((dst as u8) & 7));
    }

    pub fn shr32_cl(&mut self, dst: Gpr) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xD3);
        self.buf.emit_u8(0xE8 | ((dst as u8) & 7));
    }

    pub fn sar32_imm(&mut self, dst: Gpr, imm: u8) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xC1);
        self.buf.emit_u8(0xF8 | ((dst as u8) & 7));
        self.buf.emit_u8(imm);
    }

    pub fn shr32_imm(&mut self, dst: Gpr, imm: u8) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xC1);
        self.buf.emit_u8(0xE8 | ((dst as u8) & 7));
        self.buf.emit_u8(imm);
    }

    pub fn shl32_imm(&mut self, dst: Gpr, imm: u8) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0xC1);
        self.buf.emit_u8(0xE0 | ((dst as u8) & 7));
        self.buf.emit_u8(imm);
    }

    pub fn shl_imm(&mut self, dst: Gpr, imm: u8) {
        self.rex(true, 0, 0, dst as u8);
        self.buf.emit_u8(0xC1);
        self.buf.emit_u8(0xE0 | ((dst as u8) & 7));
        self.buf.emit_u8(imm);
    }

    pub fn and32_ri(&mut self, dst: Gpr, imm: u32) {
        self.rex(false, 0, 0, dst as u8);
        self.buf.emit_u8(0x81);
        self.buf.emit_u8(0xE0 | ((dst as u8) & 7));
        self.buf.emit_u32(imm);
    }

    pub fn test_rr(&mut self, a: Gpr, b: Gpr) {
        self.rex(true, b as u8, 0, a as u8);
        self.buf.emit_u8(0x85);
        self.buf.emit_u8(0xC0 | (((b as u8) & 7) << 3) | ((a as u8) & 7));
    }

    pub fn cmp_rr(&mut self, a: Gpr, b: Gpr) {
        self.rex(true, b as u8, 0, a as u8);
        self.buf.emit_u8(0x39);
        self.buf.emit_u8(0xC0 | (((b as u8) & 7) << 3) | ((a as u8) & 7));
    }

    pub fn cmp32_rr(&mut self, a: Gpr, b: Gpr) {
        self.rex(false, b as u8, 0, a as u8);
        self.buf.emit_u8(0x39);
        self.buf.emit_u8(0xC0 | (((b as u8) & 7) << 3) | ((a as u8) & 7));
    }

    pub fn cmp32_ri(&mut self, a: Gpr, imm: i32) {
        self.rex(false, 0, 0, a as u8);
        if (-128..=127).contains(&imm) {
            self.buf.emit_u8(0x83);
            self.buf.emit_u8(0xF8 | ((a as u8) & 7));
            self.buf.emit_u8(imm as i8 as u8);
        } else {
            self.buf.emit_u8(0x81);
            self.buf.emit_u8(0xF8 | ((a as u8) & 7));
            self.buf.emit_i32(imm);
        }
    }

    pub fn test32_rr(&mut self, a: Gpr, b: Gpr) {
        self.rex(false, b as u8, 0, a as u8);
        self.buf.emit_u8(0x85);
        self.buf.emit_u8(0xC0 | (((b as u8) & 7) << 3) | ((a as u8) & 7));
    }

    pub fn test32_ri(&mut self, a: Gpr, imm: u32) {
        self.rex(false, 0, 0, a as u8);
        self.buf.emit_u8(0xF7);
        self.buf.emit_u8(0xC0 | ((a as u8) & 7));
        self.buf.emit_u32(imm);
    }

    pub fn setcc_raw(&mut self, cc: Cc, dst: Gpr) {
        self.rex_force(false, 0, 0, dst as u8);
        self.buf.emit_bytes(&[0x0F, 0x90 | (cc as u8)]);
        self.buf.emit_u8(0xC0 | ((dst as u8) & 7));
    }

    pub fn setcc(&mut self, cc: Cc, dst: Gpr) {
        self.setcc_raw(cc, dst);
        self.and32_ri(dst, 1);
    }

    pub fn dec_m32(&mut self, base: Gpr, disp: i32) {
        self.rex(false, 0, 0, base as u8);
        self.buf.emit_u8(0xFF);
        self.emit_modrm_disp(1, base, disp);
    }

    pub fn jmp(&mut self, target: Label) {
        self.buf.emit_u8(0xE9);
        let patch = self.buf.cur_buf().len();
        self.buf.emit_i32(0);
        self.buf.record_fixup(patch, target, FixupKind::X86Rel32);
    }

    pub fn jcc(&mut self, cc: Cc, target: Label) {
        self.buf.emit_bytes(&[0x0F, 0x80 | (cc as u8)]);
        let patch = self.buf.cur_buf().len();
        self.buf.emit_i32(0);
        self.buf.record_fixup(patch, target, FixupKind::X86Rel32);
    }

    pub fn call_r(&mut self, target: Gpr) {
        self.rex(false, 0, 0, target as u8);
        self.buf.emit_u8(0xFF);
        self.buf.emit_u8(0xD0 | ((target as u8) & 7));
    }

    pub fn call_rel(&mut self, target: Label) {
        self.buf.emit_u8(0xE8);
        let patch = self.buf.cur_buf().len();
        self.buf.emit_i32(0);
        self.buf.record_fixup(patch, target, FixupKind::X86Rel32);
    }

    // --- SSE2 Scalar Double (f64) Instructions ---
    pub fn movq_xmm_gpr(&mut self, dst: Xmm, src: Gpr) {
        self.buf.emit_u8(0x66);
        self.rex(true, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x6E]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    pub fn movq_gpr_xmm(&mut self, dst: Gpr, src: Xmm) {
        self.buf.emit_u8(0x66);
        self.rex(true, src as u8, 0, dst as u8);
        self.buf.emit_bytes(&[0x0F, 0x7E]);
        self.buf.emit_u8(0xC0 | (((src as u8) & 7) << 3) | ((dst as u8) & 7));
    }

    pub fn movsd_rr(&mut self, dst: Xmm, src: Xmm) {
        if dst == src {
            return;
        }
        self.buf.emit_u8(0xF2);
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x10]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    pub fn movsd_rm(&mut self, dst: Xmm, base: Gpr, disp: i32) {
        self.buf.emit_u8(0xF2);
        self.rex(false, dst as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, 0x10]);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn movsd_mr(&mut self, base: Gpr, disp: i32, src: Xmm) {
        self.buf.emit_u8(0xF2);
        self.rex(false, src as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, 0x11]);
        self.emit_modrm_disp(src as u8, base, disp);
    }

    /// `punpcklqdq dst, src` (splats low 64-bit lane into both 64-bit lanes of a 128-bit XMM reg).
    pub fn punpcklqdq(&mut self, dst: Xmm, src: Xmm) {
        self.buf.emit_u8(0x66);
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x6C]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    /// `movdqu [base + disp], src` (128-bit unaligned store for fast `ETAG_UNDEFINED` register fills).
    pub fn movdqu_mr(&mut self, base: Gpr, disp: i32, src: Xmm) {
        self.buf.emit_u8(0xF3);
        self.rex(false, src as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, 0x7F]);
        self.emit_modrm_disp(src as u8, base, disp);
    }

    /// `movdqu [base + idx*scale + disp], src` (128-bit unaligned SIB store).
    pub fn movdqu_mr_sib(&mut self, base: Gpr, idx: Gpr, scale: u8, disp: i32, src: Xmm) {
        self.buf.emit_u8(0xF3);
        self.rex(false, src as u8, idx as u8, base as u8);
        self.buf.emit_bytes(&[0x0F, 0x7F]);
        self.emit_modrm_sib(src as u8, base, idx, scale, disp);
    }

    pub fn addsd(&mut self, dst: Xmm, src: Xmm) {
        self.sse2_f64_rr(0x58, dst, src);
    }
    pub fn subsd(&mut self, dst: Xmm, src: Xmm) {
        self.sse2_f64_rr(0x5C, dst, src);
    }
    pub fn mulsd(&mut self, dst: Xmm, src: Xmm) {
        self.sse2_f64_rr(0x59, dst, src);
    }
    pub fn divsd(&mut self, dst: Xmm, src: Xmm) {
        self.sse2_f64_rr(0x5E, dst, src);
    }
    pub fn sqrtsd(&mut self, dst: Xmm, src: Xmm) {
        self.sse2_f64_rr(0x51, dst, src);
    }
    pub fn addsd_rm(&mut self, dst: Xmm, base: Gpr, disp: i32) {
        self.sse2_f64_rm(0x58, dst, base, disp);
    }
    pub fn subsd_rm(&mut self, dst: Xmm, base: Gpr, disp: i32) {
        self.sse2_f64_rm(0x5C, dst, base, disp);
    }
    pub fn mulsd_rm(&mut self, dst: Xmm, base: Gpr, disp: i32) {
        self.sse2_f64_rm(0x59, dst, base, disp);
    }
    pub fn divsd_rm(&mut self, dst: Xmm, base: Gpr, disp: i32) {
        self.sse2_f64_rm(0x5E, dst, base, disp);
    }

    fn sse2_f64_rr(&mut self, op: u8, dst: Xmm, src: Xmm) {
        self.buf.emit_u8(0xF2);
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, op]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    fn sse2_f64_rm(&mut self, op: u8, dst: Xmm, base: Gpr, disp: i32) {
        self.buf.emit_u8(0xF2);
        self.rex(false, dst as u8, 0, base as u8);
        self.buf.emit_bytes(&[0x0F, op]);
        self.emit_modrm_disp(dst as u8, base, disp);
    }

    pub fn ucomisd(&mut self, a: Xmm, b: Xmm) {
        self.buf.emit_u8(0x66);
        self.rex(false, a as u8, 0, b as u8);
        self.buf.emit_bytes(&[0x0F, 0x2E]);
        self.buf.emit_u8(0xC0 | (((a as u8) & 7) << 3) | ((b as u8) & 7));
    }

    pub fn cvtsi2sd_r32(&mut self, dst: Xmm, src: Gpr) {
        self.buf.emit_u8(0xF2);
        self.rex(false, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x2A]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    pub fn cvtsi2sd_r64(&mut self, dst: Xmm, src: Gpr) {
        self.buf.emit_u8(0xF2);
        self.rex(true, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x2A]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    /// `cvttsd2si r64, xmm` (exact `ToInt32` for all finite `|d| < 2^63` via low 32 bits!).
    pub fn cvttsd2si_r64(&mut self, dst: Gpr, src: Xmm) {
        self.buf.emit_u8(0xF2);
        self.rex(true, dst as u8, 0, src as u8);
        self.buf.emit_bytes(&[0x0F, 0x2C]);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }

    pub fn movsxd_r64_r32(&mut self, dst: Gpr, src: Gpr) {
        self.rex(true, dst as u8, 0, src as u8);
        self.buf.emit_u8(0x63);
        self.buf.emit_u8(0xC0 | (((dst as u8) & 7) << 3) | ((src as u8) & 7));
    }
}
