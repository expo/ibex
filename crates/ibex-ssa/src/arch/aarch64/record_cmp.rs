//! @ref LLP 0037.000#20 — lower a proved numeric predicate before the SSA frame.
use super::*;
use crate::regions::{Edge, Field, Predicate};

// Only scratch registers. x0..x2 and the guest frame remain intact for
// ordinary SSA entry on any miss. x3 = cage, x4 = active function's PICs.
// x5:6 = slot bases, w7:8 = shapes, w9:10 = capacities, x11:13 = scratch.
pub(super) fn emit(buf: &mut CodeBuf, plan: &Predicate) {
    let steps = &plan.decisions;
    let fallback = buf.new_label();
    let results = [buf.new_label(), buf.new_label()];
    let labels: Vec<_> = steps.iter().map(|_| buf.new_label()).collect();
    let mut a = Arm64Asm::new(buf);
    a.ldr_w(11, 0, VM_OFF_GC_STRESS as u32);
    a.cbnz_w(11, fallback);
    a.ldr_w(11, 1, FP_OFF_ARGC as u32);
    a.cmp_w_imm(11, 2);
    a.b_cond(ArmCond::Cc, fallback);
    a.ldr_x(3, 0, VM_OFF_CAGE_BASE as u32);
    a.ldr_x(12, 1, FP_OFF_REGS as u32);
    for r in 0..2 {
        a.ldr_x(5 + r, 12, r * 8);
        a.cmp_pointer_tag(5 + r, 11, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, fallback);
        a.cbz_w(5 + r, fallback);
        a.add_x_uxtw(5 + r, 3, 5 + r);
        a.ldrb_w(11, 5 + r, 0);
        a.cmp_w_imm(11, u32::from(CELL_OBJECT));
        a.b_cond(ArmCond::Ne, fallback);
        a.ldr_w(7 + r, 5 + r, 4);
        a.cbz_w(7 + r, fallback);
        a.ldrh_w(9 + r, 5 + r, 2);
        a.add_x_imm(5 + r, 5 + r, OBJ_OFF_SLOTS as u32);
    }
    super::reads::pic_base(&mut a, 4, 0, 11, plan.function);
    let label = |edge| match edge {
        Edge::Compare(id) => labels[id],
        Edge::Return(value) => results[value as usize],
    };
    for (i, step) in steps.iter().enumerate() {
        a.buf.bind(labels[i]);
        number(&mut a, step.test.fields[0], u32::from(step.test.fields[0].receiver), D_SCR0, fallback);
        number(&mut a, step.test.fields[1], u32::from(step.test.fields[1].receiver), D_SCR1, fallback);
        a.fcmp_d(D_SCR0, D_SCR1);
        let (yes, no) = super::compare::conditions(step.test.op, true);
        let fallthrough = labels.get(i + 1).copied().unwrap_or(results[0]);
        if label(step.no) == fallthrough {
            a.b_cond(yes, label(step.yes));
        } else {
            a.b_cond(no, label(step.no));
            if label(step.yes) != fallthrough {
                a.b(label(step.yes));
            }
        }
    }
    for (label, value) in results.into_iter().zip([VAL_ETAG_FALSE, VAL_ETAG_TRUE]) {
        a.buf.bind(label);
        a.mov_imm64(11, value);
        a.str_x(11, 2, 0);
        a.mov_imm64(0, STATUS_OK as u64);
        a.ret();
    }
    a.buf.bind(fallback);
}

// @ref LLP 0037.000#25 — the callback leaves its callee in X5 and places
// its only receiver in bank 1 (X6, W8, W10). Predicates use both banks.
pub(super) fn number(a: &mut Arm64Asm<'_>, field: Field, bank: u32, dst: u32, miss: Label) {
    const {
        assert!(SIZE_PIC4 == 4 * SIZE_PIC_ENTRY && SV_TAG_MASK == 7);
    }
    let r = bank;
    a.add_x_offset(11, 4, 12, u32::from(field.ic) * SIZE_PIC4 as u32);
    // Keep the way and slot together. An inherited hit cannot authorize
    // a load through another entry or a remembered slot from training.
    super::reads::find_way(a, 11, 7 + r, 12, miss);
    a.ldrb_w(12, 11, PIC_OFF_KIND_EPOCH as u32);
    a.ldr_w(11, 11, PIC_OFF_SLOT as u32);
    a.cmp_w_imm(12, C_PIC_OWN_INLINE);
    a.b_cond(ArmCond::Ne, miss);
    a.cmp_w(11, 9 + r);
    a.b_cond(ArmCond::Cs, miss);
    a.ldr_w_uxtw_scaled(11, 5 + r, 11);
    let boxed = a.buf.new_label();
    let done = a.buf.new_label();
    a.and_w_low_three(12, 11);
    a.cmp_w_imm(12, SV_TAG_BOXED_DOUBLE);
    a.b_cond(ArmCond::Eq, boxed);
    a.cmp_w_imm(12, SV_TAG_SMI);
    a.b_cond(ArmCond::Ne, miss);
    a.asr_w_imm(11, 11, 3);
    a.scvtf_d_w(dst, 11);
    a.buf.set_section(Section::Far);
    a.buf.bind(boxed);
    a.eor_w(11, 11, 12);
    a.add_x(11, 3, 11);
    a.ldr_d(dst, 11, BD_OFF_VAL as u32);
    a.b(done);
    a.buf.set_section(Section::Hot);
    a.buf.bind(done);
}
