//! @ref LLP 0037.000#26 — guard the complete effect range of a typed store method.
use super::*;
use crate::build_inline::profile::Leaf;

impl Arm64Emitter<'_> {
    // Both kinds of method call have evaluated all arguments. The saved
    // receiver and callee must survive even a late bounds or fuel miss.
    pub(super) fn try_store_call(&mut self, dst: ValId, args: &[ValId], returned: Label) {
        let Some(&(_, id, Leaf::Stores(plan))) =
            self.hir.leaf_calls.iter().find(|&&(v, _, _)| v == dst)
        else {
            return;
        };
        let Some(&(_, regs)) = self.hir.type_frames.iter().find(|&&(f, _)| f == id) else {
            return;
        };
        let &[left, right] = args else { return };
        let generic = self.buf.new_label();
        let mut a = Arm64Asm::new(&mut self.buf);
        // The saved callee and receiver are necessary on any fallback.
        a.stp_x(5, 6, X_SP, 0);
        self.check_writer(id, regs, plan.ic, generic, false);
        self.load_gp(0, left);
        self.load_gp(1, right);
        let mut a = Arm64Asm::new(&mut self.buf);
        for r in [0, 1] {
            a.fmov_d_x(D_SCR0, r);
            a.fcvtzs_w_d(3, D_SCR0);
            a.scvtf_d_w(D_SCR0, 3);
            a.fmov_x_d(X_SCR0, D_SCR0);
            a.cmp_x(r, X_SCR0);
            a.b_cond(ArmCond::Ne, generic);
            a.mov_w(r, 3);
        }
        a.cmp_w(0, 7);
        a.b_cond(ArmCond::Cs, generic);
        if let Some(skip) = plan.skip_reverse {
            let ok = a.buf.new_label();
            a.cmp_w(1, 7);
            a.b_cond(ArmCond::Cc, ok);
            a.cmp_w_const(1, 3, i32::from(skip) as u32);
            a.b_cond(ArmCond::Ne, generic);
            a.buf.bind(ok);
        }
        // Both addresses proven before charging. No miss after an effect.
        a.ldr_w(3, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.subs_w_imm(3, 3, 1);
        a.b_cond(ArmCond::Ls, generic);
        a.str_w(3, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.str_w_scaled(1, 15, 0);
        if let Some(skip) = plan.skip_reverse {
            let done = a.buf.new_label();
            a.cmp_w_const(1, 3, i32::from(skip) as u32);
            a.b_cond(ArmCond::Eq, done);
            a.str_w_scaled(0, 15, 1);
            a.buf.bind(done);
        }
        a.mov_imm64(X_SCR2, VAL_ETAG_UNDEFINED);
        self.store_gp(dst, X_SCR2);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.b(returned);
        a.buf.bind(generic);
        a.ldp_x(5, 6, X_SP);
    }
}

impl Arm64Emitter<'_> {
    fn check_writer(&mut self, id: u32, regs: u16, ic: u8, generic: Label, save_owner: bool) {
        let mut a = Arm64Asm::new(&mut self.buf);
        // A forwarding builtin can also reach this point. Check X5 itself.
        check_target(&mut a, id, generic);
        a.ldr_w(X_SCR1, X_VM, VM_OFF_GC_STRESS as u32);
        a.cbnz_w(X_SCR1, generic);
        a.ldr_w(X_SCR1, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.cmp_w_imm(X_SCR1, C_AOT_MAX_DEPTH);
        a.b_cond(ArmCond::Cs, generic);
        check_child_space(&mut a, regs, generic);
        a.cmp_pointer_tag(6, X_SCR0, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, generic);
        a.cbz_w(6, generic);
        a.add_x_uxtw(2, X_CAGE, 6);
        a.ldr_x(4, X_VM, VM_OFF_FUNCS as u32);
        a.add_x_offset(4, 4, 9, id * SIZE_FUNC_EXEC_META as u32);
        a.ldr_x(3, 4, FM_OFF_CODE as u32);
        a.cbz_x(3, generic);
        a.ldr_x(4, 4, FM_OFF_ICS as u32);
        a.cbz_x(4, generic);
        a.add_x_offset(4, 4, 9, u32::from(ic) * SIZE_PIC4 as u32);
        // The read must be an ordinary own data property. The first
        // private write cannot invoke JS or change the receiver's slot.
        self.own_slot(generic, true, false);
        if save_owner {
            Arm64Asm::new(&mut self.buf).fmov_d_x(17, X_SCR0);
        }
        self.private_writer(generic);
        let mut a = Arm64Asm::new(&mut self.buf);
        // X15 base, W7 validated length, W8 view kind.
        a.cmp_w_imm(8, ibex_heap::TypedArrayKind::Int32 as u32);
        a.b_cond(ArmCond::Ne, generic);
        a.mov_imm64(0, 3);
        a.tst_w(15, 0);
        a.b_cond(ArmCond::Ne, generic);
    }
}

// @ref LLP 0037.000#53 — preflight adjacent calls to the same writer.
// Keep the loaded method and backing owner in d16 and d17. A read
// through the backing view can be staged in d18..d23 if it is
// independent of all preceding writes.
struct Batch {
    first: usize,
    end: usize,
    obj: ValId,
    method_ic: u8,
    id: u32,
    regs: u16,
    plan: crate::build_inline::profile::Stores,
    args: Vec<ValId>,
    reads: Vec<(ValId, ValId, ValId)>,
    result: Vec<(ValId, Option<u32>)>,
}

fn batch(h: &HirFunction, ids: &[InstId], first: usize) -> Option<Batch> {
    let head = &h.insts[ids[first].0 as usize];
    let HirOp::CallProp {
        obj,
        atom,
        ic: method_ic,
        ..
    } = head.op
    else {
        return None;
    };
    let &(_, id, Leaf::Stores(plan)) = h.leaf_calls.iter().find(|&&(v, _, _)| v == head.val)?
    else {
        return None;
    };
    let &(_, regs) = h.type_frames.iter().find(|&&(f, _)| f == id)?;
    let mut args = Vec::new();
    let mut reads = Vec::new();
    let mut result = Vec::new();
    for (j, id_inst) in ids[first..].iter().enumerate().take(16) {
        let inst = &h.insts[id_inst.0 as usize];
        if inst.dead {
            continue;
        }
        let local = |v| {
            result
                .iter()
                .find_map(|&(k, r)| if v == k { Some(r) } else { None })
        };
        let params = match &inst.op {
            HirOp::CallProp {
                obj: o,
                atom: a,
                args,
                ..
            } if obj == *o && atom == *a => args,
            HirOp::Call {
                callee,
                this_val,
                args,
                ..
            } if obj == *this_val && local(*callee) == Some(Some(16)) => args,
            HirOp::GetById {
                obj: o, atom: a, ..
            } if obj == *o && atom == *a => {
                result.push((inst.val, Some(16)));
                continue;
            }
            HirOp::GetByVal {
                obj: owner,
                key,
                can_speculate: true,
                ..
            } if reads.len() < 6 && local(*owner).is_none() && local(*key).is_none() => {
                result.push((inst.val, Some(18 + reads.len() as u32)));
                reads.push((inst.val, *owner, *key));
                continue;
            }
            _ => return None,
        };
        if params.len() != 2
            || !h
                .leaf_calls
                .iter()
                .any(|&(v, t, _)| v == inst.val && t == id)
        {
            return None;
        }
        for &v in params {
            if local(v).is_some() && !reads.iter().any(|&(r, _, _)| r == v) {
                return None;
            }
            args.push(v);
        }
        result.push((inst.val, None));
        if args.len() == 6 {
            if reads
                .iter()
                .any(|(v, _, _)| args.iter().filter(|a| *a == v).count() != 1)
            {
                return None;
            }
            return Some(Batch {
                first,
                end: first + j + 1,
                obj,
                method_ic,
                id,
                regs,
                plan,
                args,
                reads,
                result,
            });
        }
    }
    None
}

impl Arm64Emitter<'_> {
    pub(in super::super) fn emit_batches(
        &mut self,
        bi: usize,
        ids: &[InstId],
    ) -> Result<(), String> {
        let plan = if self.hir.leaf_calls.len() >= 3
            && std::env::var_os("IBEX_AOT_NO_ARM_BATCH").is_none()
            && !ids
                .iter()
                .any(|i| matches!(self.hir.insts[i.0 as usize].op, HirOp::AllocObjBuf { .. }))
        {
            (0..ids.len())
                .filter(|&at| !self.hir.insts[ids[at].0 as usize].dead)
                .find_map(|i| batch(self.hir, ids, i))
        } else {
            None
        };
        let Some(b) = plan else {
            return self.emit_range(bi, ids, 0..ids.len());
        };
        self.emit_range(bi, ids, 0..b.first)?;
        let slow = self.buf.new_label();
        let join = self.buf.new_label();
        // A live ordinary data slot and private writes cannot change
        // the method identity, its prototype chain or the backing view.
        self.load_pic(4, b.method_ic);
        self.load_gp(6, b.obj);
        let mut a = Arm64Asm::new(&mut self.buf);
        reads::method_hit(&mut a, slow);
        a.fmov_d_x(16, 5);
        self.check_writer(b.id, b.regs, b.plan.ic, slow, true);
        for (pos, &v) in b.args.iter().enumerate() {
            let r = pos as u32;
            if let Some((n, &(_, view, k))) = b.reads.iter().enumerate().find(|&(_, t)| t.0 == v) {
                self.load_gp(6, view);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.fmov_x_d(X_SCR0, 17);
                a.cmp_x(6, X_SCR0);
                a.b_cond(ArmCond::Ne, slow);
                self.load_gp(r, k);
                let mut a = Arm64Asm::new(&mut self.buf);
                index(&mut a, r, slow);
                a.cmp_w(r, 7);
                a.b_cond(ArmCond::Cs, slow);
                // Both operands of every earlier call are potential
                // destinations. A false conflict (a skipped reverse)
                // only restores the original in-order path.
                for prev in 0..(r & !1) {
                    a.cmp_w(r, prev);
                    a.b_cond(ArmCond::Eq, slow);
                }
                a.ldr_w_scaled(r, 15, r);
                a.scvtf_d_w(18 + n as u32, r);
            } else {
                self.load_gp(r, v);
                index(&mut Arm64Asm::new(&mut self.buf), r, slow);
            }
            let mut a = Arm64Asm::new(&mut self.buf);
            if r.is_multiple_of(2) {
                a.cmp_w(r, 7);
                a.b_cond(ArmCond::Cs, slow);
            } else if let Some(skip) = b.plan.skip_reverse {
                let ok = a.buf.new_label();
                a.cmp_w(r, 7);
                a.b_cond(ArmCond::Cc, ok);
                a.cmp_w_const(r, 6, i32::from(skip) as u32);
                a.b_cond(ArmCond::Ne, slow);
                a.buf.bind(ok);
            }
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(6, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        // Three calls at the same depth. Reserve the last tick for
        // normal refill. No guard, helper or exit follows the debit.
        a.subs_w_imm(6, 6, 3);
        a.b_cond(ArmCond::Ls, slow);
        a.str_w(6, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        for r in [0, 2, 4] {
            a.str_w_scaled(r + 1, 15, r);
            if let Some(skip) = b.plan.skip_reverse {
                let done = a.buf.new_label();
                a.cmp_w_const(r + 1, 6, i32::from(skip) as u32);
                a.b_cond(ArmCond::Eq, done);
                a.str_w_scaled(r, 15, r + 1);
                a.buf.bind(done);
            }
        }
        for &(v, res) in &b.result {
            if let Some(reg) = res {
                self.store_fp(v, reg);
            } else {
                Arm64Asm::new(&mut self.buf).mov_imm64(6, VAL_ETAG_UNDEFINED);
                self.store_gp(v, 6);
            }
        }
        Arm64Asm::new(&mut self.buf).b(join);
        self.buf.bind(slow);
        self.last_store = None;
        self.emit_range(bi, ids, b.first..b.end)?;
        self.buf.bind(join);
        self.last_store = None;
        self.emit_range(bi, ids, b.end..ids.len())
    }
}
fn index(a: &mut Arm64Asm<'_>, r: u32, slow: Label) {
    a.fmov_d_x(D_SCR0, r);
    a.fcvtzs_w_d(6, D_SCR0);
    a.scvtf_d_w(D_SCR0, 6);
    a.fmov_x_d(X_SCR0, D_SCR0);
    a.cmp_x(r, X_SCR0);
    a.b_cond(ArmCond::Ne, slow);
    a.mov_w(r, 6);
}
