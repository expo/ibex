//! @ref LLP 0037.004#3-spatial-from-the-array-to-the-store — each store has its own recovery PC.
use super::*;

impl Arm64Emitter<'_> {
    // Restrict the existing compact helper to private typed arrays. Its typed
    // path checks the exact numeric index, logical bounds, fixed writable view,
    // buffer identity and backing capacity before converting a numeric value.
    // It neither invokes user code nor collects. A miss leaves memory intact.
    pub(super) fn aot_indexed_store(&mut self, obj: ValId, key: ValId, val: ValId, deopt: u32) {
        let miss = self.alloc_deopt_stub(deopt);
        // @ref LLP 0032.001#2.3 — an inlined body can assign the caller's PC
        // to both the store and its recovery map. Keep the old exit for those
        // maps, which would otherwise re-run this write on a later miss.
        if self.hir.insts.iter().any(|i| {
            !i.dead && matches!(i.op, HirOp::ChargeCallFuel { deopt: d, .. } if d == deopt)
        }) {
            Arm64Asm::new(&mut self.buf).b(miss);
            return;
        }
        self.load_gp(2, obj);
        self.load_gp(3, key);
        self.load_gp(4, val);
        if self.views.writes {
            self.checked_write();
        } else {
            self.guard_store_receiver(miss);
            self.compact_store();
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_w_imm(0, 1);
        a.b_cond(ArmCond::Ne, miss);
    }

    pub(super) fn guard_store_receiver(&mut self, miss: Label) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_pointer_tag(2, X_SCR0, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, miss);
        a.cbz_w(2, miss);
        a.add_x_uxtw(X_SCR0, X_CAGE, 2);
        a.ldrb_w(X_SCR1, X_SCR0, 0);
        a.cmp_w_imm(X_SCR1, u32::from(CELL_TYPED_ARRAY));
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(X_SCR1, X_SCR0, TA_OFF_BUFFER as u32);
        a.cbz_w(X_SCR1, miss);
        a.add_x(X_SCR0, X_CAGE, X_SCR1);
        a.ldr_w(X_SCR1, X_SCR0, 0);
        let flags = ibex_heap::FLAG_AB_SHARED | ibex_heap::FLAG_AB_RESIZABLE;
        a.mov_imm64(X_SCR0, u64::from(flags | 0xff));
        a.and_w(X_SCR0, X_SCR1, X_SCR0);
        a.cmp_w_imm(X_SCR0, u32::from(CELL_ARRAY_BUFFER));
        a.b_cond(ArmCond::Ne, miss);
    }

    pub(super) fn compact_store(&mut self) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        self.emit_call_helper(JitHelperId::CompactPutByVal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use ibex_vm::{Vm, VmConfig, abi::VmState};

    #[test]
    fn aot_indexed_store_uses_distinct_resume_pcs_and_checks_success() {
        let bc = ibex_compile::compile_source(
            "function flip(t,a,b,x,y){t[a]=x; t[b]=y; return x;} flip(new Uint32Array(2),0,1,4,7);",
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bc).unwrap();
        let cfg = CompileConfig {
            target: TargetArch::Aarch64,
            build: BuildConfig {
                skip_profitability: true,
                ..Default::default()
            },
            verify_always: true,
            ..Default::default()
        };
        let (mut hir, lir, code) =
            compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
        let mut stores = Vec::new();
        for inst in hir.insts.iter().filter(|i| !i.dead) {
            if let HirOp::PutByVal { deopt, .. } = inst.op {
                assert_eq!(hir.deopts[deopt as usize].bc_pc, inst.bc_pc);
                stores.push((inst.bc_pc, deopt as usize));
            }
        }
        assert_eq!(stores.len(), 2);
        assert_ne!(stores[0].0, stores[1].0);

        let mut buf = CodeBuf::new();
        let mut a = Arm64Asm::new(&mut buf);
        a.ldr_x(X_TMP, X_TMP, JitHelperId::CompactPutByVal as u32 * 8);
        a.blr(X_TMP);
        a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
        a.cmp_w_imm(0, 1);
        let checked_stores = |code: &CompiledCode| {
            code.bytes[..code.hot_len]
                .windows(buf.hot.len() + 4)
                .filter(|w| w.starts_with(&buf.hot))
                .map(|w| u32::from_le_bytes(w[buf.hot.len()..].try_into().unwrap()))
                .inspect(|b| assert_eq!(b & 0xff00_001f, 0x5400_0001)) // b.ne
                .count()
        };
        assert_eq!(checked_stores(&code), 2);
        // An exit from the second store must not replay the first one.
        hir.deopts[stores[1].1].bc_pc = stores[0].0;
        let guarded = emit_aarch64(&hir, &lir, false).unwrap();
        assert_eq!(checked_stores(&guarded), 1);
    }

    #[test]
    fn aot_indexed_store_helper_preserves_committed_stores_on_guard_miss() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let run = |vm: &mut Vm, src: &str| {
            vm.run_module(ibex_compile::compile_source(src, &Default::default()).unwrap())
                .unwrap();
        };
        run(
            &mut vm,
            r#"
            globalThis.bytes = new ArrayBuffer(16);
            globalThis.triangles = new Uint32Array(bytes, 4, 2);
            globalThis.edges = new Int32Array(bytes, 4, 2);
            globalThis.bad = { valueOf() { throw "must not coerce"; } };
        "#,
        );
        type Put = unsafe extern "C" fn(*mut VmState, *mut u8, u64, u64, u64) -> i32;
        assert!(!vm.state.jit_helpers.is_null());
        // SAFETY: this is the CompactPutByVal signature in ibex-vm/src/jit_rt.rs.
        let put: Put = unsafe {
            let entry = *vm
                .state
                .jit_helpers
                .add(JitHelperId::CompactPutByVal as usize);
            assert!(!entry.is_null());
            core::mem::transmute(entry)
        };
        let unsigned = vm.get_global("triangles").0;
        let signed = vm.get_global("edges").0;
        let bad = vm.get_global("bad").0;
        let mut store = |receiver, index: f64, bits| {
            let cage = vm.state.cage_base;
            // SAFETY: live receivers are rooted in this VM. The helper never collects.
            unsafe { put(&mut *vm.state, cage, receiver, index.to_bits(), bits) }
        };
        assert_eq!(store(unsigned, 0., 4_294_967_294_f64.to_bits()), 1);
        assert_eq!(store(signed, 1., (-1_f64).to_bits()), 1);
        assert_eq!(store(signed, 0., bad), 0);
        for index in [-1., 2., 0.5, f64::INFINITY, f64::NAN] {
            assert_eq!(store(unsigned, index, 42_f64.to_bits()), 0);
        }
        run(
            &mut vm,
            r#"
            const raw = new Int32Array(bytes);
            if (raw[0] !== 0 || raw[1] !== -2 || raw[2] !== -1 || raw[3] !== 0 ||
                triangles[0] !== 4294967294 || triangles[1] !== 4294967295) throw "store";
        "#,
        );
    }
}
