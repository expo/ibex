//! @ref LLP 0037.000#97 — one activation with immutable typed descriptors,
//! a compiler-generated predicate and a precise exit at each iteration.
//! The SSA prologue already saved x24. All other temporaries are caller-saved.
use super::*;
use crate::regions::exchange::Plan;
use ibex_bc::decode::DecodedOp;
use ibex_heap::{TypedArrayCell, TypedArrayKind};

// Temporary layout. First six words contain tagged values in recovery
// order. The remaining words are four (base, length) pairs. No safepoint
// occurs while the raw addresses are live.
const SPACE: u32 = 112;
const STACK: u32 = 24;
const TEST: u32 = 32;
const OWNER: u32 = 40;
const VIEWS: u32 = 48;

fn object(a: &mut Arm64Asm<'_>, r: u32, miss: Label) {
    a.and_w_low_three(10, r);
    a.cbnz_w(10, miss);
    a.cbz_w(r, miss);
    a.movk_x(r, (VAL_PTAG_OBJECT >> 48) as u16, 48);
}

impl Arm64Emitter<'_> {
    fn exchange_views(&mut self, p: &Plan, miss: Label) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.sub_x_imm(X_SP, X_SP, SPACE);
        a.ldr_w(9, X_VM, VM_OFF_GC_STRESS as u32);
        a.cbnz_w(9, miss);
        a.ldr_w(9, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.cmp_w_imm(9, C_AOT_MAX_DEPTH);
        a.b_cond(ArmCond::Cs, miss);
        aot_call::check_child_space(&mut a, p.space, miss);
        a.ldr_w(9, X_FP, FP_OFF_ARGC as u32);
        a.cbz_w(9, miss);
        a.ldr_w(9, X_FP, FP_OFF_MOD_ID as u32);
        a.ldr_w(10, X_VM, VM_OFF_CUR_MODULE_ID as u32);
        a.cmp_w(9, 10);
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_x(5, X_FP, FP_OFF_CLOSURE as u32);
        aot_call::check_target(&mut a, self.hir.fn_id, miss);
        a.ldrh_w(10, X_SCR2, 2);
        a.cmp_w_imm(10, u32::from(p.captures) + 2);
        a.b_cond(ArmCond::Cc, miss);
        let offset = CL_OFF_UPVALS as u32 + 4 * u32::from(p.captures);
        a.ldr_w(9, X_SCR2, offset);
        object(&mut a, 9, miss);
        a.str_x(9, X_SP, STACK);
        a.ldr_w(5, X_SCR2, offset + 4);
        object(&mut a, 5, miss);
        aot_call::check_target(&mut a, p.predicate, miss);
        a.str_x(5, X_SP, TEST);
        for id in [p.writer, p.predicate] {
            a.ldr_x(2, X_VM, VM_OFF_FUNCS as u32);
            a.add_x_offset(2, 2, 9, id * SIZE_FUNC_EXEC_META as u32);
            a.ldr_x(9, 2, FM_OFF_CODE as u32);
            a.cbz_x(9, miss);
        }
        a.ldr_x(6, X_FP, FP_OFF_THIS_VAL as u32);
        a.cbz_w(6, miss);
        a.str_x(6, X_SP, OWNER);
        self.load_pic(4, p.method);
        let mut a = Arm64Asm::new(&mut self.buf);
        reads::method_hit(&mut a, miss);
        aot_call::check_target(&mut a, p.writer, miss);
        a.ldr_x(2, X_SP, OWNER);
        a.add_x_uxtw(2, X_CAGE, 2);
        for (i, &ic) in p.views.iter().enumerate() {
            self.load_pic(4, ic);
            self.own_slot_word(miss, false, i != 0);
            let mut a = Arm64Asm::new(&mut self.buf);
            object(&mut a, X_SCR0, miss);
            a.str_x(X_SCR0, X_SP, i as u32 * 8);
        }
        // Even with an identical key, recheck the writer's verified
        // own-data cache against the actual receiver and links array.
        let mut a = Arm64Asm::new(&mut self.buf);
        reads::pic_base(&mut a, 4, X_VM, 9, p.writer);
        a.cbz_x(4, miss);
        a.add_x_offset(4, 4, 9, u32::from(p.writer_view) * SIZE_PIC4 as u32);
        self.own_slot_word(miss, false, true);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(10, X_SP, 8);
        a.cmp_w(X_SCR0, 10);
        a.b_cond(ArmCond::Ne, miss);
        let kinds = [
            TypedArrayKind::Uint32,
            TypedArrayKind::Int32,
            TypedArrayKind::Float64,
            TypedArrayKind::Uint32,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldr_x(X_SCR0, X_SP, i as u32 * 8);
            self.private_writer(miss);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.cmp_w_imm(8, kind as u32);
            a.b_cond(ArmCond::Ne, miss);
            a.mov_imm64(10, if i == 2 { 7 } else { 3 });
            a.tst_w(15, 10);
            a.b_cond(ArmCond::Ne, miss);
            if i == 3 {
                // The push test also needs the actual unshadowed length.
                a.ldr_w(
                    10,
                    X_SCR2,
                    core::mem::offset_of!(TypedArrayCell, props) as u32,
                );
                a.cbnz_w(10, miss);
                a.ldr_w(10, X_SCR2, 0);
                a.mov_imm64(9, u64::from(ibex_heap::FLAG_TA_CUSTOM_PROTO));
                a.tst_w(10, 9);
                a.b_cond(ArmCond::Ne, miss);
                a.ldr_w(10, X_SCR2, 4);
                a.cmp_w(7, 10);
                a.b_cond(ArmCond::Ne, miss);
            }
            a.stp_x(15, 7, X_SP, VIEWS + i as u32 * 16);
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        // Only the read of links moves across the first two row writes.
        // Aliasing coordinates or the stack is harmless in source order.
        for i in 0..2 {
            a.ldr_w(10, X_SP, i * 8);
            a.add_x(10, X_CAGE, 10);
            a.ldr_w(i, 10, TA_OFF_EPT as u32);
        }
        a.cmp_w(0, 1);
        a.b_cond(ArmCond::Eq, miss);
        for i in 0..8 {
            a.ldr_x(i, X_SP, VIEWS + i * 8)
        }
        a.cmp_w(1, 3);
        a.b_cond(ArmCond::Ne, miss);
        a.lsr_w_imm(5, 5, 1);
        a.ldr_x(11, X_FP, FP_OFF_REGS as u32);
        a.ldr_x(11, 11, 0);
        a.fmov_d_x(0, 11);
        a.fcvtzs_w_d(10, 0);
        a.ucvtf_d_w(0, 10);
        a.fmov_x_d(12, 0);
        a.cmp_x(11, 12);
        a.b_cond(ArmCond::Ne, miss);
        a.mov_w(8, X_ZR);
        a.ldr_w(9, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
    }
}

// Compute a neighbor in a fixed-width ring using unsigned arithmetic.
// Both indices are bounded by the view's byte length divided by four.
fn neighbor(a: &mut Arm64Asm<'_>, edge: u32, dst: u32, width: u32, forward: bool) {
    a.mov_imm64(3, u64::from(width));
    a.udiv_w(16, edge, 3);
    a.msub_w(16, 16, 3, edge);
    if forward {
        a.cmp_w_imm(16, width - 1);
        a.sub_w_imm(3, edge, width - 1);
        a.add_w_imm(dst, edge, 1);
    } else {
        a.cmp_w_imm(16, 0);
        a.add_w_imm(3, edge, width - 1);
        a.sub_w_imm(dst, edge, 1);
    }
    a.csel_w(dst, 3, dst, ArmCond::Eq);
}

fn predicate(a: &mut Arm64Asm<'_>, p: &Plan) {
    use DecodedOp::*;
    // d8..d15 are callee-saved. Keep predicate operands in caller-saved
    // registers and emit the original operations in order without FMA.
    let d = |r: u8| u32::from(if r < 8 { r } else { r + 8 });
    for &op in &p.formula {
        match op {
            LoadZero(r) => a.fmov_d_x(d(r), X_ZR),
            Add { dst, a: x, b: y } | AddN { dst, a: x, b: y } => a.fadd_d(d(dst), d(x), d(y)),
            Sub { dst, a: x, b: y } => a.fsub_d(d(dst), d(x), d(y)),
            Mul { dst, a: x, b: y } => a.fmul_d(d(dst), d(x), d(y)),
            Lt { a: x, b: y, .. } => a.fcmp_d(d(x), d(y)),
            Ret(_) => (),
            _ => unreachable!(),
        }
    }
}

fn body(a: &mut Arm64Asm<'_>, p: &Plan, resume: Label) {
    // x0,w1 rows and common limit, x2 links, x4,w5 coordinates,
    // x6,w7 work stack, w8 depth, w9 budget, w10 edge, w11 peer.
    let header = a.buf.new_label();
    let pop = a.buf.new_label();
    let done = a.buf.new_label();
    let rejected = a.buf.new_label();
    a.buf.bind(header);
    // Even the longest hot path cannot consume the refill tick.
    a.cmp_w_imm(9, 5);
    a.b_cond(ArmCond::Ls, resume);
    a.cmp_w(10, 1);
    a.b_cond(ArmCond::Cs, resume);
    a.ldr_w_scaled(11, 2, 10);
    neighbor(a, 10, 12, p.stride, false);
    a.add_w_imm(3, 11, 1);
    a.cbz_w(3, pop);
    a.cmp_w(11, 1);
    a.b_cond(ArmCond::Cs, resume);
    neighbor(a, 11, 13, p.stride, false);
    neighbor(a, 10, 14, p.stride, true);
    for index in [12, 13, 14] {
        a.cmp_w(index, 1);
        a.b_cond(ArmCond::Cs, resume);
    }
    for (index, row, d) in [(12, 15, 0), (10, 16, 2), (14, 17, 4), (13, 24, 6)] {
        a.ldr_w_scaled(row, 0, index);
        a.cmp_w(row, 5);
        a.b_cond(ArmCond::Cs, resume);
        a.add_x_lsl(3, 4, row, 4);
        a.ldp_d(d, d + 1, 3);
    }
    predicate(a, p);
    // FCMP sets C on unordered. Only ordered less-than exchanges rows.
    a.b_cond(ArmCond::Cs, rejected);
    a.ldr_w_scaled(16, 2, 13);
    a.cmp_w(16, 1);
    a.b_cond(ArmCond::Cs, resume);
    // The second call reads links[previous] after the first reverse store.
    a.cmp_w(16, 12);
    a.b_cond(ArmCond::Eq, resume);
    a.ldr_w_scaled(17, 2, 12);
    a.add_w_imm(3, 17, 1);
    a.cmp_w(3, 1);
    a.b_cond(ArmCond::Hi, resume);

    // From the first write until the next header no guard can fail.
    a.str_w_scaled(24, 0, 10);
    a.str_w_scaled(15, 0, 11);
    a.str_w_scaled(16, 2, 10);
    a.str_w_scaled(10, 2, 16);
    a.str_w_scaled(17, 2, 11);
    let skip_reverse = a.buf.new_label();
    a.cbz_w(3, skip_reverse);
    a.str_w_scaled(11, 2, 17);
    a.buf.bind(skip_reverse);
    a.str_w_scaled(13, 2, 12);
    a.str_w_scaled(12, 2, 13);
    let full = a.buf.new_label();
    a.cmp_w(8, 7);
    a.b_cond(ArmCond::Cs, full);
    neighbor(a, 11, 14, p.stride, true);
    a.str_w_scaled(14, 6, 8);
    a.add_w_imm(8, 8, 1);
    a.buf.bind(full);
    a.sub_w_imm(9, 9, 5); // predicate, three bidirectional calls, backedge
    a.b(header);

    a.buf.bind(rejected);
    a.sub_w_imm(9, 9, 1);
    a.buf.bind(pop);
    a.cbz_w(8, done);
    a.sub_w_imm(8, 8, 1);
    a.ldr_w_scaled(10, 6, 8);
    a.sub_w_imm(9, 9, 1);
    a.b(header);

    a.buf.bind(done);
    a.ucvtf_d_w(0, 12);
    a.str_d(0, X_OUT, 0);
    a.str_w(9, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
    a.add_x_imm(X_SP, X_SP, SPACE);
    a.mov_imm64(0, STATUS_OK as u64);
}

impl Arm64Emitter<'_> {
    pub(super) fn exchange(&mut self, p: &Plan) {
        let miss = self.buf.new_label();
        let resume = self.buf.new_label();
        self.exchange_views(p, miss);
        body(&mut Arm64Asm::new(&mut self.buf), p, resume);
        self.emit_epilogue_return_w0();

        self.buf.set_section(Section::Far);
        self.buf.bind(resume);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_x(4, X_FP, FP_OFF_REGS as u32);
        for (r, &slot) in [10, 8].into_iter().zip(&p.live) {
            a.ucvtf_d_w(0, r);
            a.str_d(0, 4, u32::from(slot) * 8);
        }
        for (i, &slot) in p.live[2..].iter().enumerate() {
            a.ldr_x(5, X_SP, i as u32 * 8);
            a.str_x(5, 4, u32::from(slot) * 8);
        }
        a.str_w(9, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.add_x_imm(X_SP, X_SP, SPACE);
        if self.lir.num_root_slots > 0 {
            a.str_x(X_ROOTS, X_VM, VM_OFF_JIT_ROOT_SP as u32);
        }
        a.mov_x(0, X_VM);
        a.mov_x(1, X_FP);
        a.mov_imm64(2, p.header.into());
        a.mov_x(3, X_OUT);
        self.emit_call_helper(JitHelperId::DeoptToInterp);
        self.emit_epilogue_return_w0();

        self.buf.set_section(Section::Hot);
        self.buf.bind(miss);
        Arm64Asm::new(&mut self.buf).add_x_imm(X_SP, X_SP, SPACE);
    }
}
