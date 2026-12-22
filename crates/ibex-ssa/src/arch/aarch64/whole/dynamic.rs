//! @ref LLP 0037.000.000#4 — an accessor call owns the same post-read
//! continuation as a direct property result. Resolve the getter once.
use super::*;

impl Lower<'_> {
    pub(super) fn getter(&mut self, flow: &Flow<'_>, i: usize, miss: Label) -> Result<()> {
        let pending = self.checkpoint(flow, i, Phase::Pending)?;
        let returned = self.checkpoint(flow, i, Phase::Returned)?;
        let bad = reject(pending.pc, "accessor continuation");
        let call = pending.call.as_ref().filter(|c| c.getter).ok_or(bad)?;
        let receiver = call.site.receiver.ok_or(bad)?;
        self.load(6, receiver);
        self.resolved(&pending, &returned, &call.site, miss)
    }

    // x5 target, x6 receiver, ordered arguments already copied. The VM's
    // noncollecting builtin probe either completes the operation or declines
    // it before any effect. External and host calls need their live closure.
    pub(super) fn native_or_closure(&mut self, argc: usize, success: Label, miss: Label) {
        use ibex_vm::builtin_ids::BuiltinId;
        let a = &mut self.a;
        a.cmp_pointer_tag(5, 9, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, miss);
        a.cbz_w(5, miss);
        a.add_x_uxtw(11, X_CAGE, 5);
        a.ldrb_w(10, 11, 0);
        let closure = a.buf.new_label();
        a.cmp_w_imm(10, CELL_CLOSURE.into());
        a.b_cond(ArmCond::Eq, closure);
        a.cmp_w_imm(10, CELL_NATIVE_FN.into());
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(2, 11, 4);
        for id in [
            BuiltinId::InvokeExternalNative,
            BuiltinId::InvokeHostCap,
            BuiltinId::BoundCallback,
        ] {
            a.cmp_w_imm(2, id as u32);
            a.b_cond(ArmCond::Eq, miss);
        }
        a.mov_x(0, X_VM);
        a.mov_x(1, X_CAGE);
        a.mov_x(3, 6);
        a.add_x_imm(4, X_SP, ARGS);
        a.mov_imm64(5, argc as u64);
        a.add_x_imm(6, X_SP, RESULT);
        self.helper(JitHelperId::TryCallNativeFast);
        let a = &mut self.a;
        a.cbnz_w(0, success);
        a.b(miss);
        a.buf.bind(closure);
        a.ldr_w(10, 11, CL_OFF_MOD_ID as u32);
        a.ldr_w(9, X_VM, VM_OFF_CUR_MODULE_ID as u32);
        a.cmp_w(9, 10);
        a.b_cond(ArmCond::Ne, miss);
    }
}

impl Lower<'_> {
    // @ref LLP 0007.015#21-full-pic-stale-epoch-refresh--unified-2-way-mega_get-slowrs-pic_cachers-dispatchc-dispatch_objincc-emit_icrs-emitrs — length uses the VM's reserved property key.
    // Only read proven own inline data or call a live cached getter.
    pub(super) fn length(&mut self, flow: &Flow<'_>, i: usize, obj: u8, dst: u8) -> Result<()> {
        use core::mem::offset_of;
        use ibex_vm::abi::{MegaGetEntry, PIC_OWN_GETTER, PIC_PROTO_GETTER, VmState};
        let miss = self.retry(flow, i)?;
        self.load(9, obj);
        let a = &mut self.a;
        let string = a.buf.new_label();
        let direct = a.buf.new_label();
        let cached = a.buf.new_label();
        let data = a.buf.new_label();
        let done = a.buf.new_label();
        a.cmp_pointer_tag(9, 10, VAL_PTAG_STRING);
        a.b_cond(ArmCond::Eq, string);
        a.cmp_pointer_tag(9, 10, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, miss);
        a.cbz_w(9, miss);
        a.add_x_uxtw(11, X_CAGE, 9);
        a.ldrb_w(10, 11, 0);
        a.cmp_w_imm(10, CELL_ARRAY.into());
        a.b_cond(ArmCond::Eq, direct);
        a.cmp_w_imm(10, CELL_OBJECT.into());
        a.b_cond(ArmCond::Eq, cached);
        a.b(miss);
        a.buf.bind(string);
        a.add_x_uxtw(11, X_CAGE, 9);
        a.buf.bind(direct);
        a.ldr_w(9, 11, 4);
        a.ucvtf_d_w(0, 9);
        a.str_d(0, SLOTS, u32::from(dst) * 8);
        a.b(done);

        a.buf.bind(cached);
        a.ldr_w(9, 11, 4);
        a.cbz_w(9, miss);
        // x11 object, w9 shape, w12 slot. A matching shape can occur on
        // another inline capacity. Always check the live capacity too.
        for way in 0..4 {
            let next = a.buf.new_label();
            a.ldr_w(
                10,
                X_VM,
                offset_of!(VmState, obj_len_shapes) as u32 + 4 * way,
            );
            a.cmp_w(9, 10);
            a.b_cond(ArmCond::Ne, next);
            a.ldr_w(
                12,
                X_VM,
                offset_of!(VmState, obj_len_slots) as u32 + 4 * way,
            );
            a.b(data);
            a.buf.bind(next);
        }

        // Use the same two ways as mega_get_entry. Check both key words.
        a.mov_imm64(10, 2654435761);
        a.mul_w(10, 9, 10);
        a.mov_imm64(12, u64::from(0u32.wrapping_sub(40503)));
        a.eor_w(10, 10, 12);
        a.mov_imm64(12, 4094);
        a.and_w(10, 10, 12);
        a.ldr_x(13, X_VM, VM_OFF_MEGA_GET as u32);
        a.cbz_x(13, miss);
        a.mov_imm64(12, SIZE_MEGA_GET_ENTRY as u64);
        a.madd_x(13, 10, 12, 13);
        a.mov_imm64(10, 0xffff_ffff_0000_0000);
        a.orr_x(9, 9, 10);
        const {
            assert!(offset_of!(MegaGetEntry, shape_id) == 0);
            assert!(offset_of!(MegaGetEntry, mod_key) == 4);
        }
        let found = a.buf.new_label();
        a.ldr_x(10, 13, 0);
        a.cmp_x(9, 10);
        a.b_cond(ArmCond::Eq, found);
        a.add_x_imm(13, 13, SIZE_MEGA_GET_ENTRY as u32);
        a.ldr_x(10, 13, 0);
        a.cmp_x(9, 10);
        a.b_cond(ArmCond::Ne, miss);
        a.buf.bind(found);
        let holder = a.buf.new_label();
        a.ldr_w(12, 13, offset_of!(MegaGetEntry, slot) as u32);
        a.ldrb_w(9, 13, offset_of!(MegaGetEntry, kind_epoch) as u32);
        a.cmp_w_imm(9, C_PIC_OWN_INLINE);
        a.b_cond(ArmCond::Eq, data);
        a.cmp_w_imm(9, PIC_OWN_GETTER);
        a.b_cond(ArmCond::Eq, holder);
        a.ldr_w(9, 13, offset_of!(MegaGetEntry, kind_epoch) as u32);
        a.ldr_w(10, X_VM, VM_OFF_PROTO_EPOCH as u32);
        a.eor_w_lsl(9, 9, 10, 8);
        a.cmp_w_imm(9, PIC_PROTO_GETTER);
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(11, 13, offset_of!(MegaGetEntry, aux_u32) as u32);
        a.cbz_w(11, miss);
        a.add_x_uxtw(11, X_CAGE, 11);
        a.buf.bind(holder);
        inline_slot(a, miss);
        a.and_w_low_three(10, 9);
        a.cmp_w_imm(10, SV_TAG_CELL);
        a.b_cond(ArmCond::Ne, miss);
        a.eor_w(9, 9, 10);
        a.cbz_w(9, miss);
        a.add_x_uxtw(9, X_CAGE, 9);
        a.ldr_w(5, 9, 16);
        a.and_w_low_three(10, 5);
        a.cbnz_w(10, miss);
        a.movk_x(5, (VAL_PTAG_OBJECT >> 48) as u16, 48);
        self.getter(flow, i, miss)?;
        self.a.b(done);
        self.a.buf.bind(data);
        inline_slot(&mut self.a, miss);
        self.a.unpack_sv(Some(miss));
        self.store(dst, 9);
        self.a.buf.bind(done);
        Ok(())
    }
}

fn inline_slot(a: &mut Arm64Asm<'_>, miss: Label) {
    a.ldrh_w(9, 11, 2);
    a.cmp_w(12, 9);
    a.b_cond(ArmCond::Cs, miss);
    a.add_x_lsl(11, 11, 12, 2);
    a.ldr_w(9, 11, OBJ_OFF_SLOTS as u32);
}
