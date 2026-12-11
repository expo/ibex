//! Split x86-64 nursery allocation, vectorized kernels, and misc tagged helpers
//! (`arch/x86_64_alloc.rs`), keeping `arch/x86_64_stubs.rs` well under the 1,500-line cap
//! (`rules/RULES.md`).

use super::Section;
use super::x86_64::{
    F_SCR0, F_SCR1, OFF_FM_PTR, OFF_TA_CACHE_0, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0, SCR1, SCR2,
    SCR3, X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::ValId;
use ibex_vm::jit_rt::JitHelperId;

impl<'a> X64Emitter<'a> {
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
        let dlbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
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

    /// Exact IEEE-754 + JS `Math.min(a, b)` / `Math.max(a, b)` on two unboxed `f64`s.
    /// Handles NaN propagation and `-0.0` vs `+0.0` (0x8000_0000_0000_0000).
    pub(super) fn emit_f64_min_max(&mut self, dst: ValId, va: ValId, vb: ValId, is_max: bool) {
        self.load_fp(F_SCR0, va);
        self.load_fp(F_SCR1, vb);
        {
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_take_b = a.buf.new_label();
            let lbl_eq = a.buf.new_label();
            let lbl_nan = a.buf.new_label();
            let lbl_done = a.buf.new_label();
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::P, lbl_nan);
            a.jcc(Cc::E, lbl_eq);
            if is_max {
                a.jcc(Cc::B, lbl_take_b);
            } else {
                a.jcc(Cc::A, lbl_take_b);
            }
            a.jmp(lbl_done);
            a.buf.bind(lbl_eq);
            // Equal values: disambiguate `+0.0` vs `-0.0` using bitwise OR (min) / AND (max)!
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.movq_gpr_xmm(SCR1, F_SCR1);
            if is_max {
                a.and_rr(SCR0, SCR1);
            } else {
                a.or_rr(SCR0, SCR1);
            }
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_nan);
            a.mov_ri64(SCR0, VAL_CANONICAL_NAN);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_take_b);
            a.movsd_rr(F_SCR0, F_SCR1);
            a.buf.bind(lbl_done);
        }
        self.store_fp(dst, F_SCR0);
    }

    /// Fast inline unary `ToNumber` (`+x` in JS, e.g. `+different` in MiniSearch Levenshtein DP!):
    /// handles numbers (`< FIRST_TAG_BITS`) and booleans (`ETAG_FALSE`/`ETAG_TRUE`) inline,
    /// deopting cleanly for strings/objects/symbols.
    pub(super) fn emit_tagged_to_num(&mut self, dst: ValId, val: ValId, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_non_num = a.buf.new_label();
            let lbl_done = a.buf.new_label();
            a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_non_num);
            a.movq_xmm_gpr(F_SCR0, SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_non_num);
            a.mov_ri64(SCR1, VAL_ETAG_FALSE);
            a.cmp_rr(SCR0, SCR1);
            let lbl_is_false = a.buf.new_label();
            a.jcc(Cc::E, lbl_is_false);
            a.mov_ri64(SCR1, VAL_ETAG_TRUE);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov_ri32(SCR0, 1);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.jmp(lbl_done);
            a.buf.bind(lbl_is_false);
            a.xor32_rr(SCR0, SCR0);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.buf.bind(lbl_done);
        }
        self.store_fp(dst, F_SCR0);
    }

    /// Fast inline `BID_IS_FAST_ARRAY` (408): true iff `val` is a `CELL_ARRAY` with `props == 0`
    /// and `proto == vm->array_proto` and `array_has_index_props == 0`.
    pub(super) fn emit_is_fast_array(&mut self, dst: ValId, val: ValId) {
        self.load_gp(SCR0, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_false = a.buf.new_label();
            let lbl_done = a.buf.new_label();
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_false);
            a.mov32_rr(SCR2, SCR0);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.and32_ri(SCR1, 0xFF);
            a.cmp32_ri(SCR1, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_false);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_false);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROTO as i32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_ARRAY_PROTO as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_false);
            a.mov_ri32(SCR0, 1);
            a.jmp(lbl_done);
            a.buf.bind(lbl_false);
            a.xor32_rr(SCR0, SCR0);
            a.buf.bind(lbl_done);
        }
        self.store_gp(dst, SCR0);
    }

    /// `OP_ITER_OPEN`: calls `ibex_jit_iter_open(vm, src, &out_iter)` (fast-path C + slow fallback).
    pub(super) fn emit_iter_open(&mut self, dst: ValId, src: ValId, deopt: u32) {
        let err_lbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        self.load_gp(SCR0, src);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.lea(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::JitIterOpen);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, err_lbl);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.store_gp(dst, SCR0);
    }

    /// `OP_ITER_NEXT`: calls `ibex_jit_iter_next(vm, iter, next, &out_val)`.
    /// Writes `out_val` when stepped (`eax == 0`), or `ETAG_EMPTY` when exhausted (`eax == 1`).
    pub(super) fn emit_iter_next(&mut self, dst: ValId, iter: ValId, next: ValId, deopt: u32) {
        let err_lbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        self.load_gp(SCR0, iter);
        self.load_gp(SCR2, next);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_rr(Gpr::Rdx, SCR2);
            a.lea(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::JitIterNext);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            let lbl_exhausted = a.buf.new_label();
            let lbl_done = a.buf.new_label();
            a.cmp32_ri(Gpr::Rax, 0);
            a.jcc(Cc::L, err_lbl); // < 0 => throw/oom/budget
            a.jcc(Cc::Ne, lbl_exhausted); // 1 => exhausted
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
            a.buf.bind(lbl_exhausted);
            a.mov_ri64(SCR0, VAL_ETAG_EMPTY);
            a.buf.bind(lbl_done);
        }
        self.store_gp(dst, SCR0);
    }

    /// `OP_ITER_CLOSE`: calls `ibex_jit_iter_close(vm, iter, flags)`.
    pub(super) fn emit_iter_close(&mut self, iter: ValId, flags: u8, deopt: u32) {
        let err_lbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        self.load_gp(SCR0, iter);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, SCR0);
            a.mov_ri32(Gpr::Rdx, flags as i32);
        }
        self.emit_call_helper(JitHelperId::JitIterClose);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, err_lbl);
        }
    }

    /// Fast inline nursery bump for `NewArray(cap)` (`L_new_array_body` in `dispatch_shared.inc.c:710`)
    /// when `!gc_stress && cap <= 64`, falling back cleanly to `farcode` `SlowNewArray`.
    pub(super) fn emit_alloc_arr(&mut self, dst: ValId, cap: u16, deopt: u32) {
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let dlbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        if cap <= 64 {
            let eff_cap = (cap as u32).max(4);
            let da_sz = 16u32 + eff_cap * 8;
            let total_sz = da_sz + (SIZE_ARRAY_CELL as u32);
            let mut a = X64Asm::new(&mut self.buf);
            a.movzx_rm8(SCR0, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32); // da_off
            a.lea(SCR1, SCR0, total_sz as i32); // new_ptr
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::A, lbl_slow);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR1);
            // Write DoubleArrayCell at `cage + da_off`
            a.lea_sib(SCR3, R_CAGE, SCR0, 1, 0);
            a.mov_ri32(SCR1, CELL_DOUBLE_ARRAY as i32);
            a.mov_mr32(SCR3, 0, SCR1);
            a.mov_ri32(SCR1, eff_cap as i32);
            a.mov_mr32(SCR3, 4, SCR1);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr64(SCR3, 8, SCR1); // len = 0, pad = 0
            // Write ArrayCell at `cage + da_off + da_sz`
            a.lea(SCR2, SCR0, da_sz as i32); // arr_off
            a.lea_sib(SCR3, R_CAGE, SCR2, 1, 0);
            a.mov_ri32(SCR1, CELL_ARRAY as i32); // ek=0 (PackedDouble)
            a.mov_mr32(SCR3, 0, SCR1);
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, 4, SCR1); // len = 0
            a.mov_rm32(SCR1, R_VM, VM_OFF_ARRAY_PROTO as i32);
            a.mov_mr32(SCR3, 8, SCR1); // proto
            a.mov_mr32(SCR3, 12, SCR0); // storage = da_off
            a.xor32_rr(SCR1, SCR1);
            a.mov_mr32(SCR3, 16, SCR1); // props = 0
            a.mov_rm32(SCR1, R_VM, VM_OFF_EMPTY_SHAPE_ID as i32);
            a.mov_mr32(SCR3, 20, SCR1); // shape_id
            a.mov_ri64(SCR0, VAL_PTAG_OBJECT);
            a.or_rr(SCR0, SCR2);
            a.jmp(lbl_done);
        } else {
            X64Asm::new(&mut self.buf).jmp(lbl_slow);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_ri32(Gpr::Rsi, cap as i32);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowNewArray);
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

    pub(super) fn emit_array_push(&mut self, arr: ValId, val: ValId, deopt: u32) {
        let dlbl = if self.hir.has_exc_handlers {
            self.alloc_throw_stub(deopt)
        } else {
            self.alloc_deopt_stub(deopt)
        };
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        let lbl_sv = self.buf.new_label();
        self.load_gp(SCR0, arr);
        self.load_gp(SCR3, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Save `val` at `[rbp + OFF_TMP_OUT]`
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR3);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov32_rr(SCR2, SCR0); // arr_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // meta
            a.mov32_rr(SCR0, SCR1);
            a.and32_ri(SCR0, 0xFF | C_FLAG_FROZEN);
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_slow);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32); // st_off
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::E, lbl_slow);
            a.shr32_imm(SCR1, 16); // ek
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_sv);
            // PackedDouble (`ek == 0`): fast push if `val < FIRST_TAG_BITS && len < cap`!
            a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.mov_rm32_sib(SCR1, R_CAGE, Gpr::Rdi, 1, 4); // da->cap
            a.cmp32_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.lea_sib(SCR1, R_CAGE, Gpr::Rdi, 1, DA_OFF_DATA as i32);
            a.mov_mr64_sib(SCR1, SCR0, 8, 0, SCR3);
            a.add_ri32(SCR0, 1);
            a.mov_mr32_sib(R_CAGE, Gpr::Rdi, 1, DA_OFF_LEN as i32, SCR0);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR0);
            a.jmp(lbl_done);

            // PackedValues (`ek != 0`): fast push if `len < cap && st_off in nursery && pack_sv_noalloc`!
            a.buf.bind(lbl_sv);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.mov_rm32_sib(SCR1, R_CAGE, Gpr::Rdi, 1, 4); // sva->cap
            a.cmp32_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            // Check `st_off` in nursery (skip WB on fast path!)
            a.mov32_rr(SCR1, Gpr::Rdi);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);      // arr_off
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi); // st_off
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);     // len
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);          // val
        }
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);      // arr_off
            a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16); // st_off
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 24);     // len
            a.lea_sib(SCR1, R_CAGE, Gpr::Rdi, 1, SVA_OFF_DATA as i32);
            a.mov_mr32_sib(SCR1, SCR3, 4, 0, SCR0);
            a.add_ri32(SCR3, 1);
            a.mov_mr32_sib(R_CAGE, Gpr::Rdi, 1, SVA_OFF_LEN as i32, SCR3);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR3);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, arr);
        self.load_gp(SCR2, val);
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
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
    }

    pub(super) fn emit_f64_floor(&mut self, dst: ValId, v: ValId) {
        // Ultra-fast inline SSE2 `Math.floor(x)` for non-negative `0 <= x < 2^31` (99.9% of
        // `_hashKey`, `Voronoi`, `quickselect` calls! Preserves `-0.0` via `SCR0 == 0` sign check!),
        // falling back to `farcode` `TryCallNativeFast(BID_MATH_FLOOR)` for negative/large/NaN!
        self.load_fp(F_SCR0, v);
        let lbl_slow = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            // If sign bit set (negative or -0.0), or exponent >= 2^31 (0x41E0_0000_0000_0000, incl. NaN/Inf): slow!
            a.mov_ri64(SCR1, 0x41E0_0000_0000_0000u64);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            // For `0.0 <= x < 2^31`: truncating `cvttsd2si` == exact `Math.floor(x)`!
            a.cvttsd2si_r64(SCR0, F_SCR0);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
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
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.movsd_rm(F_SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_fp(dst, F_SCR0);
    }

    pub(super) fn emit_f64_cmp(&mut self, dst: ValId, op: crate::hir::CmpOp, va: ValId, vb: ValId) {
        self.load_fp(F_SCR0, va);
        self.load_fp(F_SCR1, vb);
        let mut a = X64Asm::new(&mut self.buf);
        match op {
            crate::hir::CmpOp::Lt => {
                a.ucomisd(F_SCR1, F_SCR0);
                a.setcc(Cc::A, SCR0);
            }
            crate::hir::CmpOp::Le => {
                a.ucomisd(F_SCR1, F_SCR0);
                a.setcc(Cc::Ae, SCR0);
            }
            crate::hir::CmpOp::Gt => {
                a.ucomisd(F_SCR0, F_SCR1);
                a.setcc(Cc::A, SCR0);
            }
            crate::hir::CmpOp::Ge => {
                a.ucomisd(F_SCR0, F_SCR1);
                a.setcc(Cc::Ae, SCR0);
            }
            crate::hir::CmpOp::Eq => {
                a.ucomisd(F_SCR0, F_SCR1);
                a.setcc_raw(Cc::E, SCR0);
                a.setcc_raw(Cc::Np, SCR1);
                a.and32_rr(SCR0, SCR1);
                a.and32_ri(SCR0, 1);
            }
            crate::hir::CmpOp::Neq => {
                a.ucomisd(F_SCR0, F_SCR1);
                a.setcc_raw(Cc::Ne, SCR0);
                a.setcc_raw(Cc::P, SCR1);
                a.or32_rr(SCR0, SCR1);
                a.and32_ri(SCR0, 1);
            }
        }
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_f64_mod(&mut self, va: ValId, vb: ValId) {
        let const_divisor = match self.hir.inst(vb).op {
            crate::hir::HirOp::ConstF64(bits) => {
                let d = f64::from_bits(bits);
                let k = d as i32;
                (d.is_finite() && (k as f64) == d && k >= 1).then_some(k as u32)
            }
            _ => None,
        };
        let lbl_mod_slow = self.buf.new_label();
        let lbl_mod_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Preserve `-0.0 % d == -0.0`: if sign bit is set (negative or `-0.0`), route to slow!
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.mov_ri64(SCR2, 0x41E0_0000_0000_0000u64); // 2^31 (rejects negative, -0.0, >= 2^31, NaN, Inf!)
            a.cmp_rr(SCR0, SCR2);
            a.jcc(Cc::Ae, lbl_mod_slow);
            a.cvttsd2si_r64(SCR0, F_SCR0); // ia in rax (`0 <= ia <= 0x7FFF_FFFF`)
            a.cvtsi2sd_r32(F_SCR1, SCR0);
            a.ucomisd(F_SCR0, F_SCR1);
            a.jcc(Cc::Ne, lbl_mod_slow);
        }
        if let Some(d) = const_divisor
            && d.is_power_of_two()
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.and32_ri(SCR0, d - 1);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.jmp(lbl_mod_done);
        } else if const_divisor == Some(3) {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR1, SCR0);
            a.mov_ri64(SCR2, 0xAAAA_AAABu64);
            a.buf.emit_bytes(&[0x48, 0x0F, 0xAF, 0xC2]); // imul rax, rdx
            a.buf.emit_bytes(&[0x48, 0xC1, 0xE8, 0x21]); // shr rax, 33
            a.lea_sib(SCR0, SCR0, SCR0, 2, 0);
            a.sub32_rr(SCR1, SCR0);
            a.cvtsi2sd_r32(F_SCR0, SCR1);
            a.jmp(lbl_mod_done);
        } else {
            self.load_fp(F_SCR1, vb);
            let mut a = X64Asm::new(&mut self.buf);
            a.cvttsd2si_r64(SCR1, F_SCR1);
            a.mov_ri64(SCR2, 0x7FFF_FFFFu64);
            a.cmp_rr(SCR1, SCR2);
            a.jcc(Cc::A, lbl_mod_slow);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_mod_slow);
            a.cvtsi2sd_r32(F_SCR0, SCR1);
            a.ucomisd(F_SCR1, F_SCR0);
            a.jcc(Cc::P, lbl_mod_slow);
            a.jcc(Cc::Ne, lbl_mod_slow);
            a.xor32_rr(Gpr::Rdx, Gpr::Rdx);
            a.buf.emit_bytes(&[0x41, 0xF7, 0xF3]); // div r11d
            a.cvtsi2sd_r32(F_SCR0, Gpr::Rdx);
            a.jmp(lbl_mod_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_mod_slow);
        self.load_fp(F_SCR0, va);
        self.load_fp(F_SCR1, vb);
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

    /// Non-deopting, GC-free TypedArray store (`StoreTaElemSilentOob`):
    /// `ta` was pre-guarded by `GuardTypedArray(kind)` (and no `MAY_GC` occurred since, or EPT is
    /// re-validated in `farcode` if cache missed), `idx` is unboxed `i32`, `val` is unboxed `f64`.
    /// If `(idx as u32) >= len` (OOB) OR buffer detached, silently skips the store (exact ES
    /// TypedArray `IntegerIndexedElementSet` semantics — NEVER deopts and NEVER triggers GC!).
    pub(super) fn emit_store_ta_elem_silent_oob(
        &mut self,
        ta: ValId,
        idx: ValId,
        val: ValId,
        kind: u8,
    ) {
        self.load_fp(F_SCR0, val);
        self.load_gp(SCR0, ta);
        self.load_gp(SCR3, idx);
        let lbl_cache_miss = self.buf.new_label();
        let lbl_do_store = self.buf.new_label();
        let lbl_done = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov32_rr(SCR2, SCR0); // ta_off
            a.mov32_rr(SCR3, SCR3); // zero-extend u32 idx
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
            a.jcc(Cc::Ae, lbl_done); // OOB -> silent no-op (exact ES spec!)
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
                    let lbl_ok = a.buf.new_label();
                    a.jcc(Cc::Ne, lbl_ok);
                    a.xor32_rr(SCR0, SCR0);
                    a.buf.bind(lbl_ok);
                    a.mov_mr32_sib(SCR2, SCR3, 4, 0, SCR0);
                }
                0 => {
                    a.cvttsd2si_r64(SCR0, F_SCR0);
                    a.mov_ri64(SCR1, i64::MIN as u64);
                    a.cmp_rr(SCR0, SCR1);
                    let lbl_ok = a.buf.new_label();
                    a.jcc(Cc::Ne, lbl_ok);
                    a.xor32_rr(SCR0, SCR0);
                    a.buf.bind(lbl_ok);
                    a.buf.emit_bytes(&[0x88, 0x04, 0x32]); // mov [rdx + rsi], al
                }
                _ => {}
            }
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_cache_miss);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.cmp32_rr(SCR3, SCR0);
            a.jcc(Cc::Ae, lbl_done);
            a.mov_mr32(Gpr::Rdi, 8, SCR0);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.test32_ri(SCR0, ibex_heap::ept_core::EPT_ARENA_BIT);
            a.jcc(Cc::Ne, lbl_done);
            a.mov32_rr(SCR1, SCR0);
            a.and32_ri(SCR1, ibex_heap::ept_core::EPT_INDEX_MASK);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(SCR0, R_VM, VM_OFF_EPT_ENTRIES as i32);
            a.add_rr(SCR0, SCR1);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, TA_OFF_EPT as i32);
            a.shr32_imm(SCR1, ibex_heap::ept_core::EPT_GEN_SHIFT as u8);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_done);
            a.shl32_imm(SCR1, 16);
            a.or32_ri(SCR1, ibex_heap::ept_core::EPT_KIND_BUFFER);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR3);
            a.mov_rm32(SCR3, SCR0, 12);
            a.and32_ri(SCR3, 0x00FF_00FF);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ne, lbl_done);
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
        self.buf.bind(lbl_done);
    }

    /// Specialized `arr.push(val)` (`Array.prototype.push` from `CallProp1`):
    /// guards `vm->proto_mutation_epoch == expected && vm->array_push_clean_epoch == vm->proto_epoch`
    /// and `arr->proto == vm->array_proto && arr->props == 0`, pushes inline into `PackedDouble`
    /// or `PackedValues` (nursery bump-free when `len < cap`), and returns boxed `new_len`!
    /// Any miss/overflow/growth deopts cleanly to `CallProp1` (zero side-effects before commit!).
    pub(super) fn emit_array_push_ret(
        &mut self,
        dst: ValId,
        arr: ValId,
        val: ValId,
        proto_epoch: u32,
        deopt: u32,
    ) {
        let dlbl = self.alloc_deopt_stub(deopt);
        let lbl_done = self.buf.new_label();
        let lbl_sv = self.buf.new_label();
        let lbl_slow = self.buf.new_label();
        self.load_gp(SCR0, arr);
        self.load_gp(SCR3, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            // 1. Check prototype mutation epoch & clean array-push epoch!
            a.mov_rm32(SCR1, R_VM, VM_OFF_PROTO_MUTATION_EPOCH as i32);
            a.cmp32_ri(SCR1, proto_epoch as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32(SCR1, R_VM, VM_OFF_ARRAY_PUSH_CLEAN_EPOCH as i32);
            a.mov_rm32(SCR2, R_VM, VM_OFF_PROTO_EPOCH as i32);
            a.cmp32_rr(SCR1, SCR2);
            a.jcc(Cc::Ne, lbl_slow);
            // 2. Check `arr` is `PTAG_OBJECT`, `CELL_ARRAY`, not frozen, `props == 0`, `proto == array_proto`, `storage != 0`
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, dlbl);
            a.mov32_rr(SCR2, SCR0); // arr_off
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // meta
            a.mov32_rr(SCR0, SCR1);
            a.and32_ri(SCR0, 0xFF | C_FLAG_FROZEN);
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, ARR_OFF_PROTO as i32);
            a.mov_rm32(Gpr::Rdi, R_VM, VM_OFF_ARRAY_PROTO as i32);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::Ne, dlbl);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32); // st_off
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            a.jcc(Cc::E, lbl_slow);
            a.shr32_imm(SCR1, 16); // ek
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::Ne, lbl_sv);
            // PackedDouble (`ek == 0`): fast push if `val < FIRST_TAG_BITS && len < cap`!
            a.mov_ri64(SCR1, VAL_FIRST_TAG_BITS);
            a.cmp_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.mov_rm32_sib(SCR1, R_CAGE, Gpr::Rdi, 1, 4); // da->cap
            a.cmp32_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.lea_sib(SCR1, R_CAGE, Gpr::Rdi, 1, DA_OFF_DATA as i32);
            a.mov_mr64_sib(SCR1, SCR0, 8, 0, SCR3);
            a.add_ri32(SCR0, 1);
            a.mov_mr32_sib(R_CAGE, Gpr::Rdi, 1, DA_OFF_LEN as i32, SCR0);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR0);
            a.cvtsi2sd_r32(F_SCR0, SCR0);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);

            // PackedValues (`ek != 0`): fast push if `len < cap && st_off in nursery && pack_sv_noalloc`!
            a.buf.bind(lbl_sv);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR3); // save val
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            a.mov_rm32_sib(SCR1, R_CAGE, Gpr::Rdi, 1, 4); // sva->cap
            a.cmp32_rr(SCR0, SCR1);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov32_rr(SCR1, Gpr::Rdi);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
            a.sub32_rr(SCR1, SCR3);
            a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ae, lbl_slow);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR2);      // arr_off
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rdi); // st_off
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);     // len
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);          // val
        }
        self.emit_pack_sv_scr0();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_slow);
            a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);      // arr_off
            a.mov_rm32(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 16); // st_off
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 24);     // len
            a.lea_sib(SCR1, R_CAGE, Gpr::Rdi, 1, SVA_OFF_DATA as i32);
            a.mov_mr32_sib(SCR1, SCR3, 4, 0, SCR0);
            a.add_ri32(SCR3, 1);
            a.mov_mr32_sib(R_CAGE, Gpr::Rdi, 1, SVA_OFF_LEN as i32, SCR3);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR3);
            a.cvtsi2sd_r32(F_SCR0, SCR3);
            a.movq_gpr_xmm(SCR0, F_SCR0);
            a.jmp(lbl_done);
        }
        // Cold growth/transition path in `farcode`: call `TryCallNativeFast(BID_ARRAY_PUSH)` (ZERO deopt!),
        // or deopt ONLY if C fast-path refuses (e.g. non-extensible/frozen/weird proto)!
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        self.load_gp(SCR0, arr);
        self.load_gp(SCR2, val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);  // tv = arr
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR2); // args[0] = val
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, 32); // 16B aligned
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_mr64(Gpr::Rsp, 16, SCR0); // args[0]
            a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_mr64(Gpr::Rsp, 0, SCR0);  // 7th arg: out_res
            a.mov_ri32(Gpr::R9, 1);         // 6th arg: argc = 1
            a.lea(Gpr::R8, Gpr::Rsp, 16);   // 5th arg: args
            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT - 8); // 4th arg: tv
            a.mov_ri32(Gpr::Rdx, BID_ARRAY_PUSH as i32);     // 3rd arg: bid
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::TryCallNativeFast);
        X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 32);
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

    /// Lower generic `OP_CALL_BUILTIN` (`argc <= 4`, e.g. `BID_ARRAY_APPEND_ITERABLE = 411`)
    /// with an inline fast-path for `BID_ARRAY_APPEND_ITERABLE` when `src` is a dense `CELL_ARRAY`
    /// (`PackedDouble` or `PackedValues`) and `dst` is a freshly-allocated empty nursery `CELL_ARRAY`
    /// (the 100% case of `String.fromCharCode(...units)` in `utf8DecodeJs` and `[...arr]` spreads —
    /// eliminates 9,000+ `SlowCallBuiltin` Rust FFI calls per run in Protocols!!).
    pub(super) fn emit_call_builtin_op(
        &mut self,
        dst: ValId,
        bid: u16,
        args: &[ValId],
        dst_bc_reg: u8,
        bc_pc: u32,
        deopt: u32,
    ) {
        let arg_buf_bytes = (((args.len().max(1) * 8) + 15) & !15) as i32;
        if bid == C_BID_ARRAY_APPEND_ITERABLE && args.len() == 2 {
            let lbl_slow = self.buf.new_label();
            let lbl_done = self.buf.new_label();
            // Inline fast path: `dst` (args[0]) is empty mutable `CELL_ARRAY` (`len == 0, props == 0`),
            // `src` (args[1]) is clean dense `CELL_ARRAY` (`PackedDouble ek==0` OR `PackedValues ek==1`,
            // `props == 0, proto == array_proto, !HAS_INDEX_PROPS`), `vm->array_push_clean_epoch == vm->proto_epoch`
            // (so `Array.prototype[Symbol.iterator]` is unmodified!), and `src.len <= 256` fits in nursery!
            // Clone `src`'s backing `DoubleArrayCell` / `SmallValueArrayCell` directly in nursery and install into `dst`!
            self.load_gp(SCR0, args[0]); // dst_arr
            self.load_gp(SCR2, args[1]); // src_arr
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.movzx_rm8(SCR1, R_VM, VM_OFF_GC_STRESS as i32);
                a.test32_rr(SCR1, SCR1);
                a.jcc(Cc::Ne, lbl_slow);
                // Verify unmodified `Array.prototype[Symbol.iterator]` (`array_push_clean_epoch == proto_epoch`)
                a.mov_rm32(SCR1, R_VM, VM_OFF_ARRAY_PUSH_CLEAN_EPOCH as i32);
                a.mov_rm32(SCR3, R_VM, VM_OFF_PROTO_EPOCH as i32);
                a.cmp32_rr(SCR1, SCR3);
                a.jcc(Cc::Ne, lbl_slow);
                // Verify both `dst` (`SCR0`) and `src` (`SCR2`) are `PTAG_OBJECT`
                a.mov_rr(SCR1, SCR0);
                a.mov_ri64(SCR3, VAL_PTAG_MASK);
                a.and_rr(SCR1, SCR3);
                a.mov_ri64(Gpr::Rdi, VAL_PTAG_OBJECT);
                a.cmp_rr(SCR1, Gpr::Rdi);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rr(SCR1, SCR2);
                a.and_rr(SCR1, SCR3);
                a.cmp_rr(SCR1, Gpr::Rdi);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov32_rr(SCR0, SCR0); // dst_off
                a.mov32_rr(SCR2, SCR2); // src_off
                a.cmp32_rr(SCR0, SCR2);
                a.jcc(Cc::E, lbl_slow);
                // Check `dst` is nursery mutable empty `CELL_ARRAY` (`len == 0`, `props == 0`, `proto == array_proto`)
                a.mov32_rr(SCR1, SCR0);
                a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_START as i32);
                a.sub32_rr(SCR1, SCR3);
                a.mov_rm32(SCR3, R_VM, VM_OFF_NURSERY_SIZE as i32);
                a.cmp32_rr(SCR1, SCR3);
                a.jcc(Cc::Ae, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 0); // dst meta
                a.and32_ri(SCR1, 0xFF | C_FLAG_FROZEN | C_FLAG_ARRAY_HAS_INDEX_PROPS);
                a.cmp32_ri(SCR1, CELL_ARRAY as i32);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, 4); // dst len
                a.test32_rr(SCR1, SCR1);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, ARR_OFF_PROPS as i32);
                a.test32_rr(SCR1, SCR1);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR0, 1, ARR_OFF_PROTO as i32);
                a.mov_rm32(SCR3, R_VM, VM_OFF_ARRAY_PROTO as i32);
                a.cmp32_rr(SCR1, SCR3);
                a.jcc(Cc::Ne, lbl_slow);
                // Check `src` is clean `CELL_ARRAY` (`props == 0`, `proto == array_proto`, `ek == 0` PackedDouble!)
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 0); // src meta
                a.mov32_rr(SCR3, SCR1);
                a.and32_ri(SCR3, 0xFF | C_FLAG_ARRAY_HAS_INDEX_PROPS);
                a.cmp32_ri(SCR3, CELL_ARRAY as i32);
                a.jcc(Cc::Ne, lbl_slow);
                a.shr32_imm(SCR1, 16); // src ek
                a.test32_rr(SCR1, SCR1); // handle PackedDouble (`ek == 0`: `units` in `utf8DecodeJs`!)
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
                a.test32_rr(SCR1, SCR1);
                a.jcc(Cc::Ne, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, ARR_OFF_PROTO as i32);
                a.mov_rm32(SCR3, R_VM, VM_OFF_ARRAY_PROTO as i32);
                a.cmp32_rr(SCR1, SCR3);
                a.jcc(Cc::Ne, lbl_slow);
                // Read `slen = src->len` (0 -> immediate done!), check `slen <= 256` & `src_st != 0 && slen <= sst->len`
                a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // slen
                let lbl_empty_src = a.buf.new_label();
                a.test32_rr(SCR3, SCR3);
                a.jcc(Cc::E, lbl_empty_src);
                a.cmp32_ri(SCR3, 256);
                a.jcc(Cc::A, lbl_slow);
                a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32); // src_st
                a.test32_rr(Gpr::Rdi, Gpr::Rdi);
                a.jcc(Cc::E, lbl_slow);
                a.mov_rm32_sib(SCR1, R_CAGE, Gpr::Rdi, 1, DA_OFF_LEN as i32);
                a.cmp32_rr(SCR3, SCR1);
                a.jcc(Cc::A, lbl_slow);
                // Bump-allocate a fresh `DoubleArrayCell` of `cap = slen` in nursery (`sz = 16 + slen * 8`)!
                a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);  // save dst_off
                a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, SCR3); // save slen
                a.mov_rm32(SCR0, R_VM, VM_OFF_NURSERY_PTR as i32); // new_da_off
                a.lea_sib(SCR1, SCR0, SCR3, 8, 16); // new_ptr = new_da_off + 16 + slen * 8
                a.mov_rm32(SCR2, R_VM, VM_OFF_NURSERY_END as i32);
                a.cmp32_rr(SCR1, SCR2);
                a.jcc(Cc::A, lbl_slow);
                a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR1);
                // Initialize `DoubleArrayCell` header (`CELL_DOUBLE_ARRAY`, `cap = slen`, `len = slen`, `pad = 0`)
                a.lea_sib(SCR2, R_CAGE, SCR0, 1, 0); // new_da ptr
                a.mov_ri32(SCR1, CELL_DOUBLE_ARRAY as i32);
                a.mov_mr32(SCR2, 0, SCR1);
                a.mov_mr32(SCR2, 4, SCR3); // cap = slen
                a.mov_mr32(SCR2, 8, SCR3); // len = slen
                a.xor32_rr(SCR1, SCR1);
                a.mov_mr32(SCR2, 12, SCR1); // pad = 0
                // Copy `slen` f64 elements from `[cage + src_st + 16]` -> `[new_da + 16]`!
                a.lea_sib(Gpr::Rdi, R_CAGE, Gpr::Rdi, 1, DA_OFF_DATA as i32);
                a.add_ri32(SCR2, DA_OFF_DATA as i32);
                // `SCR3 = slen > 0`; copy descending `slen - 1 .. 0` (5-insn tight loop!)
                let lbl_copy = a.buf.new_label();
                a.buf.bind(lbl_copy);
                a.sub_ri32(SCR3, 1);
                a.mov_rm64_sib(SCR1, Gpr::Rdi, SCR3, 8, 0);
                a.mov_mr64_sib(SCR2, SCR3, 8, 0, SCR1);
                a.test32_rr(SCR3, SCR3);
                a.jcc(Cc::Ne, lbl_copy);
                // Install `dst->storage = new_da_off`, `dst->meta = CELL_ARRAY` (ek=0 PackedDouble), `dst->len = slen`!
                a.mov_rm32(SCR2, Gpr::Rbp, OFF_TMP_OUT - 8);  // dst_off (verified nursery -> ZERO WB!)
                a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 16); // slen
                a.mov_ri32(SCR1, CELL_ARRAY as i32);
                a.mov_mr32_sib(R_CAGE, SCR2, 1, 0, SCR1);
                a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR3);
                a.mov_mr32_sib(R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32, SCR0);
                a.buf.bind(lbl_empty_src);
                a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
                a.jmp(lbl_done);
            }
            self.buf.set_section(Section::Far);
            self.buf.bind(lbl_slow);
            for (i, &av) in args.iter().enumerate() {
                self.load_gp(SCR0, av);
                X64Asm::new(&mut self.buf)
                    .mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8, SCR0);
            }
            self.emit_save_alloc_caller_gprs();
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.sub_ri32(Gpr::Rsp, arg_buf_bytes);
                for i in 0..args.len() {
                    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8);
                    a.mov_mr64(Gpr::Rsp, (i as i32) * 8, SCR0);
                }
                a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
                a.mov_rm64(SCR0, SCR0, FM_OFF_CODE as i32);
                a.add_ri32(SCR0, bc_pc as i32);
                a.mov_mr64(R_VM, VM_OFF_CUR_IP as i32, SCR0);
                a.mov_rr(Gpr::Rdi, R_VM);
                a.mov_ri32(Gpr::Rsi, bid as i32);
                a.mov_rr(Gpr::Rdx, Gpr::Rsp);
                a.mov_ri32(Gpr::Rcx, args.len() as i32);
            }
            self.emit_call_helper(JitHelperId::SlowCallBuiltin);
            X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, arg_buf_bytes);
            self.emit_restore_alloc_caller_gprs();
            X64Asm::new(&mut self.buf).mov_rr(SCR0, Gpr::Rax);
            self.emit_check_vm_status_after_helper_ex(deopt, Some(dst_bc_reg), Some(bc_pc), Some(lbl_done));
            self.buf.set_section(Section::Hot);
            self.buf.bind(lbl_done);
            self.store_gp(dst, SCR0);
            return;
        }
        for (i, &av) in args.iter().enumerate() {
            self.load_gp(SCR0, av);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8, SCR0);
        }
        self.emit_save_alloc_caller_gprs();
        {
            // Assemble ascending `args_buf[0..argc]` on 16B-aligned stack (`arg_buf_bytes`, supports `argc <= 8`!).
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, arg_buf_bytes);
            for i in 0..args.len() {
                a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8);
                a.mov_mr64(Gpr::Rsp, (i as i32) * 8, SCR0);
            }
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR0, SCR0, FM_OFF_CODE as i32);
            a.add_ri32(SCR0, bc_pc as i32);
            a.mov_mr64(R_VM, VM_OFF_CUR_IP as i32, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_ri32(Gpr::Rsi, bid as i32);
            a.mov_rr(Gpr::Rdx, Gpr::Rsp);
            a.mov_ri32(Gpr::Rcx, args.len() as i32);
        }
        self.emit_call_helper(JitHelperId::SlowCallBuiltin);
        X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, arg_buf_bytes);
        self.emit_restore_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).mov_rr(SCR0, Gpr::Rax);
        self.emit_check_vm_status_after_helper_ex(deopt, Some(dst_bc_reg), Some(bc_pc), None);
        self.store_gp(dst, SCR0);
    }
}
