//! @ref LLP 0032.002#2.3 — pure probes use the active module's live caches.
//! A miss resumes at the original read before any getter or key conversion.
use super::*;

#[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
mod series;
#[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
pub(super) use series::Views;

// @ref LLP 0037.000#20 — use the active module's live cache. The same
// lookup serves the ordinary frame and a call-free predicate before entry.
pub(super) fn pic_base(a: &mut Arm64Asm<'_>, reg: u32, vm: u32, tmp: u32, fn_id: u32) {
    a.ldr_x(reg, vm, VM_OFF_FUNCS as u32);
    // Fold the offset of the live ics pointer into the scaled load when it fits.
    let off = u64::from(fn_id) * SIZE_FUNC_EXEC_META as u64 + FM_OFF_ICS as u64;
    if off < 4096 * 8 {
        a.ldr_x(reg, reg, off as u32);
    } else {
        a.mov_imm64(tmp, off);
        a.add_x(reg, reg, tmp);
        a.ldr_x(reg, reg, 0);
    }
}

// Return the address of the matching entry in pic. The consumer must
// still validate the kind, payload and any epoch before using the slot.
pub(super) fn find_way(a: &mut Arm64Asm<'_>, pic: u32, shape: u32, tmp: u32, slow: Label) {
    const { assert!(SIZE_PIC4 == 4 * SIZE_PIC_ENTRY) }
    a.ldr_w(tmp, pic, PIC_OFF_SHAPE_ID as u32);
    let more = a.buf.new_label();
    let found = a.buf.new_label();
    a.cmp_w(shape, tmp);
    a.b_cond(ArmCond::Ne, more);
    a.buf.set_section(Section::Far);
    a.buf.bind(more);
    for _ in 1..4 {
        a.add_x_imm(pic, pic, SIZE_PIC_ENTRY as u32);
        a.ldr_w(tmp, pic, PIC_OFF_SHAPE_ID as u32);
        a.cmp_w(shape, tmp);
        a.b_cond(ArmCond::Eq, found);
    }
    a.b(slow);
    a.buf.set_section(Section::Hot);
    a.buf.bind(found);
}

// @ref LLP 0032.002#2.3 — X6 is the receiver, X4 its live Pic4.
// Return the tagged callee in X5, leaving all allocated values intact.
pub(super) fn method_hit(a: &mut Arm64Asm<'_>, slow: Label) {
    const {
        assert!(SIZE_PIC4 == 4 * SIZE_PIC_ENTRY);
        assert!(OBJ_OFF_SLOTS == SVA_OFF_DATA && SV_TAG_OBJECT == 0);
    }
    a.cmp_pointer_tag(6, X_SCR0, VAL_PTAG_OBJECT);
    a.b_cond(ArmCond::Ne, slow);
    a.add_x_uxtw(0, X_CAGE, 6);
    a.ldrb_w(1, 0, 0);
    a.cmp_w_imm(1, u32::from(CELL_OBJECT));
    a.b_cond(ArmCond::Ne, slow);
    a.ldr_w(2, 0, 4);
    find_way(a, 4, 2, 3, slow);

    // XOR leaves just the low kind byte iff the packed epoch is current.
    a.ldr_w(0, 4, PIC_OFF_KIND_EPOCH as u32);
    a.ldr_w(1, X_VM, VM_OFF_PROTO_EPOCH as u32);
    a.eor_w_lsl(0, 0, 1, 8);
    const { assert!(PIC_OFF_SLOT == PIC_OFF_AUX_U32 + 4) }
    a.ldp_w(2, 3, 4, PIC_OFF_AUX_U32 as u32);
    a.cbz_w(2, slow);
    a.add_x(2, X_CAGE, 2);
    let slot = a.buf.new_label();
    a.cmp_w_imm(0, C_PIC_PROTO_INLINE);
    a.b_cond(ArmCond::Eq, slot);
    a.cmp_w_imm(0, C_PIC_PROTO_OVERFLOW);
    a.b_cond(ArmCond::Ne, slow);
    a.ldr_w(2, 2, OBJ_OFF_OVERFLOW as u32);
    a.cbz_w(2, slow);
    a.add_x(2, X_CAGE, 2);
    a.ldr_w(1, 2, SVA_OFF_LEN as u32);
    a.cmp_w(3, 1);
    a.b_cond(ArmCond::Cs, slow);
    // As in CompactGetById, the cache certifies an inline holder slot.
    a.buf.bind(slot);
    a.add_x_lsl(2, 2, 3, 2);
    a.ldr_w(5, 2, OBJ_OFF_SLOTS as u32);
    a.and_w_low_three(0, 5);
    a.cbnz_w(0, slow);
    a.movk_x(5, (VAL_PTAG_OBJECT >> 48) as u16, 48);
}

impl Arm64Emitter<'_> {
    pub(super) fn load_pic(&mut self, reg: u32, ic: u8) {
        debug_assert!(u16::from(ic) < self.hir.num_ics);
        let mut a = Arm64Asm::new(&mut self.buf);
        pic_base(&mut a, reg, X_VM, X_SCR0, self.hir.fn_id);
        match u32::from(ic) * SIZE_PIC4 as u32 {
            0 => {}
            delta @ 1..=4095 => a.add_x_imm(reg, reg, delta),
            delta => {
                a.mov_imm64(X_SCR0, u64::from(delta));
                a.add_x(reg, reg, X_SCR0);
            }
        }
    }

    pub(super) fn probe_field(&mut self, obj: ValId, atom: u16, ic: u8, miss: Label) {
        self.probe(JitHelperId::CompactGetById, obj, atom, ic, miss);
    }

    // @ref LLP 0024#242-property-access — a method call shares fewer
    // receivers than a read, so it must not finish with a read's answer.
    pub(super) fn probe_method(&mut self, obj: ValId, atom: u16, ic: u8, miss: Label) {
        self.probe(JitHelperId::CompactGetCallee, obj, atom, ic, miss);
    }

    fn probe(&mut self, helper: JitHelperId, obj: ValId, atom: u16, ic: u8, miss: Label) {
        if u16::from(ic) >= self.hir.num_ics {
            Arm64Asm::new(&mut self.buf).b(miss);
            return;
        }
        self.load_gp(2, obj);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        a.mov_imm64(3, u64::from(atom));
        self.load_pic(4, ic);
        let mut a = Arm64Asm::new(&mut self.buf);
        // The first sixteen bytes below the spills are reserved scratch.
        a.add_x_imm(5, X_SP, 0);
        self.emit_call_helper(helper);
        let mut a = Arm64Asm::new(&mut self.buf);
        // A getter hit is a request to call it, not a finished read.
        a.cmp_w_imm(0, 1);
        a.b_cond(ArmCond::Ne, miss);
    }

    // @ref LLP 0032.002#2.3 — only own data can resolve an unqualified binding.
    // A missing name can throw, unlike an absent property.
    #[cfg(any(
        target_os = "macos",
        not(all(unix, feature = "jit", target_arch = "aarch64"))
    ))]
    pub(super) fn global_slot(&mut self, dst: ValId, ic: u8, miss: Label) {
        self.load_pic(4, ic);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(2, X_VM, VM_OFF_GLOBAL_OBJ as u32);
        a.cbz_w(2, miss);
        a.add_x(2, X_CAGE, 2);
        self.own_slot(miss, true, false);
        self.store_gp(dst, X_SCR0);
    }

    // @ref LLP 0037.000#17 — immediately adjacent reads of the same
    // receiver can reuse its capacity (w0), shape (w1) and address (x2).
    // Each read must match its own live cache and check the slot.
    #[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
    pub(super) fn aot_field(&mut self, inst: &HirInst, prefix: &[InstId], suffix: &[InstId]) {
        let HirOp::GetById { obj, atom, ic, deopt, .. } = inst.op else { unreachable!() };
        let miss = self.alloc_deopt_stub(deopt);
        let dst = inst.val;
        let neighbor = prefix.iter().rev().take(6).chain(suffix.iter().take(6)).any(|id| {
            let op = &self.hir.insts[id.0 as usize];
            !op.dead && matches!(op.op, HirOp::GetById { obj: other, .. } if other == obj)
        });
        // @ref LLP 0037.000#22 — the prediction selects a lookup, never
        // the callee. Retain the ordinary guard at the eventual call.
        #[cfg(not(feature = "jit"))]
        if !neighbor && u16::from(ic) < self.hir.num_ics
            && matches!(self.hir.inst(obj).op, HirOp::GetGlobalById { .. })
            && suffix.iter().map(|id| &self.hir.insts[id.0 as usize]).any(|i| {
                !i.dead && matches!(i.op, HirOp::GuardNativeFn { val, builtin_id: BID_ARRAY_IS_ARRAY, .. }
                    if val == dst)
            })
            && math::array_check() != math::ArrayCheck::Off
        {
            self.native_method(dst, obj, atom, ic, miss);
            return;
        }
        // @ref LLP 0037.000#17 — a separate load followed by a call
        // may probe a live prototype method. Keep the original call,
        // including all callee checks and frame preparation.
        if !neighbor && u16::from(ic) < self.hir.num_ics
            && suffix.iter().map(|id| &self.hir.insts[id.0 as usize]).find(|i| !i.dead)
                .is_some_and(|i| matches!(i.op, HirOp::Call { callee, this_val, .. }
                    if callee == dst && this_val == obj))
            && self.hir.blocks.iter().any(|b| matches!(b.term,
                Terminator::Jump { is_backedge: true, .. } |
                Terminator::Branch { then_backedge: true, .. } |
                Terminator::Branch { else_backedge: true, .. }))
            && std::env::var_os("IBEX_AOT_NO_ARM_METHOD_PIC").is_none()
        {
            let slow = self.buf.new_label();
            let done = self.buf.new_label();
            self.load_gp(6, obj);
            self.load_pic(4, ic);
            Arm64Asm::new(&mut self.buf).cbz_w(6, slow);
            method_hit(&mut Arm64Asm::new(&mut self.buf), slow);
            self.buf.bind(done);
            self.store_gp(dst, 5);
            self.buf.set_section(Section::Far);
            self.buf.bind(slow);
            self.probe_field(obj, atom, ic, miss);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldr_x(5, X_SP, 0);
            a.b(done);
            self.buf.set_section(Section::Hot);
            return;
        }
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !neighbor || u16::from(ic) >= self.hir.num_ics
            || !ENABLED.get_or_init(|| std::env::var_os("IBEX_AOT_NO_ARM_FIELDS").is_none()) {
            self.probe_field(obj, atom, ic, miss);
            Arm64Asm::new(&mut self.buf).ldr_x(X_SCR0, X_SP, 0);
            self.store_gp(dst, X_SCR0);
            return;
        }
        let slow = self.buf.new_label();
        let done = self.buf.new_label();
        self.load_pic(4, ic);
        let reuse = prefix.last().is_some_and(|id| {
            let prev = &self.hir.insts[id.0 as usize];
            !prev.dead && matches!(prev.op, HirOp::GetById { obj: other, ic, .. }
                if other == obj && u16::from(ic) < self.hir.num_ics)
        }) && std::env::var_os("IBEX_AOT_NO_ARM_FIELD_REUSE").is_none();
        if !reuse {
            self.load_gp(2, obj);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.cmp_pointer_tag(2, X_SCR0, VAL_PTAG_OBJECT);
            a.b_cond(ArmCond::Ne, slow);
            a.cbz_w(2, slow);
            a.add_x_uxtw(2, X_CAGE, 2);
        }
        self.own_slot(slow, false, reuse);
        self.buf.bind(done);
        self.store_gp(dst, X_SCR0);

        // An inherited data hit can still finish here. A getter must resume
        // the original read without executing it once in each tier.
        self.buf.set_section(Section::Far);
        self.buf.bind(slow);
        self.probe_field(obj, atom, ic, miss);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_x(X_SCR0, X_SP, 0);
        // A helper clobbers the triple. Shape zero can never pass the
        // next cache check, so neither address nor capacity is consumed.
        a.mov_x(1, X_ZR);
        a.b(done);
        self.buf.set_section(Section::Hot);
    }

    // @ref LLP 0037.000#22 — native functions use a separate ordinary
    // properties object. Its shape identifies the slot, never its value.
    #[cfg(not(feature = "jit"))]
    fn native_method(&mut self, dst: ValId, obj: ValId, atom: u16, ic: u8, miss: Label) {
        let slow = self.buf.new_label();
        let done = self.buf.new_label();
        let owner = self.gp_operand(obj, 2);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_pointer_tag(owner, X_SCR0, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, slow);
        a.cbz_w(owner, slow);
        a.add_x_uxtw(2, X_CAGE, owner);
        a.ldrb_w(1, 2, 0);
        a.cmp_w_imm(1, u32::from(CELL_NATIVE_FN));
        a.b_cond(ArmCond::Ne, slow);
        a.ldr_w(2, 2, NF_OFF_PROPS as u32);
        a.cbz_w(2, slow);
        a.add_x(2, X_CAGE, 2);
        self.load_pic(4, ic);
        self.own_slot_word(slow, false, false);
        const { assert!(SV_TAG_OBJECT == 0) }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.and_w_low_three(1, X_SCR0);
        a.cbnz_w(1, slow);
        a.movk_x(X_SCR0, (VAL_PTAG_OBJECT >> 48) as u16, 48);
        self.buf.bind(done);
        self.store_gp(dst, X_SCR0);

        // Only the pure, noncollecting probe can finish an alternate
        // lookup here. A getter still resumes at the original bytecode.
        self.buf.set_section(Section::Far);
        self.buf.bind(slow);
        self.probe_field(obj, atom, ic, miss);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_x(X_SCR0, X_SP, 0);
        a.b(done);
        self.buf.set_section(Section::Hot);
    }

    // x2 holds the cell address, x4 the live cache for this instruction.
    #[cfg(any(target_os = "macos", not(all(unix, feature = "jit", target_arch = "aarch64"))))]
    pub(super) fn own_slot(&mut self, miss: Label, overflow: bool, reuse: bool) {
        self.own_slot_word(miss, overflow, reuse);
        self.emit_unpack_sv_scr0(None);
    }

    #[cfg(any(target_os = "macos", not(all(unix, feature = "jit", target_arch = "aarch64"))))]
    pub(super) fn own_slot_word(&mut self, miss: Label, overflow: bool, reuse: bool) {
        let mut a = Arm64Asm::new(&mut self.buf);
        if !reuse {
            a.ldr_w(0, 2, 0);
            a.ldrb_w(1, 2, 0);
            a.cmp_w_imm(1, u32::from(CELL_OBJECT));
            a.b_cond(ArmCond::Ne, miss);
            a.ldr_w(1, 2, 4);
            a.lsr_w_imm(0, 0, 16);
        }
        a.ldr_w(3, 4, PIC_OFF_SHAPE_ID as u32);
        a.cbz_w(3, miss);
        a.cmp_w(1, 3);
        a.b_cond(ArmCond::Ne, miss);
        a.ldrb_w(6, 4, PIC_OFF_KIND_EPOCH as u32);
        a.ldr_w(3, 4, PIC_OFF_SLOT as u32);
        a.cmp_w_imm(6, C_PIC_OWN_INLINE);
        if overflow {
            let bounds = a.buf.new_label();
            a.b_cond(ArmCond::Eq, bounds);
            a.cmp_w_imm(6, C_PIC_OWN_OVERFLOW);
            a.b_cond(ArmCond::Ne, miss);
            a.ldr_w(1, 4, PIC_OFF_AUX_U32 as u32);
            a.cmp_w(0, 1);
            a.b_cond(ArmCond::Ne, miss);
            a.ldr_w(2, 2, OBJ_OFF_OVERFLOW as u32);
            a.cbz_w(2, miss);
            a.add_x(2, X_CAGE, 2);
            a.ldr_w(0, 2, SVA_OFF_LEN as u32);
            a.buf.bind(bounds);
        } else {
            a.b_cond(ArmCond::Ne, miss);
        }
        a.cmp_w(3, 0);
        a.b_cond(ArmCond::Cs, miss);
        const { assert!(OBJ_OFF_SLOTS == SVA_OFF_DATA) }
        a.add_x_lsl(3, 2, 3, 2);
        a.ldr_w(X_SCR0, 3, OBJ_OFF_SLOTS as u32);
        a.cmp_w_imm(X_SCR0, SV_EMPTY_BITS);
        a.b_cond(ArmCond::Eq, miss);
    }

    // @ref LLP 0032.001#2.3 — no user code, allocation or coercion in this helper.
    #[cfg(any(
        target_os = "macos",
        not(all(unix, feature = "jit", target_arch = "aarch64"))
    ))]
    pub(super) fn compact_indexed_load(&mut self, dst: ValId, obj: ValId, key: ValId, miss: Label) {
        self.probe_indexed(obj, key, miss);
        self.store_gp(dst, X_SCR0);
    }

    #[cfg(any(
        target_os = "macos",
        not(all(unix, feature = "jit", target_arch = "aarch64"))
    ))]
    fn probe_indexed(&mut self, obj: ValId, key: ValId, miss: Label) {
        self.load_gp(2, obj);
        self.load_gp(3, key);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        a.add_x_imm(4, X_SP, 0);
        self.emit_call_helper(JitHelperId::CompactGetByVal);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_w_imm(0, 1);
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_x(X_SCR0, X_SP, 0);
    }
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn aot_reads_only_consume_completed_probes_and_use_the_original_pcs_on_miss() {
    use crate::{CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot};

    let bc = ibex_compile::compile_source(
        "function read(o,k){ const x=o.x; const y=o[k]; return x*y*bias; } read({x:1},'x');",
        &ibex_compile::CompileOptions { is_script: true, ..Default::default() },
    ).unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    let cfg = CompileConfig {
        target: TargetArch::Aarch64,
        build: BuildConfig { skip_profitability: true, ..Default::default() },
        verify_always: true,
        ..Default::default()
    };
    let (mut hir, lir, code) =
        compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
    let mut reads = 0;
    for inst in hir.insts.iter().filter(|i| !i.dead) {
        match inst.op {
            HirOp::GetById { deopt, .. } | HirOp::GetGlobalById { deopt, .. }
            | HirOp::GetByVal { deopt, .. } => {
                assert_eq!(hir.deopts[deopt as usize].bc_pc, inst.bc_pc);
                reads += 1;
            }
            _ => {}
        }
    }
    assert_eq!(reads, 3);

    // Status 2 denotes a pending getter. Never read scratch on that path.
    let probe = |id: JitHelperId| {
        let mut buf = CodeBuf::new();
        let mut a = Arm64Asm::new(&mut buf);
        a.ldr_x(X_TMP, X_TMP, id as u32 * 8);
        a.blr(X_TMP);
        a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
        a.cmp_w_imm(0, 1);
        buf.hot
    };
    let mut buf = CodeBuf::new();
    Arm64Asm::new(&mut buf).ldr_w(2, X_VM, VM_OFF_GLOBAL_OBJ as u32);
    let global = buf.hot;
    let named = probe(JitHelperId::CompactGetById);
    let indexed = probe(JitHelperId::CompactGetByVal);
    let find = |code: &CompiledCode, sequence: &[u8]| {
        code.bytes[..code.hot_len].windows(sequence.len()).position(|b| b == sequence)
    };
    assert!(find(&code, &global).is_some());
    for sequence in [&named, &indexed] {
        let after = find(&code, sequence).unwrap() + sequence.len();
        let branch = u32::from_le_bytes(code.bytes[after..after + 4].try_into().unwrap());
        assert_eq!(branch & 0xff00_001f, 0x5400_0001); // b.ne
    }

    // The indexed helper has no IC operand. Only the other probes need a PIC.
    hir.num_ics = 0;
    let uncached = emit_aarch64(&hir, &lir, false).unwrap();
    assert!(find(&uncached, &named).is_none());
    assert!(find(&uncached, &global).is_none());
    assert!(find(&uncached, &indexed).is_some());
}
