//! @ref LLP 0037.000#13 — return a two-number literal without a trip through dispatch.
use super::*;

// Both floating-point inputs are live at the allocation. Only their boxing
// instructions may intervene. Never skip a guard, charge or other effect.
fn pair_inputs(
    hir: &HirFunction,
    bi: usize,
    alloc: &HirInst,
    suffix: &[InstId],
) -> Option<[ValId; 2]> {
    let HirOp::AllocObjBuf { deopt, .. } = alloc.op else {
        return None;
    };
    if !matches!(hir.blocks[bi].term, Terminator::Return(v) if v == alloc.val) {
        return None;
    }
    let mut rest = suffix
        .iter()
        .map(|i| &hir.insts[i.0 as usize])
        .filter(|i| !i.dead);
    let mut args = [alloc.val; 2];
    let mut prev = deopt;
    for (slot, arg) in args.iter_mut().enumerate() {
        let boxed = rest.next()?;
        let HirOp::BoxF64(input) = boxed.op else {
            return None;
        };
        let HirOp::StoreObjSlot {
            obj,
            slot: index,
            val,
            deopt: site,
        } = rest.next()?.op
        else {
            return None;
        };
        if obj != alloc.val
            || usize::from(index) != slot
            || val != boxed.val
            || site == prev
            || site == deopt
        {
            return None;
        }
        prev = site;
        *arg = input;
    }
    if rest.next().is_some()
        || hir.insts.iter().any(|i| {
            !i.dead && matches!(i.op, HirOp::ChargeCallFuel { deopt: d, .. } if d == deopt)
        })
    {
        return None;
    }
    Some(args)
}

impl Arm64Emitter<'_> {
    pub(super) fn aot_pair_return(
        &mut self,
        bi: usize,
        alloc: &HirInst,
        suffix: &[InstId],
    ) -> bool {
        let Some(inputs) = pair_inputs(self.hir, bi, alloc, suffix) else {
            return false;
        };
        let HirOp::AllocObjBuf { tid, deopt } = alloc.op else {
            unreachable!()
        };
        let miss = self.alloc_deopt_stub(deopt);
        for (input, packed) in inputs.into_iter().zip([6, 7]) {
            self.load_fp(D_SCR0, input);
            let mut a = Arm64Asm::new(&mut self.buf);
            // Round-trip the signed 29-bit payload. Comparing bits rejects -0
            // as well as fractions, NaNs, infinities and out-of-range values.
            a.fcvtzs_x_d(4, D_SCR0);
            a.lsl_w_imm(packed, 4, 3);
            a.asr_w_imm(4, packed, 3);
            a.scvtf_d_w(D_SCR1, 4);
            a.fmov_x_d(4, D_SCR1);
            a.fmov_x_d(5, D_SCR0);
            a.cmp_x(4, 5);
            a.b_cond(ArmCond::Ne, miss);
            a.add_x_imm(packed, packed, SV_TAG_SMI);
        }
        // Mirror inline_new_object_buf_prefix. Resolve the template from the
        // active module, never from the host which emitted the object file.
        const CAP: u16 = 4;
        const BYTES: u32 = ibex_heap::object_size(CAP) as u32;
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(4, X_VM, VM_OFF_GC_STRESS as u32);
        a.cbnz_w(4, miss);
        a.ldr_x(2, X_VM, VM_OFF_OBJ_TMPLS as u32);
        a.add_x_offset(2, 2, 4, u32::from(tid) * SIZE_OBJ_TMPL as u32);
        a.ldr_w(4, 2, OTMPL_OFF_READY as u32);
        a.cbz_w(4, miss);
        a.ldrh_w(4, 2, OTMPL_OFF_SLOT_COUNT as u32);
        a.cmp_w_imm(4, 2);
        a.b_cond(ArmCond::Ne, miss);
        a.ldrh_w(4, 2, OTMPL_OFF_INLINE_CAP as u32);
        a.cmp_w_imm(4, u32::from(CAP));
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(4, 2, OTMPL_OFF_ALLOC_BYTES as u32);
        a.cmp_w_imm(4, BYTES);
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(3, X_VM, VM_OFF_NURSERY_PTR as u32);
        a.ldr_w(4, X_VM, VM_OFF_NURSERY_END as u32);
        a.add_x_imm(5, 3, BYTES);
        a.cmp_x(5, 4);
        a.b_cond(ArmCond::Hi, miss);

        // No call, collection or exit between here and the return.
        a.add_x_uxtw(X_SCR2, X_CAGE, 3);
        a.mov_imm64(4, u64::from(CELL_OBJECT) | (u64::from(CAP) << 16));
        a.ldr_w(2, 2, OTMPL_OFF_SHAPE_ID as u32);
        a.stp_w(4, 2, X_SCR2, 0);
        a.ldr_w(4, X_VM, VM_OFF_OBJECT_PROTO as u32);
        a.stp_w(X_ZR, 4, X_SCR2, OBJ_OFF_OVERFLOW as u32);
        a.stp_w(6, 7, X_SCR2, OBJ_OFF_SLOTS as u32);
        a.mov_imm64(4, u64::from(SV_EMPTY_BITS));
        a.stp_w(4, 4, X_SCR2, OBJ_OFF_SLOTS as u32 + 8);
        a.str_w(5, X_VM, VM_OFF_NURSERY_PTR as u32);
        a.mov_imm64(4, VAL_PTAG_OBJECT);
        a.orr_x(X_SCR0, 4, 3);
        self.store_gp(alloc.val, X_SCR0);
        true
    }
}

#[cfg(test)]
#[test]
fn only_the_complete_fresh_pair_can_skip_both_stores() {
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    let bc = ibex_compile::compile_source(
        "function point(x,y){ return {x:x-0,y:y-0} } point(1,2);",
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    let (mut hir, _, _) = compile_function_detailed(
        &view,
        1,
        &FeedbackSnapshot::default(),
        CompileConfig {
            target: TargetArch::Aarch64,
            build: BuildConfig {
                skip_profitability: true,
                ..Default::default()
            },
            verify_always: true,
            ..Default::default()
        },
    )
    .unwrap();
    let (bi, at) = hir
        .blocks
        .iter()
        .enumerate()
        .find_map(|(bi, block)| {
            block
                .insts
                .iter()
                .position(|id| matches!(hir.insts[id.0 as usize].op, HirOp::AllocObjBuf { .. }))
                .map(|at| (bi, at))
        })
        .unwrap();
    let ids = hir.blocks[bi].insts.clone();
    let alloc = &hir.insts[ids[at].0 as usize];
    let suffix = &ids[at + 1..];
    let inputs = pair_inputs(&hir, bi, alloc, suffix).unwrap();
    assert_ne!(inputs[0], inputs[1]);
    assert!(pair_inputs(&hir, bi, alloc, &suffix[..3]).is_none());
    let mut extra = suffix.to_vec();
    extra.push(ids[at]);
    assert!(pair_inputs(&hir, bi, alloc, &extra).is_none());
    let accept =
        |h: &HirFunction| pair_inputs(h, bi, &h.insts[ids[at].0 as usize], suffix).is_some();
    let term = hir.blocks[bi].term.clone();
    hir.blocks[bi].term = Terminator::Return(inputs[0]);
    assert!(!accept(&hir));
    hir.blocks[bi].term = term;
    let last = suffix[3].0 as usize;
    let HirOp::StoreObjSlot { ref mut slot, .. } = hir.insts[last].op else {
        panic!()
    };
    *slot = 0;
    assert!(!accept(&hir));
}
