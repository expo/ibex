//! Split x86-64 direct JIT-to-JIT call, `CallProp`, and tagged-value helper codegen
//! (`arch/x86_64_call.rs`), keeping every `arch/*.rs` file well under the 1,500-line cap.

use super::Section;
use super::x86_64::{
    F_SCR0, F_SCR1, OFF_FM_PTR, OFF_TMP_OUT, R_CAGE, R_FP, R_VM, SCR0, SCR1, SCR2, SCR3,
    X64Emitter,
};
use crate::abi::*;
use crate::arch::x86_64_enc::{Cc, Gpr, X64Asm};
use crate::hir::{HirOp, ValId};
use ibex_vm::jit_rt::JitHelperId;

impl<'a> X64Emitter<'a> {
    pub(super) fn emit_guard_native_fn(&mut self, val: ValId, builtin_id: u32, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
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
        a.cmp32_ri(SCR1, builtin_id as i32);
        a.jcc(Cc::Ne, dlbl);
    }

    pub(super) fn emit_guard_closure_fn(&mut self, val: ValId, fn_id: u32, deopt: u32) {
        let dlbl = self.alloc_deopt_stub(deopt);
        self.load_gp(SCR0, val);
        {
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
            // Verify `callee` is same-module `CELL_CLOSURE` matching `fn_id`.
            // Note: call-entry fuel is charged separately by `ChargeCallFuel` right before the first
            // side-effecting store (or at callee exit on store-free paths) so a later guard deopt
            // inside an inlined callee NEVER leaks `-1` fuel under `--step-fuel`!
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4); // CellHeader.extra == fn_id
            a.cmp32_ri(SCR1, fn_id as i32);
            a.jcc(Cc::Ne, dlbl);
        }
    }

    /// Emit fast direct JIT-to-JIT / AOT call sequence when `callee` is a same-module
    /// `CELL_CLOSURE` with a compiled `vm->jit_fns[cfid]`, bypassing `CompactCall*Noleaf` C FFI!
    ///
    /// On entry:
    /// - `[rbp + OFF_TMP_OUT]`           = `cv` (`callee`)
    /// - `[rbp + OFF_TMP_OUT - 8]`       = `tv` (`this_val`)
    /// - `[rbp + OFF_TMP_OUT - 16 - i*8]` = `args[i]` (`0 <= i < args.len() <= 8`)
    ///
    /// Fast path executes inline for `args.len() <= 8` when `jit_fns[cfid] != NULL`,
    /// `jit_depth < AOT_MAX_DEPTH`, `cfm->num_regs <= 32`, `!CLASS_CTOR`, `budget > 1`, and
    /// frame/reg stack fits. Any miss falls cleanly into `farcode` `CompactCall{Reg,}Noleaf`!
    /// Shared per-function direct JIT-to-JIT call subroutine (`Section::Hot`! Called via 5-byte `call_rel`).
    /// Eliminates ~200 B of duplicated call-dispatch code at EVERY `Call`/`CallProp` site!
    ///
    /// Inputs:
    /// - `[rbp + OFF_TMP_OUT]`           = `cv` (`callee`)
    /// - `[rbp + OFF_TMP_OUT - 8]`       = `tv` (`this_val`)
    /// - `[rbp + OFF_TMP_OUT - 16 - i*8]` = `args[i]` (`0 <= i < argc <= 8`)
    /// - `SCR0` (`rax`) = `argc | (dst_bc_reg << 16)`
    /// - `SCR2` (`rdx`) = `post_pc`
    ///
    /// Outputs:
    /// - `SCR1` (`r11`) = `1` on direct JIT hit (`rax` = callee status `DISPATCH_*`, `[rbp+OFF_TMP_OUT]` = return value),
    ///   or `SCR1 = 0` on miss (caller falls back cleanly to `farcode` `CompactCall*Noleaf`!).
    #[cfg(feature = "jit")]
    pub(super) fn emit_direct_call_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let lbl_miss = self.buf.new_label();
        let lbl_ret_ok = self.buf.new_label();
        let lbl_check_native = self.buf.new_label();
        let unpack_lbl = self.unpack_sv_stub.unwrap();
        {
            let mut a = X64Asm::new(&mut self.buf);
            // Pack `(post_pc << 32) | (dst_bc_reg << 16) | argc` into `SCR0` and `push SCR0` (1 push -> 16B aligned!!).
            a.shl_imm(SCR2, 32);
            a.or_rr(SCR0, SCR2);
            a.push(SCR0); // [rsp + 0] = argc(0..15) | dst(16..23) | post_pc(32..63); `rsp % 16 == 0`!

            // 1. Check `cv` is `PTAG_OBJECT` & (`CELL_CLOSURE` same-module OR `CELL_NATIVE_FN` fast C path!)
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(SCR1, VAL_PTAG_MASK);
            a.and_rr(SCR2, SCR1);
            a.mov_ri64(SCR1, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ne, lbl_miss);
            a.mov32_rr(SCR2, SCR0); // cl_off
            a.movzx_rm8_sib(SCR1, R_CAGE, SCR2, 1, 0);
            a.cmp32_ri(SCR1, CELL_CLOSURE as i32);
            a.jcc(Cc::Ne, lbl_check_native);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, CL_OFF_MOD_ID as i32);
            a.mov_rm32(SCR3, R_VM, VM_OFF_CUR_MODULE_ID as i32);
            a.cmp32_rr(SCR1, SCR3);
            a.jcc(Cc::Ne, lbl_miss);

            // 2. Check `jit_depth < AOT_MAX_DEPTH` and `vm->jit_fns != NULL` and `jit_fns[cfid] != NULL`
            a.mov_rm32(SCR1, R_VM, VM_OFF_JIT_DEPTH as i32);
            a.cmp32_ri(SCR1, C_AOT_MAX_DEPTH as i32);
            a.jcc(Cc::Ae, lbl_miss);
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_JIT_FNS as i32);
            a.xor32_rr(SCR3, SCR3);
            a.cmp_rr(Gpr::Rdi, SCR3);
            a.jcc(Cc::E, lbl_miss);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, 4); // cfid
            a.mov_rm32(SCR1, R_VM, VM_OFF_NUM_FUNCS as i32);
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.mov_rm64_sib(SCR0, Gpr::Rdi, SCR3, 8, 0); // SCR0 = jf (may be NULL -> direct C JIT->INT if declined!)
            let lbl_have_jf = a.buf.new_label();
            a.xor32_rr(SCR1, SCR1);
            a.cmp_rr(SCR0, SCR1);
            a.jcc(Cc::Ne, lbl_have_jf);
            // `jf == NULL`: check `vm->jit_hotness != NULL && vm->jit_hotness[cfid] == 0xFFFF` (already declined,
            // so no hotness decrement or compile trigger needed!), then proceed with prepared-frame C JIT->INT!
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_JIT_HOTNESS as i32);
            a.cmp_rr(Gpr::Rdi, SCR1);
            a.jcc(Cc::E, lbl_miss);
            a.movzx_rm16_sib(SCR1, Gpr::Rdi, SCR3, 2, 0);
            a.cmp32_ri(SCR1, 0xFFFF);
            a.jcc(Cc::Ne, lbl_miss);
            a.buf.bind(lbl_have_jf);

            // 3. Load `cfm = &vm->funcs[cfid]`, check `cfm->code != NULL`, `!CLASS_CTOR` && `nregs <= 96`!
            a.lea_sib(SCR1, SCR3, SCR3, 2, 0);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(Gpr::Rdi, R_VM, VM_OFF_FUNCS as i32);
            a.add_rr(Gpr::Rdi, SCR1);
            a.mov_rm64(SCR1, Gpr::Rdi, FM_OFF_CODE as i32);
            a.test_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_miss);
            a.movzx_rm16(SCR1, Gpr::Rdi, FM_OFF_FLAGS as i32);
            a.test32_ri(SCR1, C_FUNC_FLAG_CLASS_CTOR);
            a.jcc(Cc::Ne, lbl_miss);
            a.movzx_rm16(SCR3, Gpr::Rdi, FM_OFF_NUM_REGS as i32); // nregs
            a.cmp32_ri(SCR3, 96);
            a.jcc(Cc::A, lbl_miss);
            // fregs = max(nregs, argc)
            a.movzx_rm16(SCR1, Gpr::Rsp, 0); // argc
            let lbl_keep = a.buf.new_label();
            a.cmp32_rr(SCR3, SCR1);
            a.jcc(Cc::Ae, lbl_keep);
            a.mov32_rr(SCR3, SCR1);
            a.buf.bind(lbl_keep);

            // 4. Check `fuel_budget_left > 1`, `nxt = fp + 1 < frames_end`, `nr + 768 <= reg_stack_end` (96 * 8 = 768B!)
            a.mov_rm32(SCR2, R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
            a.cmp32_ri(SCR2, 1);
            a.jcc(Cc::Be, lbl_miss);
            a.lea(SCR2, R_FP, SIZE_CALL_FRAME as i32); // SCR2 = nxt
            a.mov_rm64(SCR1, R_VM, VM_OFF_FRAMES_END as i32);
            a.cmp_rr(SCR2, SCR1);
            a.jcc(Cc::Ae, lbl_miss);
            a.movzx_rm16(SCR1, R_FP, FP_OFF_NUM_REGS as i32);
            a.mov_rm64(Gpr::Rdi, R_FP, FP_OFF_REGS as i32);
            a.lea_sib(SCR1, Gpr::Rdi, SCR1, 8, 0); // SCR1 = nr
            a.lea(Gpr::Rdi, SCR1, 768);
            a.mov_mr32(SCR2, FP_OFF_NUM_REGS as i32, SCR3); // store fregs provisionally
            a.mov_rm64(SCR3, R_VM, VM_OFF_REG_STACK_END as i32);
            a.cmp_rr(Gpr::Rdi, SCR3);
            a.jcc(Cc::A, lbl_miss);

            // COMMIT POINT!
            a.dec_m32(R_VM, VM_OFF_FUEL_BUDGET_LEFT as i32);
            // Copy `args[0..argc]` from `[rbp + OFF_TMP_OUT - 16 - i*8]` -> `nr[i]`
            // Keep `jf` (`SCR0`), `nr` (`SCR1`), `nxt` (`SCR2`) live!
            // Save `jf` on stack (Wait: 1 more push breaks 16B alignment -> push `jf` and `SCR2` = 2 pushes -> 16B aligned!!).
            // Actually we can store `jf` into `nxt->saved_ip` temporarily? NO — use `push SCR0; push SCR2` (keeps 16B!)!
            // Then `SCR0` and `SCR2` are BOTH free scratch during arg copy & fill!
            a.push(SCR0); // [rsp + 8] = jf
            a.push(SCR2); // [rsp + 0] = nxt; [rsp + 16] = argc | dst<<16 | post_pc<<32; `rsp % 16 == 0`!
            a.movzx_rm16(SCR0, Gpr::Rsp, 16); // SCR0 = argc
            a.lea(SCR2, Gpr::Rbp, OFF_TMP_OUT - 16); // SCR2 = &args[0] (descending by 8)
            a.xor32_rr(Gpr::Rdi, Gpr::Rdi); // idx = 0
            let lbl_copy_done = a.buf.new_label();
            let lbl_copy_loop = a.buf.new_label();
            a.cmp32_rr(Gpr::Rdi, SCR0);
            a.jcc(Cc::Ae, lbl_copy_done);
            a.buf.bind(lbl_copy_loop);
            a.mov_rm64(SCR3, SCR2, 0);
            a.mov_mr64_sib(SCR1, Gpr::Rdi, 8, 0, SCR3);
            a.sub_ri32(SCR2, 8);
            a.add_ri32(Gpr::Rdi, 1);
            a.cmp32_rr(Gpr::Rdi, SCR0);
            a.jcc(Cc::B, lbl_copy_loop);
            a.buf.bind(lbl_copy_done);

            // Fill `nr[argc .. fregs]` with `ETAG_UNDEFINED`
            a.mov_rm64(SCR2, Gpr::Rsp, 0); // SCR2 = nxt
            a.mov_rm32(Gpr::Rdi, SCR2, FP_OFF_NUM_REGS as i32); // Gpr::Rdi = fregs
            a.mov_ri64(SCR3, VAL_ETAG_UNDEFINED);
            let lbl_fill_done = a.buf.new_label();
            let lbl_fill_loop = a.buf.new_label();
            a.cmp32_rr(Gpr::Rdi, SCR0);
            a.jcc(Cc::Be, lbl_fill_done);
            a.buf.bind(lbl_fill_loop);
            a.sub_ri32(Gpr::Rdi, 1);
            a.mov_mr64_sib(SCR1, Gpr::Rdi, 8, 0, SCR3);
            a.cmp32_rr(Gpr::Rdi, SCR0);
            a.jcc(Cc::A, lbl_fill_loop);
            a.buf.bind(lbl_fill_done);

            // Populate `nxt` (`SCR2`):
            a.mov_rm64(Gpr::Rdi, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR3, Gpr::Rdi, FM_OFF_CODE as i32);
            a.mov_rm32(SCR0, Gpr::Rsp, 20); // post_pc (high 32 bits of [rsp + 16])
            a.add_rr(SCR3, SCR0);
            a.mov_mr64(SCR2, FP_OFF_SAVED_IP as i32, SCR3);
            a.mov_rm64(SCR3, R_FP, FP_OFF_REGS as i32);
            a.mov_mr64(SCR2, FP_OFF_SAVED_REGS as i32, SCR3);
            a.mov_rm64(SCR3, Gpr::Rdi, FM_OFF_ICS as i32);
            a.mov_mr64(SCR2, FP_OFF_SAVED_ICS as i32, SCR3);
            a.mov_mr64(SCR2, FP_OFF_REGS as i32, SCR1);
            a.mov_rm64(SCR3, Gpr::Rbp, OFF_TMP_OUT); // cv
            a.mov_mr64(SCR2, FP_OFF_CLOSURE as i32, SCR3);
            a.mov_rm64(Gpr::Rdi, Gpr::Rbp, OFF_TMP_OUT - 8); // tv
            a.mov_mr64(SCR2, FP_OFF_THIS_VAL as i32, Gpr::Rdi);
            a.mov32_rr(SCR3, SCR3);
            a.mov_rm32_sib(SCR3, R_CAGE, SCR3, 1, 4); // cfid
            a.mov_mr32(SCR2, FP_OFF_FN_ID as i32, SCR3);
            // Pack `fregs (u16) | (dst_bc_reg << 16)` at `FP_OFF_NUM_REGS`
            a.movzx_rm16(SCR3, SCR2, FP_OFF_NUM_REGS as i32);
            a.movzx_rm8(SCR0, Gpr::Rsp, 18); // dst_bc_reg (byte 2 of [rsp + 16])
            a.shl32_imm(SCR0, 16);
            a.or32_rr(SCR3, SCR0);
            a.mov_mr32(SCR2, FP_OFF_NUM_REGS as i32, SCR3);
            a.movzx_rm16(SCR0, Gpr::Rsp, 16); // argc
            a.mov_mr32(SCR2, FP_OFF_ARGC as i32, SCR0);
            a.mov_rm32(SCR3, R_VM, VM_OFF_CUR_MODULE_ID as i32);
            a.mov_mr32(SCR2, FP_OFF_MOD_ID as i32, SCR3);

            // Set `vm->fp = nxt`, pop `nxt` & `jf`!
            // If `jf != NULL`: bump `jit_depth`, invoke `jf(vm, nxt, &OFF_TMP_OUT)`, dec `jit_depth`.
            // If `jf == NULL`: invoke C `ibex_aot_enter_interp_prepared(vm, nxt, cfm, &OFF_TMP_OUT)` directly
            // (which owns its own single `jit_depth++`/`--`, avoiding double-increment!).
            a.mov_mr64(R_VM, VM_OFF_FP as i32, SCR2);
            a.pop(SCR2); // nxt
            a.pop(SCR0); // jf (`rsp % 16 == 0`!)
        }
        self.emit_save_alloc_caller_gprs();
        {
            let lbl_call_interp = self.buf.new_label();
            let lbl_call_done = self.buf.new_label();
            let mut a = X64Asm::new(&mut self.buf);
            a.test_rr(SCR0, SCR0);
            a.jcc(Cc::E, lbl_call_interp);
            a.mov_rm32(SCR3, R_VM, VM_OFF_JIT_DEPTH as i32);
            a.add_ri32(SCR3, 1);
            a.mov_mr32(R_VM, VM_OFF_JIT_DEPTH as i32, SCR3);
            a.mov_rr(Gpr::R11, SCR0); // jf
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, SCR2); // nxt
            a.lea(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT);
            a.call_r(Gpr::R11);
            a.dec_m32(R_VM, VM_OFF_JIT_DEPTH as i32);
            a.jmp(lbl_call_done);

            a.buf.bind(lbl_call_interp);
            // Load `cfm = &vm->funcs[nxt->fn_id]` (`rdx`) and call `EnterInterpPrepared(vm, nxt, cfm, &OFF_TMP_OUT)`!
            // NOTE: `SCR2` is `Gpr::Rdx`, so move `nxt` into `Gpr::Rsi` FIRST before clobbering `Gpr::Rdx`!
            a.mov_rr(Gpr::Rsi, SCR2); // 2nd arg: nxt (`rsi`)
            a.mov_rm32(SCR0, Gpr::Rsi, FP_OFF_FN_ID as i32); // cfid (`rax`)
            a.lea_sib(SCR1, SCR0, SCR0, 2, 0);
            a.shl32_imm(SCR1, 4);
            a.mov_rm64(Gpr::Rdx, R_VM, VM_OFF_FUNCS as i32);
            a.add_rr(Gpr::Rdx, SCR1); // 3rd arg: cfm (`rdx`)
            a.mov_rr(Gpr::Rdi, R_VM); // 1st arg: vm (`rdi`)
            a.lea(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT); // 4th arg: out_ret (`rcx`)
            a.mov_rm64(Gpr::R11, R_VM, VM_OFF_JIT_HELPERS as i32);
            a.mov_rm64(Gpr::R11, Gpr::R11, ((JitHelperId::EnterInterpPrepared as usize) * 8) as i32);
            a.call_r(Gpr::R11);

            a.buf.bind(lbl_call_done);
            a.mov_rm64(R_CAGE, R_VM, VM_OFF_CAGE_BASE as i32);
            // Invalidate per-frame TypedArray cache ONLY if this function actually uses it!
            if self.uses_ta_cache {
                a.xor32_rr(Gpr::R11, Gpr::R11);
                for k in 0..4 {
                    a.mov_mr32(Gpr::Rbp, super::x86_64::OFF_TA_CACHE_0 - k * 24, Gpr::R11);
                }
            }
        }
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, STATUS_BUDGET);
            a.jcc(Cc::E, lbl_ret_ok);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.buf.bind(lbl_ret_ok);
            a.add_ri32(Gpr::Rsp, 8); // drop saved meta word
            a.mov_ri32(SCR1, 1);     // hit!
            a.ret();

            // Fast zero-safepoint `CELL_NATIVE_FN` branch (`argc <= 3`, e.g. `Map.prototype.{get,set,has,keys}`,
            // `Array.prototype.{push,pop,slice}`, `Array.isArray`, `String.prototype.{slice,indexOf,startsWith}`):
            // Inline `Array.prototype.pop()` (0-arg) and `Array.isArray(x)` (1-arg) right in hot asm,
            // and dispatch all other fast natives directly to `ibex_try_call_native_fast`!
            a.buf.bind(lbl_check_native);
            a.cmp32_ri(SCR1, CELL_NATIVE_FN as i32);
            a.jcc(Cc::Ne, lbl_miss);
            a.movzx_rm16(SCR3, Gpr::Rsp, 0); // argc
            a.cmp32_ri(SCR3, 3);
            a.jcc(Cc::A, lbl_miss);
            a.mov_rm32_sib(SCR1, R_CAGE, SCR2, 1, 4); // nbid = CellHeader.extra
            let lbl_not_is_arr = a.buf.new_label();
            a.cmp32_ri(SCR1, BID_ARRAY_IS_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_not_is_arr);
            // Inline `Array.isArray(args[0])`!
            a.test32_rr(SCR3, SCR3);
            let lbl_ia_false = a.buf.new_label();
            let lbl_ia_true = a.buf.new_label();
            a.jcc(Cc::E, lbl_ia_false);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(Gpr::Rdi, VAL_PTAG_MASK);
            a.and_rr(SCR2, Gpr::Rdi);
            a.mov_ri64(Gpr::Rdi, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_ia_false);
            a.mov32_rr(SCR2, SCR0);
            a.movzx_rm8_sib(SCR0, R_CAGE, SCR2, 1, 0);
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::E, lbl_ia_true);
            a.cmp32_ri(SCR0, ibex_heap::CellKind::Proxy as i32);
            a.jcc(Cc::E, lbl_miss);
            a.buf.bind(lbl_ia_false);
            a.mov_ri64(SCR0, VAL_ETAG_FALSE);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.xor32_rr(Gpr::Rax, Gpr::Rax);
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1);
            a.ret();
            a.buf.bind(lbl_ia_true);
            a.mov_ri64(SCR0, VAL_ETAG_TRUE);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.xor32_rr(Gpr::Rax, Gpr::Rax);
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_not_is_arr);
            // Inline `Array.prototype.pop()` (0-arg fast path, handles PackedDouble & PackedValues
            // directly in hot asm without C FFI — hot in RBush `multiSelect`/`search`/`_all` & Prettier!).
            let lbl_not_pop = a.buf.new_label();
            a.cmp32_ri(SCR1, BID_ARRAY_POP as i32);
            a.jcc(Cc::Ne, lbl_not_pop);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8); // tv = arr
            a.mov_rr(SCR2, SCR0);
            a.mov_ri64(Gpr::Rdi, VAL_PTAG_MASK);
            a.and_rr(SCR2, Gpr::Rdi);
            a.mov_ri64(Gpr::Rdi, VAL_PTAG_OBJECT);
            a.cmp_rr(SCR2, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_not_pop);
            a.mov32_rr(SCR2, SCR0); // arr_off
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0); // meta
            a.mov32_rr(SCR0, Gpr::Rdi);
            a.and32_ri(SCR0, 0xFF | C_FLAG_FROZEN | C_FLAG_ARRAY_HAS_INDEX_PROPS);
            a.cmp32_ri(SCR0, CELL_ARRAY as i32);
            a.jcc(Cc::Ne, lbl_not_pop);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, ARR_OFF_PROPS as i32);
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::Ne, lbl_not_pop);
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // len
            let lbl_pop_empty = a.buf.new_label();
            a.test32_rr(SCR0, SCR0);
            a.jcc(Cc::E, lbl_pop_empty);
            a.sub_ri32(SCR0, 1); // nlen = len - 1
            a.mov_rm32_sib(SCR3, R_CAGE, SCR2, 1, ARR_OFF_STORAGE as i32); // st_off
            a.test32_rr(SCR3, SCR3);
            a.jcc(Cc::E, lbl_not_pop);
            a.shr32_imm(Gpr::Rdi, 16); // ek
            a.test32_rr(Gpr::Rdi, Gpr::Rdi);
            let lbl_pop_sv = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_pop_sv);
            // PackedDouble (`ek == 0`)
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR3, 1, DA_OFF_LEN as i32);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::Ae, lbl_not_pop);
            a.mov_mr32_sib(R_CAGE, SCR3, 1, DA_OFF_LEN as i32, SCR0);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR0);
            a.lea_sib(SCR2, R_CAGE, SCR3, 1, DA_OFF_DATA as i32);
            a.mov_rm64_sib(SCR0, SCR2, SCR0, 8, 0);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.xor32_rr(Gpr::Rax, Gpr::Rax);
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_pop_sv);
            a.cmp32_ri(Gpr::Rdi, 1); // PackedValues (`ek == 1`, zero holes!)
            a.jcc(Cc::Ne, lbl_not_pop);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR3, 1, SVA_OFF_LEN as i32);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::Ae, lbl_not_pop);
            a.mov_mr32_sib(R_CAGE, SCR3, 1, SVA_OFF_LEN as i32, SCR0);
            a.mov_mr32_sib(R_CAGE, SCR2, 1, 4, SCR0);
            a.lea_sib(SCR2, R_CAGE, SCR3, 1, SVA_OFF_DATA as i32);
            a.mov_rm32_sib(SCR0, SCR2, SCR0, 4, 0);
            a.call_rel(unpack_lbl);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.xor32_rr(Gpr::Rax, Gpr::Rax);
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_pop_empty);
            a.mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.xor32_rr(Gpr::Rax, Gpr::Rax);
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1);
            a.ret();

            a.buf.bind(lbl_not_pop);
            a.movzx_rm16(SCR3, Gpr::Rsp, 0); // reload argc (may have been clobbered by pop check!)
            a.cmp32_ri(SCR1, 200); // BID_INVOKE_HOST_CAP (200) & BID_INVOKE_EXTERNAL_NATIVE (201) -> slow
            a.jcc(Cc::E, lbl_miss);
            a.cmp32_ri(SCR1, 201);
            a.jcc(Cc::E, lbl_miss);
        }
        self.emit_save_alloc_caller_gprs();
        {
            // Assemble ascending `args_buf[0..3]` on stack (`sub rsp, 32` keeps 16B alignment!),
            // save `nbid` (`SCR1`) and `argc` (`SCR3`) into callee-arg regs!
            // `ibex_try_call_native_fast(vm[rdi], cage[rsi], bid[rdx], tv[rcx], args[r8], argc[r9], out_res[rsp+0])`
            // Wait: 7th arg `out_res` is on the stack (`[rsp + 0]`), and we must keep `rsp % 16 == 0`!
            // Allocate 48B (`sub rsp, 48`, 48 % 16 == 0):
            //   `[rsp + 0]` = 7th arg `out_res = &rbp[OFF_TMP_OUT]`
            //   `[rsp + 16]` = `args[0]`, `[rsp + 24]` = `args[1]`, `[rsp + 32]` = `args[2]`!
            // Note: `SCR1 = nbid`, `SCR3 = argc` are still live across `emit_save_alloc_caller_gprs`
            // (which only pushes `r8, r9, r10, rcx` and XMMs; does NOT touch `r11`, `rsi`, `rax`, `rdx`, `rdi`)!
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, 48);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_mr64(Gpr::Rsp, 16, SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 24);
            a.mov_mr64(Gpr::Rsp, 24, SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 32);
            a.mov_mr64(Gpr::Rsp, 32, SCR0);
            a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_mr64(Gpr::Rsp, 0, SCR0); // 7th arg: out_res
            a.mov32_rr(Gpr::R9, SCR3);     // 6th arg: argc
            a.lea(Gpr::R8, Gpr::Rsp, 16);  // 5th arg: args
            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT - 8); // 4th arg: tv
            a.mov32_rr(Gpr::Rdx, SCR1);    // 3rd arg: bid
            a.mov_rr(Gpr::Rsi, R_CAGE);    // 2nd arg: cage
            a.mov_rr(Gpr::Rdi, R_VM);      // 1st arg: vm
            a.mov_rm64(Gpr::R11, R_VM, VM_OFF_JIT_HELPERS as i32);
            a.mov_rm64(Gpr::R11, Gpr::R11, ((JitHelperId::TryCallNativeFast as usize) * 8) as i32);
            a.call_r(Gpr::R11);
            a.add_ri32(Gpr::Rsp, 48);
        }
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_miss);
            a.xor32_rr(Gpr::Rax, Gpr::Rax); // STATUS_OK
            a.add_ri32(Gpr::Rsp, 8);
            a.mov_ri32(SCR1, 1); // hit!
            a.ret();

            a.buf.bind(lbl_miss);
            a.add_ri32(Gpr::Rsp, 8);
            a.xor32_rr(SCR1, SCR1);  // miss!
            a.ret();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_call_fast_or_slow(
        &mut self,
        dst: ValId,
        args: &[ValId],
        dst_bc_reg: u8,
        bc_pc: u32,
        post_pc: u32,
        deopt: u32,
    ) {
        // `emit_call_fast_or_slow`: dead `_dlbl` deleted (`LLP 0030.001` §2.1).
        if args.len() <= 8 {
            for (i, &av) in args.iter().enumerate() {
                self.load_gp(SCR0, av);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8, SCR0);
            }
            if args.is_empty() {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR0);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
            } else if args.len() == 1 {
                X64Asm::new(&mut self.buf).mov_ri64(SCR0, VAL_ETAG_UNDEFINED);
                X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 24, SCR0);
            }
            let lbl_slow = self.buf.new_label();
            let lbl_after_call = self.buf.new_label();
            // Direct JIT-to-JIT call via 5-byte `call_rel(direct_call_stub)` (shrinks hot call sites 10×!):
            #[cfg(feature = "jit")]
            {
                let stub = match self.direct_call_stub {
                    Some(l) => l,
                    None => {
                        let l = self.buf.new_label();
                        self.direct_call_stub = Some(l);
                        l
                    }
                };
                let packed = (args.len() as u32) | ((dst_bc_reg as u32) << 16);
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_ri32(SCR0, packed as i32);
                a.mov_ri32(SCR2, post_pc as i32);
                a.call_rel(stub);
                a.test32_rr(SCR1, SCR1);
                a.jcc(Cc::E, lbl_slow);
                a.jmp(lbl_after_call);
            }

            #[cfg(feature = "jit")]
            self.buf.set_section(Section::Far);
            self.buf.bind(lbl_slow);
            if args.len() <= 2 {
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
                let arg_buf_bytes = (((args.len() * 8) + 15) & !15) as i32;
                self.emit_save_alloc_caller_gprs();
                X64Asm::new(&mut self.buf).sub_ri32(Gpr::Rsp, arg_buf_bytes);
                for i in 0..args.len() {
                    let mut a = X64Asm::new(&mut self.buf);
                    a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16 - (i as i32) * 8);
                    a.mov_mr64(Gpr::Rsp, (i as i32) * 8, SCR0);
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
                X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 48 + arg_buf_bytes);
                self.emit_restore_alloc_caller_gprs();
            }
            #[cfg(feature = "jit")]
            {
                X64Asm::new(&mut self.buf).jmp(lbl_after_call);
                self.buf.set_section(Section::Hot);
            }
            self.buf.bind(lbl_after_call);
        } else {
            let arg_buf_bytes = (((args.len() * 8) + 15) & !15) as i32;
            self.emit_save_alloc_caller_gprs();
            X64Asm::new(&mut self.buf).sub_ri32(Gpr::Rsp, arg_buf_bytes);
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
            X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 48 + arg_buf_bytes);
            self.emit_restore_alloc_caller_gprs();
        }
        let lbl_ok = self.buf.new_label();
        let lbl_non_ok = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, lbl_non_ok);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_non_ok);
        // Compact 12-byte RIP-relative `CalleeBudgetPause` exit (`LLP 0030.001` §2.2),
        // replacing the per-call open-coded register-materialization loop!
        let lbl_callee_budget = self.alloc_callee_budget_stub(deopt, dst_bc_reg);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, STATUS_BUDGET);
            a.jcc(Cc::E, lbl_callee_budget);
        }
        if self.hir.has_exc_handlers {
            let tlbl = self.alloc_throw_stub(deopt);
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, STATUS_THROW);
            a.jcc(Cc::E, tlbl);
        }
        self.emit_epilogue_return_eax();
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_ok);
        X64Asm::new(&mut self.buf).mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        self.store_gp(dst, SCR0);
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
        self.load_gp(SCR0, callee);
        self.load_gp(SCR1, this_val);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR1);
        }
        self.emit_call_fast_or_slow(dst, args, dst_bc_reg, bc_pc, post_pc, deopt);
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
        let lbl_get_slow = self.buf.new_label();
        let lbl_got_callee = self.buf.new_label();
        let gi_stub = match self.get_by_id_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.get_by_id_stub = Some(l);
                l
            }
        };
        self.load_gp(SCR0, obj);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0); // receiver = obj
            a.mov_ri32(SCR2, (ic as i32) * (SIZE_PIC4 as i32));
            a.call_rel(gi_stub);
            a.test32_rr(SCR1, SCR1);
            a.jcc(Cc::E, lbl_get_slow);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0); // callee
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_get_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT - 8);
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
            a.jmp(lbl_got_callee);
        }
        self.buf.bind(lbl_pic_miss);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT - 16, Gpr::Rax); // save gk (`2` = getter, `0` = miss)
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, 48); // 16B aligned
            a.mov_ri32(SCR0, atom as i32);
            a.mov_mr64(Gpr::Rsp, 0, SCR0);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_FM_PTR);
            a.mov_rm64(SCR0, SCR0, FM_OFF_ICS as i32);
            a.add_ri32(SCR0, (ic as i32) * (SIZE_PIC4 as i32));
            a.mov_mr64(Gpr::Rsp, 8, SCR0);
            a.mov_ri32(SCR0, dst_bc_reg as i32);
            a.mov_mr64(Gpr::Rsp, 16, SCR0);
            a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_mr64(Gpr::Rsp, 24, SCR0);
            a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_mr64(Gpr::Rsp, 32, SCR0);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_FP);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
            a.mov_ri32(Gpr::Rcx, bc_pc as i32);
            a.mov_ri32(Gpr::R8, post_pc as i32);
            a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT - 8);
        }
        self.emit_call_helper(JitHelperId::CompactGetIdSlow);
        X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 48);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            let lbl_ok = a.buf.new_label();
            a.jcc(Cc::E, lbl_ok);
            a.mov_mr32(R_VM, VM_OFF_STATUS as i32, Gpr::Rax);
            a.buf.bind(lbl_ok);
        }
        self.emit_check_vm_status_after_helper_ex(deopt, Some(dst_bc_reg), Some(bc_pc), Some(lbl_got_callee));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_got_callee);
        // Now `[rbp + OFF_TMP_OUT]` = callee, `[rbp + OFF_TMP_OUT - 8]` = receiver (`obj`)!
        self.emit_call_fast_or_slow(dst, args, dst_bc_reg, bc_pc, post_pc, deopt);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_construct(
        &mut self,
        dst: ValId,
        callee: ValId,
        args: &[ValId],
        dst_bc_reg: u8,
        bc_pc: u32,
        post_pc: u32,
        deopt: u32,
    ) {
        self.load_gp(SCR0, callee);
        X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rbp, OFF_TMP_OUT, SCR0);
        let arg_buf_bytes = (((args.len().max(1) * 8) + 15) & !15) as i32;
        self.emit_save_alloc_caller_gprs();
        X64Asm::new(&mut self.buf).sub_ri32(Gpr::Rsp, arg_buf_bytes);
        for (ai, &av) in args.iter().enumerate() {
            self.load_gp(SCR0, av);
            X64Asm::new(&mut self.buf).mov_mr64(Gpr::Rsp, (ai as i32) * 8, SCR0);
        }
        {
            // ibex_aot_compact_construct(vm, fp, fm, pc, post_pc, cv, args, argc, dst, out_ret)
            // 10 args: rdi=vm, rsi=fp, rdx=fm, rcx=pc, r8=post_pc, r9=cv;
            // stack (4 args = 32B -> 16B aligned!): [rsp+0]=args, [rsp+8]=argc, [rsp+16]=dst, [rsp+24]=out_ret
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(SCR1, Gpr::Rsp);
            a.lea(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.push(SCR0); // out_ret
            a.mov_ri64(SCR0, dst_bc_reg as u64);
            a.push(SCR0); // dst
            a.mov_ri64(SCR0, args.len() as u64);
            a.push(SCR0); // argc
            a.push(SCR1); // args
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_FP);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_FM_PTR);
            a.mov_ri32(Gpr::Rcx, bc_pc as i32);
            a.mov_ri32(Gpr::R8, post_pc as i32);
            a.mov_rm64(Gpr::R9, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::CompactConstruct);
        X64Asm::new(&mut self.buf).add_ri32(Gpr::Rsp, 32 + arg_buf_bytes);
        self.emit_restore_alloc_caller_gprs();
        let lbl_ok = self.buf.new_label();
        let lbl_non_ok = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::Ne, lbl_non_ok);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_non_ok);
        let lbl_callee_budget = self.alloc_callee_budget_stub(deopt, dst_bc_reg);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, STATUS_BUDGET);
            a.jcc(Cc::E, lbl_callee_budget);
        }
        if self.hir.has_exc_handlers {
            let tlbl = self.alloc_throw_stub(deopt);
            let mut a = X64Asm::new(&mut self.buf);
            a.cmp32_ri(Gpr::Rax, STATUS_THROW);
            a.jcc(Cc::E, tlbl);
        }
        self.emit_epilogue_return_eax();
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_ok);
        X64Asm::new(&mut self.buf).mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
        self.store_gp(dst, SCR0);
    }

    pub(super) fn emit_tagged_strict_eq(&mut self, dst: ValId, va: ValId, vb: ValId, is_neq: bool) {
        // Ultra-fast specialization when either operand is a compile-time immediate constant
        // (`undefined`, `null`, `true`, `false` — i.e. `ConstTagged(bits)` where `bits >= VAL_FIRST_TAG_BITS`
        // and tag is NOT String/BigInt): strict equality is a SINGLE 64-bit integer compare (`cmp + setcc`,
        // shrinking `RequireObject` / `x === null` / `x === undefined` from 260 bytes -> 18 bytes!).
        let imm_const = match (&self.hir.inst(va).op, &self.hir.inst(vb).op) {
            (_, &HirOp::ConstTagged(bits))
                if bits >= VAL_FIRST_TAG_BITS
                    && (bits & VAL_PTAG_MASK) != VAL_PTAG_STRING
                    && (bits & VAL_PTAG_MASK) != VAL_PTAG_BIGINT =>
            {
                Some((va, bits))
            }
            (&HirOp::ConstTagged(bits), _)
                if bits >= VAL_FIRST_TAG_BITS
                    && (bits & VAL_PTAG_MASK) != VAL_PTAG_STRING
                    && (bits & VAL_PTAG_MASK) != VAL_PTAG_BIGINT =>
            {
                Some((vb, bits))
            }
            _ => None,
        };
        if let Some((other, bits)) = imm_const {
            self.load_gp(SCR0, other);
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_ri64(SCR1, bits);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if is_neq { Cc::Ne } else { Cc::E }, SCR0);
            }
            self.store_gp(dst, SCR0);
            return;
        }
        // Fast specialization when either operand is a non-zero finite number constant (`BoxF64(ConstF64(bits))`
        // where `d != 0.0 && !d.is_nan()`, e.g. `b !== -1` in Delaunator `_link`!):
        // Two IEEE-754 doubles are `===` to a finite non-zero double `bits` IFF their raw 64-bit bits are IDENTICAL!
        // (No `-0.0 === +0.0` edge case, no NaN edge case, and non-numbers have `>= VAL_FIRST_TAG_BITS` != `bits`!)
        let nz_f64_const = |v: ValId| -> Option<u64> {
            let bits = match self.hir.inst(v).op {
                HirOp::BoxF64(inner) => match self.hir.inst(inner).op {
                    HirOp::ConstF64(b) => b,
                    _ => return None,
                },
                HirOp::ConstTagged(b) if b < VAL_FIRST_TAG_BITS => b,
                _ => return None,
            };
            let d = f64::from_bits(bits);
            if d.is_finite() && d != 0.0 {
                Some(bits)
            } else {
                None
            }
        };
        if let Some((other, bits)) = nz_f64_const(vb)
            .map(|b| (va, b))
            .or_else(|| nz_f64_const(va).map(|b| (vb, b)))
        {
            self.load_gp(SCR0, other);
            {
                let mut a = X64Asm::new(&mut self.buf);
                a.mov_ri64(SCR1, bits);
                a.cmp_rr(SCR0, SCR1);
                a.setcc(if is_neq { Cc::Ne } else { Cc::E }, SCR0);
            }
            self.store_gp(dst, SCR0);
            return;
        }
        // Fast specialization when either operand is a known 1-char ASCII `AsciiCodeToStr`
        // (e.g. MiniSearch `key[i] !== query[j]` inside the DP inner loop!).
        // Check: `a === b` directly handles identical interned `ascii_chars` pointers in 2 insns;
        // if unequal, check if `other` is ALSO `PTAG_STRING` of `len == 1` — if not, false;
        // if both are 1-byte `CELL_STRING_INLINE` of `len == 1`, compare the single byte at `+16`
        // (ZERO byte loop, ZERO `VAL_FIRST_TAG_BITS` / `BigInt` / `F_SCR` checks in hot code!).
        let ascii_pair = match (&self.hir.inst(va).op, &self.hir.inst(vb).op) {
            (_, &HirOp::AsciiCodeToStr { .. }) => Some((vb, va)),
            (&HirOp::AsciiCodeToStr { .. }, _) => Some((va, vb)),
            _ => None,
        };
        if let Some((ascii_v, other_v)) = ascii_pair {
            self.load_gp(SCR0, ascii_v);
            self.load_gp(SCR1, other_v);
            let lbl_check_str = self.buf.new_label();
            let lbl_true = self.buf.new_label();
            let lbl_false = self.buf.new_label();
            let lbl_done = self.buf.new_label();
            let lbl_slow = self.buf.new_label();
            {
                let mut a = X64Asm::new(&mut self.buf);
                // Pointer equality fast hit (`vm->ascii_chars[c] == vm->ascii_chars[c]` -> 100% hit for equal chars!)
                a.cmp_rr(SCR0, SCR1);
                a.jcc(Cc::E, lbl_true);
                // Check `other_v` is `PTAG_STRING` with `len == 1` (if not, definitely `!=`!)
                a.mov_rr(SCR2, SCR1);
                a.mov_ri64(SCR3, VAL_PTAG_MASK);
                a.and_rr(SCR2, SCR3);
                a.mov_ri64(SCR3, VAL_PTAG_STRING);
                a.cmp_rr(SCR2, SCR3);
                a.jcc(Cc::Ne, lbl_false);
                a.mov32_rr(SCR3, SCR1); // other_off
                a.mov_rm32_sib(SCR2, R_CAGE, SCR3, 1, 4); // other_len
                a.cmp32_ri(SCR2, 1);
                a.jcc(Cc::Ne, lbl_false);
                // Check `other_v` is 1-byte `CELL_STRING_INLINE` and compare single byte at `+16`!
                a.mov_rm32_sib(SCR2, R_CAGE, SCR3, 1, 0);
                a.and32_ri(SCR2, 0x00FF | C_FLAG_TWO_BYTE);
                a.cmp32_ri(SCR2, CELL_STRING_INLINE as i32);
                a.jcc(Cc::Ne, lbl_check_str);
                a.mov32_rr(SCR2, SCR0); // ascii_off (always 1-byte CELL_STRING_INLINE!)
                a.movzx_rm8_sib(SCR2, R_CAGE, SCR2, 1, STR_INLINE_OFF_DATA as i32);
                a.movzx_rm8_sib(SCR3, R_CAGE, SCR3, 1, STR_INLINE_OFF_DATA as i32);
                a.cmp32_rr(SCR2, SCR3);
                a.jcc(Cc::E, lbl_true);
                a.jmp(lbl_false);
            }
            self.buf.set_section(Section::Far);
            self.buf.bind(lbl_check_str);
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
            return;
        }
        // Fast specialization when either operand is a KNOWN non-negative `i32` boxed to `f64`
        // (`BoxF64(I32ToF64(iv))` with `i32_min >= 0`, e.g. `InlineStrCharCode` in PostCSS `nextToken`
        // or `DataViewGetU8` in MsgPack!):
        // Wait: if `iv` can be `0`, `-0.0 === +0.0`! For `b = +0.0` or `-0.0`, `ucomisd` handles both
        // in 4 instructions (18 bytes vs 260 bytes!), and for non-number `other`, `other >= FIRST_TAG_BITS`
        // immediately returns `false`!
        let known_num_pair = if self.hir.val_ty(va).is_known_number() {
            Some((va, vb))
        } else if self.hir.val_ty(vb).is_known_number() {
            Some((vb, va))
        } else {
            None
        };
        if let Some((num_v, other_v)) = known_num_pair {
            self.load_gp(SCR0, num_v);
            self.load_gp(SCR1, other_v);
            let lbl_false = self.buf.new_label();
            let lbl_done = self.buf.new_label();
            {
                let mut a = X64Asm::new(&mut self.buf);
                // If `other_v >= VAL_FIRST_TAG_BITS` (not a number), strictly unequal!
                a.mov_ri64(SCR2, VAL_FIRST_TAG_BITS);
                a.cmp_rr(SCR1, SCR2);
                a.jcc(Cc::Ae, lbl_false);
                // Both are IEEE-754 doubles: `ucomisd` handles `+0.0 === -0.0` and `NaN !== NaN`!
                // CRITICAL: `setcc` emits `and32_ri(dst, 1)` which CLOBBERS EFLAGS (`ZF`/`PF`), so
                // emit BOTH `setcc_raw` BEFORE masking!
                a.movq_xmm_gpr(F_SCR0, SCR0);
                a.movq_xmm_gpr(F_SCR1, SCR1);
                a.ucomisd(F_SCR0, F_SCR1);
                if is_neq {
                    // `!=` is true if `PF=1` (NaN) OR `ZF=0`!
                    a.setcc_raw(Cc::Ne, SCR0);
                    a.setcc_raw(Cc::P, SCR1);
                    a.or32_rr(SCR0, SCR1);
                    a.and32_ri(SCR0, 1);
                } else {
                    // `==` is true iff `PF=0` AND `ZF=1`!
                    a.setcc_raw(Cc::E, SCR0);
                    a.setcc_raw(Cc::Np, SCR1);
                    a.and32_rr(SCR0, SCR1);
                    a.and32_ri(SCR0, 1);
                }
                a.jmp(lbl_done);
                a.buf.bind(lbl_false);
                a.mov_ri32(SCR0, i32::from(is_neq));
                a.buf.bind(lbl_done);
            }
            self.store_gp(dst, SCR0);
            return;
        }
        // General polymorphic `TaggedStrictEq` / `TaggedStrictNeq`: call shared per-function
        // `strict_eq_stub` (`5`-byte `call_rel`, shrinking every site from ~260 B to ~18 B!).
        let stub = match self.strict_eq_stub {
            Some(l) => l,
            None => {
                let l = self.buf.new_label();
                self.strict_eq_stub = Some(l);
                l
            }
        };
        self.load_gp(SCR0, va);
        self.load_gp(SCR1, vb);
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.call_rel(stub);
            if is_neq {
                a.mov_ri32(SCR1, 1);
                a.xor32_rr(SCR0, SCR1);
            }
        }
        self.store_gp(dst, SCR0);
    }

    /// Shared per-function `TaggedStrictEq` subroutine (`Section::Hot`).
    /// Inputs: `SCR0 = va`, `SCR1 = vb`. Output: `SCR0 = 0` or `1` (exact JS `===`).
    pub(super) fn emit_strict_eq_shared_stub(&mut self, lbl_stub: super::Label) {
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_stub);
        let lbl_num = self.buf.new_label();
        let lbl_slow_str = self.buf.new_label();
        let lbl_slow = self.buf.new_label();
        let lbl_true = self.buf.new_label();
        let lbl_false = self.buf.new_label();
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
            let lbl_check_bigint = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_check_bigint);
            // Fast inline 1-byte `CELL_STRING_INLINE` equality:
            a.mov32_rr(SCR2, SCR0); // off_a
            a.mov32_rr(SCR3, SCR1); // off_b
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 4); // len_a
            a.mov_rm32_sib(SCR0, R_CAGE, SCR3, 1, 4); // len_b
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
            let lbl_str_byte_loop = a.buf.new_label();
            a.xor32_rr(SCR0, SCR0);
            a.buf.bind(lbl_str_byte_loop);
            a.movzx_rm8_sib(SCR1, SCR2, SCR0, 1, 0);
            a.buf.emit_bytes(&[0x44, 0x38, 0x1C, 0x06]); // cmp [rsi + rax], r11b
            a.jcc(Cc::Ne, lbl_false);
            a.add_ri32(SCR0, 1);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::B, lbl_str_byte_loop);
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
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow_str);
        {
            // Restore tagged `va` (`SCR0 = VAL_PTAG_STRING | SCR2`) before falling into `SlowStrictEq`!
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_ri64(SCR0, VAL_PTAG_STRING);
            a.or_rr(SCR0, SCR2);
        }
        self.buf.bind(lbl_slow);
        {
            // Inside `call_rel(stub)`, `rsp` is 8-byte shifted (`rsp % 16 == 8`) -> `sub rsp, 8` restores 16B alignment!
            let mut a = X64Asm::new(&mut self.buf);
            a.sub_ri32(Gpr::Rsp, 8);
        }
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
            a.add_ri32(Gpr::Rsp, 8);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.setcc(Cc::Ne, SCR0);
            a.ret();
        }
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
            a.jmp(lbl_done);
        }
        self.buf.set_section(Section::Far);
        self.buf.bind(lbl_slow);
        // Fast inline nursery bump for 2 short 1-byte `CELL_STRING_INLINE` strings (`len_a + len_b <= 32`)!
        // Saves full caller-save register spills + C FFI call on hot string concat (`m-alloc-concat`, `j4-schema`).
        let lbl_try_c_str = self.buf.new_label();
        let lbl_really_slow = self.buf.new_label();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 8, SCR0);  // save a
            a.mov_mr64(Gpr::Rbp, OFF_TMP_OUT - 16, SCR1); // save b
            // Check BOTH operands are `PTAG_STRING` & `!gc_stress`
            a.mov_ri64(SCR3, VAL_PTAG_MASK);
            a.mov_rr(SCR2, SCR0);
            a.and_rr(SCR2, SCR3);
            a.mov_ri64(Gpr::Rdi, VAL_PTAG_STRING);
            a.cmp_rr(SCR2, Gpr::Rdi);
            let lbl_check_b_str = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_check_b_str);
            a.mov_rr(SCR2, SCR1);
            a.and_rr(SCR2, SCR3);
            a.cmp_rr(SCR2, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_try_c_str); // a is string, b is non-string -> C `try_add_str_fast`
            // Both `a` and `b` are `PTAG_STRING`! Check `!gc_stress`, both `CELL_STRING_INLINE` 1-byte (`meta & 0x20FF == CELL_STRING_INLINE`)!
            a.movzx_rm8(SCR2, R_VM, VM_OFF_GC_STRESS as i32);
            a.test32_rr(SCR2, SCR2);
            a.jcc(Cc::Ne, lbl_try_c_str);
            a.mov32_rr(SCR2, SCR0); // a_off
            a.mov32_rr(SCR3, SCR1); // b_off
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR2, 1, 0);
            a.and32_ri(Gpr::Rdi, 0x00FF | C_FLAG_TWO_BYTE);
            a.cmp32_ri(Gpr::Rdi, CELL_STRING_INLINE as i32);
            a.jcc(Cc::Ne, lbl_try_c_str);
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR3, 1, 0);
            a.and32_ri(Gpr::Rdi, 0x00FF | C_FLAG_TWO_BYTE);
            a.cmp32_ri(Gpr::Rdi, CELL_STRING_INLINE as i32);
            a.jcc(Cc::Ne, lbl_try_c_str);
            // Load `la`, `lb`; fast-return non-empty operand if either is empty; inline bump if `la + lb <= 32`!
            a.mov_rm32_sib(SCR0, R_CAGE, SCR2, 1, 4); // la
            a.mov_rm32_sib(SCR1, R_CAGE, SCR3, 1, 4); // lb
            a.test32_rr(SCR0, SCR0);
            let lbl_nonempty_a = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_nonempty_a);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.jmp(lbl_done);
            a.buf.bind(lbl_nonempty_a);
            a.test32_rr(SCR1, SCR1);
            let lbl_nonempty_b = a.buf.new_label();
            a.jcc(Cc::Ne, lbl_nonempty_b);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.jmp(lbl_done);
            a.buf.bind(lbl_nonempty_b);
            a.lea_sib(Gpr::Rdi, SCR0, SCR1, 1, 0); // total = la + lb
            a.cmp32_ri(Gpr::Rdi, 32);
            a.jcc(Cc::A, lbl_try_c_str);
            // sz = (16 + total + 7) & !7
            a.lea(SCR0, Gpr::Rdi, 23);
            a.and32_ri(SCR0, !7u32);
            a.mov_rm32(SCR1, R_VM, VM_OFF_NURSERY_PTR as i32); // dst_off
            a.add32_rr(SCR0, SCR1); // new_ptr
            a.mov_rm32(SCR2, R_VM, VM_OFF_NURSERY_END as i32);
            a.cmp32_rr(SCR0, SCR2);
            a.jcc(Cc::A, lbl_try_c_str);
            a.mov_mr32(R_VM, VM_OFF_NURSERY_PTR as i32, SCR0);
            // Write StringInlineCell header at `cage + dst_off`:
            // `[0..4]=CELL_STRING_INLINE`, `[4..8]=total`, `[8..12]=0 (hash)`, `[12..16]=total (byte_len)`
            a.lea_sib(SCR2, R_CAGE, SCR1, 1, 0); // dst_ptr = cage + dst_off
            a.mov_ri32(SCR0, CELL_STRING_INLINE as i32);
            a.mov_mr32(SCR2, 0, SCR0);
            a.mov_mr32(SCR2, 4, Gpr::Rdi);
            a.xor32_rr(SCR0, SCR0);
            a.mov_mr32(SCR2, 8, SCR0);
            a.mov_mr32(SCR2, 12, Gpr::Rdi);
            // Save `dst_off` at `[rbp + OFF_TMP_OUT]`
            a.mov_mr32(Gpr::Rbp, OFF_TMP_OUT, SCR1);
            // Copy `a` bytes (`0..la`) from `cage + a_off + 16` -> `dst_ptr + 16`
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 8); // a_off
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR3, 1, 4); // la
            a.lea_sib(SCR3, R_CAGE, SCR3, 1, STR_INLINE_OFF_DATA as i32); // src_a
            a.lea(SCR2, SCR2, STR_INLINE_OFF_DATA as i32); // dst_data
            // Byte copy loop for `a` (`SCR0 = 0..la`)
            let lbl_cpa = a.buf.new_label();
            a.xor32_rr(SCR0, SCR0);
            a.buf.bind(lbl_cpa);
            a.movzx_rm8_sib(SCR1, SCR3, SCR0, 1, 0);
            // `mov [rdx + rax], r11b` (`44 88 1c 02`)
            a.buf.emit_bytes(&[0x44, 0x88, 0x1C, 0x02]);
            a.add_ri32(SCR0, 1);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::B, lbl_cpa);
            // Advance `dst_data += la`, copy `b` bytes (`0..lb`)
            a.add_rr(SCR2, Gpr::Rdi);
            a.mov_rm32(SCR3, Gpr::Rbp, OFF_TMP_OUT - 16); // b_off
            a.mov_rm32_sib(Gpr::Rdi, R_CAGE, SCR3, 1, 4); // lb
            a.lea_sib(SCR3, R_CAGE, SCR3, 1, STR_INLINE_OFF_DATA as i32);
            let lbl_cpb = a.buf.new_label();
            a.xor32_rr(SCR0, SCR0);
            a.buf.bind(lbl_cpb);
            a.movzx_rm8_sib(SCR1, SCR3, SCR0, 1, 0);
            a.buf.emit_bytes(&[0x44, 0x88, 0x1C, 0x02]);
            a.add_ri32(SCR0, 1);
            a.cmp32_rr(SCR0, Gpr::Rdi);
            a.jcc(Cc::B, lbl_cpb);
            // Return `PTAG_STRING | dst_off`!
            a.mov_rm32(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.mov_ri64(SCR1, VAL_PTAG_STRING);
            a.or_rr(SCR0, SCR1);
            a.jmp(lbl_done);

            a.buf.bind(lbl_check_b_str);
            a.mov_rr(SCR2, SCR1);
            a.and_rr(SCR2, SCR3);
            a.cmp_rr(SCR2, Gpr::Rdi);
            a.jcc(Cc::Ne, lbl_really_slow);
            a.buf.bind(lbl_try_c_str);
        }
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_rr(Gpr::Rdi, R_VM);
            a.mov_rr(Gpr::Rsi, R_CAGE);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rm64(Gpr::Rcx, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.lea(Gpr::R8, Gpr::Rbp, OFF_TMP_OUT);
        }
        self.emit_call_helper(JitHelperId::TryAddStrFast);
        self.emit_restore_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.test32_rr(Gpr::Rax, Gpr::Rax);
            a.jcc(Cc::E, lbl_really_slow);
            a.mov_rm64(SCR0, Gpr::Rbp, OFF_TMP_OUT);
            a.jmp(lbl_done);
        }
        self.buf.bind(lbl_really_slow);
        self.emit_save_alloc_caller_gprs();
        {
            let mut a = X64Asm::new(&mut self.buf);
            a.mov_mr64(R_VM, VM_OFF_FP as i32, R_FP);
            a.mov_rm64(Gpr::Rdx, Gpr::Rbp, OFF_TMP_OUT - 16);
            a.mov_rm64(Gpr::Rsi, Gpr::Rbp, OFF_TMP_OUT - 8);
            a.mov_rr(Gpr::Rdi, R_VM);
        }
        self.emit_call_helper(JitHelperId::SlowAdd);
        self.emit_restore_alloc_caller_gprs();
        self.emit_check_vm_status_after_helper(deopt, Some(lbl_done));
        self.buf.set_section(Section::Hot);
        self.buf.bind(lbl_done);
        self.store_gp(dst, SCR0);
    }
}
