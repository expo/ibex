//! @ref LLP 0037.017#2 — share the checked write and keep recovery at each store.
use super::*;

// @ref LLP 0037.017#1 — count reads together with runs of writes to one SSA
// receiver. This predicts how often the guards pay off. Actual helpers
// always invalidate the slots, whatever the prediction says.
pub(super) fn profitable(hir: &HirFunction, looping: bool) -> bool {
    let mut reads = 0;
    let mut repeated = false;
    let mut vector = false;
    let mut wide = false;
    let mut calls = 0;
    let mut inlined = false;
    if !hir
        .insts
        .iter()
        .any(|i| !i.dead && matches!(i.op, HirOp::PutByVal { .. }))
    {
        return false;
    }
    for block in &hir.blocks {
        let mut owner = None;
        let mut writes = 0;
        let mut loads = 0;
        let mut first_loads = 0;
        for id in &block.insts {
            let i = &hir.insts[id.0 as usize];
            if i.dead {
                continue;
            }
            match i.op {
                HirOp::GetByVal {
                    can_speculate: true,
                    ..
                } => {
                    reads += 1;
                    loads += 1;
                }
                HirOp::PutByVal { obj, deopt, .. }
                    if hir.deopts[deopt as usize].bc_pc == i.bc_pc =>
                {
                    if owner != Some(obj) {
                        owner = Some(obj);
                        writes = 0;
                    }
                    writes += 1;
                    // @ref LLP 0037.000#37 — two outputs can pay for both
                    // probes when the first store separates substantial
                    // read sequences. Count only work up to the second store.
                    if writes == 1 {
                        first_loads = loads;
                    } else if writes == 2 {
                        vector |= two_outputs(first_loads, loads);
                    }
                    wide |= writes >= 8;
                }
                // Modulo is pure but lowers to a call. A named read can
                // miss, so do not count accesses on opposite sides together.
                HirOp::F64Bin {
                    op: NumBinOp::Mod, ..
                } => {
                    writes = 0;
                    loads = 0;
                }
                _ if i.op.effect().is_pure_for_gvn() => continue,
                _ => {
                    inlined |= matches!(i.op, HirOp::ChargeCallFuel { .. });
                    if matches!(
                        i.op,
                        HirOp::Construct { .. }
                            | HirOp::Call { .. }
                            | HirOp::CallProp { .. }
                            | HirOp::CallBuiltinOp { .. }
                    ) {
                        calls += 1;
                    }
                    writes = 0;
                    loads = 0;
                }
            }
            repeated |= writes >= 2 && loads > 0;
            vector |= writes >= 3 && loads >= 3;
        }
    }
    // A loop can amortize a pair. Eight stores can pay for the checks
    // in saved fallback code alone. Reconsider the remaining unrolled
    // kernels only when the function contains a potential vector run.
    (looping && repeated && reads >= 2 && (calls == 0 || reads >= 4))
        || (wide && reads >= 4)
        || (vector && (calls == 0 || (!looping && !inlined && independent_runs(hir) > calls)))
}

fn two_outputs(first: usize, total: usize) -> bool {
    total >= 8 && first >= 2 && total - first >= 2
}

// @ref LLP 0037.000#38 — only reconsider short kernels vetoed by calls.
// Budget one complete run for each guest call and one for the shared
// probes. Inlined stores can share a recovery PC and are excluded.
// Even a GVN-pure operation such as typeof can clear every owner.
fn independent_runs(hir: &HirFunction) -> usize {
    let mut runs = 0;
    for block in &hir.blocks {
        let mut owner = None;
        let mut writes = 0;
        let mut loads = 0;
        let mut previous = 0;
        let mut counted = false;
        for id in &block.insts {
            let i = &hir.insts[id.0 as usize];
            if i.dead {
                continue;
            }
            match i.op {
                HirOp::GetByVal {
                    can_speculate: true,
                    ..
                } => loads += 1,
                HirOp::PutByVal { obj, deopt, .. }
                    if hir.deopts[deopt as usize].bc_pc == i.bc_pc =>
                {
                    if owner != Some(obj) {
                        // Reads since the last store feed the new run.
                        loads -= previous;
                        owner = Some(obj);
                        writes = 0;
                        counted = false;
                    }
                    writes += 1;
                    if !counted
                        && ((writes == 2 && two_outputs(previous, loads))
                            || (writes >= 3 && loads >= 3))
                    {
                        runs += 1;
                        counted = true;
                    }
                    previous = loads;
                }
                _ if register_only(&i.op) || matches!(i.op, HirOp::F64Neg(_)) => {}
                _ => {
                    owner = None;
                    loads = 0;
                    previous = 0;
                }
            }
        }
    }
    runs
}

impl Arm64Emitter<'_> {
    pub(in super::super::super) fn checked_write(&mut self) {
        let entry = if let Some(entry) = self.views.write_entry {
            entry
        } else {
            let entry = self.buf.new_label();
            self.views.write_entry = Some(entry);
            let section = self.buf.active;
            self.buf.set_section(Section::Far);
            self.buf.bind(entry);
            let slow = self.buf.new_label();
            self.write_element(slow);
            self.buf.bind(slow);
            let miss = self.buf.new_label();
            self.guard_store_receiver(miss);
            // Preserve the return to this store across the helper. Keep
            // the original frame pointer for descriptor invalidation.
            Arm64Asm::new(&mut self.buf).stp_x_pre(X_FP_REG, X_LR, X_SP, -16);
            self.compact_store();
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ldp_x_post(X_FP_REG, X_LR, X_SP, 16);
            a.ret();
            a.buf.bind(miss);
            a.mov_w(0, X_ZR);
            a.ret();
            self.buf.set_section(section);
            entry
        };
        let offset = self.frame_bytes - self.views.bytes() + self.views.owners.len() as u32 * SIZE;
        let mut a = Arm64Asm::new(&mut self.buf);
        a.add_x_imm(SLOT, X_SP, offset);
        a.bl(entry);
    }

    // x2..x4 are the helper operands. Keep them intact until the last
    // possible miss. No guard may fail after the first observable write.
    fn write_element(&mut self, slow: Label) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(X_SCR1, VAL_FIRST_TAG_BITS);
        for operand in [3, 4] {
            a.cmp_x(operand, X_SCR1);
            a.b_cond(ArmCond::Cs, slow);
        }
        a.mov_x(X_SCR0, OWNER);
        self.checked_owner(slow, Access::Write);
        Arm64Asm::new(&mut self.buf).fmov_d_x(D_SCR0, 3);
        self.check_index(slow);
        let mut a = Arm64Asm::new(&mut self.buf);

        let narrow = a.buf.new_label();
        let bytes = a.buf.new_label();
        let ok = a.buf.new_label();
        a.fmov_d_x(D_SCR0, 4);
        a.cmp_w_imm(KIND, FLOAT);
        a.b_cond(ArmCond::Ne, narrow);
        a.and_w_low_three(X_SCR0, BASE);
        a.cbnz_w(X_SCR0, slow);
        a.add_x_lsl(X_SCR2, BASE, X_SCR3, 3);
        a.str_d(D_SCR0, X_SCR2, 0);
        a.b(ok);
        a.buf.bind(narrow);
        if self.views.float32 {
            let integers = a.buf.new_label();
            a.cmp_w_imm(KIND, SINGLE);
            a.b_cond(ArmCond::Ne, integers);
            a.mov_imm64(X_SCR1, 3);
            a.tst_w(BASE, X_SCR1);
            a.b_cond(ArmCond::Ne, slow);
            // @ref LLP 0037.000#37 — leave NaNs and the overflow
            // midpoint to f64_to_f32_safe in the original helper.
            a.fabs_d(D_SCR1, D_SCR0);
            a.fmov_x_d(X_SCR1, D_SCR1);
            a.mov_imm64(X_TMP, f64::from(f32::MAX).to_bits());
            a.cmp_x(X_SCR1, X_TMP);
            a.b_cond(ArmCond::Hi, slow);
            a.fcvt_s_d(D_SCR0, D_SCR0);
            a.str_s_scaled(D_SCR0, BASE, X_SCR3);
            a.b(ok);
            a.buf.bind(integers);
        }
        // FCVTZS saturates. Take low bits only after an exact truncation
        // inside the signed range. NaN and infinity use the old helper.
        a.fabs_d(D_SCR1, D_SCR0);
        a.fmov_x_d(X_SCR1, D_SCR1);
        a.mov_imm64(X_TMP, ((1u64 << 63) as f64).to_bits());
        a.cmp_x(X_SCR1, X_TMP);
        a.b_cond(ArmCond::Cs, slow);
        a.fcvtzs_x_d(X_SCR0, D_SCR0);
        a.cbz_w(KIND, bytes);
        a.mov_imm64(X_SCR1, 3);
        a.tst_w(BASE, X_SCR1);
        a.b_cond(ArmCond::Ne, slow);
        a.str_w_scaled(X_SCR0, BASE, X_SCR3);
        a.b(ok);
        a.buf.bind(bytes);
        a.add_x_uxtw(X_SCR2, BASE, X_SCR3);
        a.strb_w(X_SCR0, X_SCR2, 0);
        a.buf.bind(ok);
        a.mov_imm64(0, 1);
        a.ret();
    }
}

#[cfg(test)]
mod tests;
