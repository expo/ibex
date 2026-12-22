//! @ref LLP 0037.000#124 — one checked layout per row, kept only while the
//! loop cannot collect, call, mutate the heap or reach a budget refill.
use super::*;
use crate::regions::scan::{Field, Plan, Step};

// w0 index, w1 end, x2 elements, w3 fuel + starting index, x4 descriptors, x5 PICs,
// x6 descriptor, x7 object, x8 header, x9..15 scratch, d0 sum.
// A descriptor is the complete ordinary cell header and up to eight slot
// indices. Exact capacity is part of its key. Collisions only cause rebinds.
const ENTRIES: u32 = 32;
const BYTES: u32 = 16 * ENTRIES;

fn reg(i: usize) -> u32 {
    debug_assert!(i < 23);
    if i < 7 { i as u32 + 1 } else { i as u32 + 9 }
}

// Check the actual array and the initialized length. Holes still have to
// pass an object-tag check in the loop. No descriptor survives an exit.
fn array(a: &mut Arm64Asm<'_>, miss: Label) {
    use ibex_heap::ElementsKind;
    a.cmp_pointer_tag(2, 9, VAL_PTAG_OBJECT);
    a.b_cond(ArmCond::Ne, miss);
    a.cbz_w(2, miss);
    a.add_x_uxtw(2, X_CAGE, 2);
    a.ldr_w(9, 2, 0);
    a.mov_imm64(10, u64::from(0xff | C_FLAG_ARRAY_HAS_INDEX_PROPS));
    a.and_w(10, 9, 10);
    a.cmp_w_imm(10, u32::from(CELL_ARRAY));
    a.b_cond(ArmCond::Ne, miss);
    a.lsr_w_imm(9, 9, 16);
    const { assert!(ElementsKind::PackedValues as u32 == 1 && ElementsKind::HoleyValues as u32 == 2) }
    a.sub_w_imm(9, 9, 1);
    a.cmp_w_imm(9, 1);
    a.b_cond(ArmCond::Hi, miss);
    a.ldr_w(9, 2, 4);
    a.cmp_w(9, 1);
    a.b_cond(ArmCond::Cc, miss);
    a.ldr_w(2, 2, ARR_OFF_STORAGE as u32);
    a.cbz_w(2, miss);
    a.add_x(2, X_CAGE, 2);
    a.ldr_w(9, 2, SVA_OFF_LEN as u32);
    a.cmp_w(9, 1);
    a.b_cond(ArmCond::Cc, miss);
    a.add_x_imm(2, 2, SVA_OFF_DATA as u32);
}

// w9 is the current nonzero ordinary shape. The live cache has to certify
// an own inline data property for this key, and may name a different slot
// for every shape. Nothing learned on a previous image enters the object.
fn bind(a: &mut Arm64Asm<'_>, field: Field, index: u32, miss: Label) {
    let found = a.buf.new_label();
    let checked = a.buf.new_label();
    a.add_x_offset(10, 5, 11, u32::from(field.ic) * SIZE_PIC4 as u32);
    for way in 0..4 {
        if way != 0 {
            a.add_x_imm(10, 10, SIZE_PIC_ENTRY as u32);
        }
        a.ldr_w(11, 10, PIC_OFF_SHAPE_ID as u32);
        a.cmp_w(11, 9);
        a.b_cond(ArmCond::Eq, found);
    }

    // Same two-way lookup as dispatch_mega.h. Symbol keys and stale
    // entries cannot match the exact module, key, shape and slot kind.
    a.ldr_x(10, X_VM, VM_OFF_MEGA_GET as u32);
    a.cbz_x(10, miss);
    a.ldr_w(11, X_VM, VM_OFF_CUR_MODULE_ID as u32);
    a.lsl_w_imm(11, 11, 16);
    a.movk_x(11, field.atom, 0);
    a.mov_imm64(12, 2654435761);
    a.mul_w(12, 9, 12);
    a.mov_imm64(13, 40503);
    a.mul_w(13, 11, 13);
    a.eor_w(12, 12, 13);
    a.mov_imm64(13, 4094);
    a.and_w(12, 12, 13);
    a.mov_imm64(13, SIZE_MEGA_GET_ENTRY as u64);
    a.madd_x(10, 12, 13, 10);
    const { assert!(MG_OFF_MOD_KEY == MG_OFF_SHAPE_ID + 4) }
    let matched = a.buf.new_label();
    for way in 0..2 {
        if way != 0 {
            a.add_x_imm(10, 10, SIZE_MEGA_GET_ENTRY as u32);
        }
        a.ldp_w(12, 13, 10, MG_OFF_SHAPE_ID as u32);
        a.cmp_w(12, 9);
        a.ccmp_w(13, 11, 0, ArmCond::Eq);
        a.b_cond(ArmCond::Eq, matched);
    }
    a.b(miss);
    a.buf.bind(matched);
    a.ldrb_w(12, 10, MG_OFF_KIND_EPOCH as u32);
    a.ldr_w(11, 10, MG_OFF_SLOT as u32);
    a.b(checked);
    a.buf.bind(found);
    a.ldrb_w(12, 10, PIC_OFF_KIND_EPOCH as u32);
    a.ldr_w(11, 10, PIC_OFF_SLOT as u32);
    a.buf.bind(checked);
    a.cmp_w_imm(12, C_PIC_OWN_INLINE);
    a.b_cond(ArmCond::Ne, miss);
    const { assert!(OBJ_OFF_SLOTS.is_multiple_of(4)) }
    let bias = OBJ_OFF_SLOTS as u32 / 4;
    a.cmp_w_imm(11, 256 - bias);
    a.b_cond(ArmCond::Cs, miss);
    a.ldrh_w(12, 7, 2);
    a.cmp_w(11, 12);
    a.b_cond(ArmCond::Cs, miss);
    a.add_w_imm(11, 11, bias);
    a.strb_w(11, 6, 8 + index);
}

fn load(a: &mut Arm64Asm<'_>, field: usize) {
    a.ldrb_w(9, 6, 8 + field as u32);
    a.ldr_w_uxtw_scaled(10, 7, 9);
    a.and_w_low_three(11, 10);
}

fn decode(a: &mut Arm64Asm<'_>, dst: u32, boxed: bool, otherwise: Label) {
    if boxed {
        a.cmp_w_imm(11, SV_TAG_BOXED_DOUBLE);
        a.b_cond(ArmCond::Ne, otherwise);
        a.add_x_imm(10, 10, BD_OFF_VAL as u32 - SV_TAG_BOXED_DOUBLE);
        a.ldr_d_reg(dst, X_CAGE, 10);
    } else {
        a.cmp_w_imm(11, SV_TAG_SMI);
        a.b_cond(ArmCond::Ne, otherwise);
        a.asr_w_imm(10, 10, 3);
        a.scvtf_d_w(dst, 10);
    }
}

// The first number chooses the order of the remaining tag tests in this
// row. Keep both representations legal at every field, even in one shape.
fn expression(a: &mut Arm64Asm<'_>, p: &Plan, miss: Label) {
    let first_double = a.buf.new_label();
    let folded = a.buf.new_label();
    for boxed in [false, true] {
        let mut first = true;
        for (i, step) in p.steps.iter().enumerate() {
            if boxed && first && !matches!(step, Step::Field(_)) {
                continue;
            }
            let out = reg(i);
            match *step {
                Step::Constant(_) => {}
                Step::MaskedIndex(mask) => {
                    if mask == 7 {
                        a.and_w_low_three(10, 0);
                    } else {
                        a.mov_imm64(10, u64::from(mask));
                        a.and_w(10, 0, 10);
                    }
                    a.scvtf_d_w(out, 10);
                }
                Step::Field(key) if first => {
                    first = false;
                    if boxed {
                        a.buf.bind(first_double);
                        decode(a, out, true, miss);
                    } else {
                        load(a, key);
                        decode(a, out, false, first_double);
                    }
                }
                Step::Field(key) => {
                    let alternate = a.buf.new_label();
                    let done = a.buf.new_label();
                    load(a, key);
                    decode(a, out, boxed, alternate);
                    a.buf.set_section(Section::Far);
                    a.buf.bind(alternate);
                    decode(a, out, !boxed, miss);
                    a.b(done);
                    a.buf.set_section(Section::Hot);
                    a.buf.bind(done);
                }
                Step::Binary(op, x, y) => match op {
                    NumBinOp::Add => a.fadd_d(out, reg(x), reg(y)),
                    NumBinOp::Sub => a.fsub_d(out, reg(x), reg(y)),
                    NumBinOp::Mul => a.fmul_d(out, reg(x), reg(y)),
                    NumBinOp::Div => a.fdiv_d(out, reg(x), reg(y)),
                    NumBinOp::Mod => unreachable!(),
                },
            }
        }
        if !boxed {
            a.b(folded);
        }
    }
    a.buf.bind(folded);
    a.fadd_d(0, 0, reg(p.result));
}

impl Arm64Emitter<'_> {
    pub(super) fn scan(&mut self, p: &Plan) {
        self.last_store = None;
        self.load_gp(2, p.rows);
        self.load_fp(0, p.sum);
        self.load_fp(1, p.index);
        self.load_fp(2, p.limit);
        let mut a = Arm64Asm::new(&mut self.buf);
        let ordinary = a.buf.new_label();
        let commit = a.buf.new_label();
        a.ldr_w(9, X_VM, VM_OFF_GC_STRESS as u32);
        a.cbnz_w(9, ordinary);
        a.ldr_w(9, X_FP, FP_OFF_MOD_ID as u32);
        a.ldr_w(10, X_VM, VM_OFF_CUR_MODULE_ID as u32);
        a.cmp_w(9, 10);
        a.b_cond(ArmCond::Ne, ordinary);
        a.cmp_w_const(9, 10, 0x8000);
        a.b_cond(ArmCond::Cs, ordinary);
        reads::pic_base(&mut a, 5, X_VM, 9, self.hir.fn_id);
        a.cbz_x(5, ordinary);

        // Leave at least one iteration and the last fuel tick for ordinary
        // SSA. Every completed row in this prefix takes exactly one backedge.
        a.mov_imm64(9, 1 << 24);
        for (w, d) in [(0, 1), (1, 2)] {
            a.fcvtzs_w_d(w, d);
            a.cmp_w(w, 9);
            a.b_cond(ArmCond::Hi, ordinary);
            a.scvtf_d_w(3, w);
            // Reject negative zero too. An immediate miss must leave the original header intact.
            a.fmov_x_d(10, 3);
            a.fmov_x_d(11, d);
            a.cmp_x(10, 11);
            a.b_cond(ArmCond::Ne, ordinary);
        }
        a.ldr_w(3, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.cmp_w_imm(3, 2);
        a.b_cond(ArmCond::Cc, ordinary);
        a.add_w_imm(9, 0, 1);
        a.cmp_w(1, 9);
        a.b_cond(ArmCond::Ls, ordinary);
        a.sub_w(1, 1, 9);
        a.sub_w_imm(9, 3, 1);
        a.cmp_w(1, 9);
        a.csel_w(1, 1, 9, ArmCond::Cc);
        a.add_w(1, 1, 0);
        array(&mut a, ordinary);

        a.sub_x_imm(X_SP, X_SP, BYTES);
        a.add_x_imm(4, X_SP, 0);
        for i in 0..ENTRIES {
            a.str_x(X_ZR, 4, i * 16);
        }
        for (i, step) in p.steps.iter().enumerate() {
            if let Step::Constant(x) = *step {
                a.float_constant(reg(i), x);
            }
        }
        let head = a.buf.new_label();
        let learn = a.buf.new_label();
        let ready = a.buf.new_label();
        a.mov_imm64(15, u64::from(ENTRIES - 1));
        a.add_w(3, 3, 0);
        a.buf.bind(head);
        const { assert!(SV_TAG_OBJECT == 0 && SV_TAG_MASK == 7) }
        a.ldr_w_uxtw_scaled(7, 2, 0);
        a.and_w_low_three(9, 7);
        a.cbnz_w(9, commit);
        a.cbz_w(7, commit);
        a.add_x(7, X_CAGE, 7);
        a.ldr_x(8, 7, 0);
        a.lsr_x_imm(9, 8, 32);
        a.cbz_w(9, commit);
        a.and_w(10, 9, 15);
        a.add_x_lsl(6, 4, 10, 4);
        a.ldr_x(10, 6, 0);
        a.cmp_x(10, 8);
        a.b_cond(ArmCond::Ne, learn);
        a.buf.set_section(Section::Far);
        a.buf.bind(learn);
        a.ldrb_w(10, 7, 0);
        a.cmp_w_imm(10, u32::from(CELL_OBJECT));
        a.b_cond(ArmCond::Ne, commit);
        for (i, field) in p.fields.iter().enumerate() {
            bind(&mut a, *field, i as u32, commit);
        }
        a.str_x(8, 6, 0);
        a.b(ready);
        a.buf.set_section(Section::Hot);
        a.buf.bind(ready);
        expression(&mut a, p, commit);
        a.add_w_imm(0, 0, 1);
        a.cmp_w(0, 1);
        a.b_cond(ArmCond::Cc, head);
        a.buf.bind(commit);
        a.add_x_imm(X_SP, X_SP, BYTES);
        // The two 32-bit operations cancel modulo 2^32. Progress is
        // bounded by the original grant minus one.
        a.sub_w(3, 3, 0);
        a.str_w(3, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.scvtf_d_w(1, 0);
        self.store_fp(p.sum, 0);
        self.store_fp(p.index, 1);
        self.buf.bind(ordinary);
        self.last_store = None;
    }
}
