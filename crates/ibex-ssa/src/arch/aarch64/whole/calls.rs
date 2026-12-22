//! @ref LLP 0037.000.000#4 — validate the resolved target before entry and
//! consume the result only on success. Leave the VM's pending child intact.
use super::*;

impl Lower<'_> {
    pub(super) fn invoke(
        &mut self,
        view: &ModuleView<'_>,
        flow: &Flow<'_>,
        i: usize,
        site: &CallSite,
        child: Option<&link::Link<'_>>,
    ) -> Result<()> {
        let pending = self.checkpoint(flow, i, Phase::Pending)?;
        let returned = self.checkpoint(flow, i, Phase::Returned)?;
        let bad = reject(pending.pc, "call shape");
        if site.args.len() > 8 || pending.call.as_ref().map(|c| &c.site) != Some(site) {
            return Err(bad);
        }
        let miss = self.retry(flow, i)?;
        match (site.target, site.lookup, site.receiver) {
            (Some(target), None, _) => self.load(5, target),
            (None, Some((atom, ic)), Some(obj)) => {
                self.get_id(obj, atom, ic, miss);
                self.a.ldr_x(5, X_SP, RESULT);
            }
            _ => return Err(bad),
        }
        if let Some(this) = site.receiver {
            self.load(6, this);
        } else {
            self.a.mov_imm64(6, VAL_ETAG_UNDEFINED);
        }
        if let Some(child) = child {
            let caller = link::Caller {
                flow,
                index: i,
                pending,
                target: child.flow.body().fn_id,
            };
            return self.direct(view, caller, child, site, miss);
        }
        self.resolved(&pending, &returned, site, miss)
    }

    pub(super) fn resolved(
        &mut self,
        pending: &FrameState,
        returned: &FrameState,
        site: &CallSite,
        miss: Label,
    ) -> Result<()> {
        let bad = reject(pending.pc, "call shape");
        let packed = aot_call::compact_site(
            pending.pc as u32,
            returned.resume as u32,
            site.dst,
            site.args.len(),
        )
        .ok_or(bad)?;
        for (index, &reg) in site.args.iter().enumerate() {
            self.load(9, reg);
            self.a.str_x(9, X_SP, ARGS + index as u32 * 8);
        }
        let success = self.a.buf.new_label();
        if self.mode.dynamic() && site.args.len() <= 3 {
            self.native_or_closure(site.args.len(), success, miss);
        } else {
            aot_call::same_module_closure(&mut self.a, miss);
        }
        self.a.mov_x(0, X_VM);
        self.a.mov_x(1, X_FP);
        self.a.mov_x(2, META);
        self.a.mov_imm64(3, packed);
        self.a.add_x_imm(4, X_SP, RESULT);
        self.a.add_x_imm(7, X_SP, ARGS);
        self.helper(JitHelperId::CompactCallNoleaf);
        // The helper has charged the actual child's entry and published
        // saved_ip, dst and roots. No retry edge is legal after this call.
        self.a.cbnz_w(0, self.done);
        self.reload(returned.function);
        self.a.buf.bind(success);
        self.a.ldr_x(9, X_SP, RESULT);
        self.store(site.dst, 9);
        Ok(())
    }

    pub(super) fn probe_id(&mut self, obj: u8, atom: u16, ic: u8) {
        self.a.mov_x(0, X_VM);
        self.a.mov_x(1, X_CAGE);
        self.load(2, obj);
        self.a.mov_imm64(3, atom.into());
        self.pic(4, ic);
        self.a.add_x_imm(5, X_SP, RESULT);
        self.helper(JitHelperId::CompactGetById);
    }

    pub(super) fn get_id(&mut self, obj: u8, atom: u16, ic: u8, miss: Label) {
        self.probe_id(obj, atom, ic);
        // 2 denotes a getter, not a completed field read.
        self.a.cmp_w_imm(0, 1);
        self.a.b_cond(ArmCond::Ne, miss);
    }

    pub(super) fn pic(&mut self, dst: u32, ic: u8) {
        self.a.ldr_x(dst, META, FM_OFF_ICS as u32);
        self.a
            .add_x_offset(dst, dst, 10, u32::from(ic) * SIZE_PIC4 as u32);
    }

    pub(super) fn branch(
        &mut self,
        flow: &Flow<'_>,
        i: usize,
        target: Label,
        pc: usize,
    ) -> Result<()> {
        let inst = &flow.body().insts[i];
        let backward = pc <= inst.pc;
        // Exit before the branch at the refill boundary, with the full
        // original budget. The interpreter will perform the charge once.
        let take = if backward {
            self.a.buf.new_label()
        } else {
            target
        };
        match inst.op {
            Op::Jmp { .. } | Op::Jmp32 { .. } => self.a.b(take),
            Op::JLess { a, b, .. } | Op::JLessN { a, b, .. } | Op::JLeN { a, b, .. } => {
                let miss = self.retry(flow, i)?;
                self.number(0, a, miss);
                self.number(1, b, miss);
                self.a.fcmp_d(0, 1);
                self.a.b_cond(
                    if matches!(inst.op, Op::JLeN { .. }) {
                        ArmCond::Ls
                    } else {
                        ArmCond::Cc
                    },
                    take,
                );
            }
            Op::JStrictEq { a, b, .. } | Op::JStrictNeq { a, b, .. } => {
                self.strict(a, b);
                if matches!(inst.op, Op::JStrictEq { .. }) {
                    self.a.cbnz_w(0, take);
                } else {
                    self.a.cbz_w(0, take);
                }
            }
            Op::JTrue { cond, .. } | Op::JFalse { cond, .. } => {
                self.a.mov_x(0, X_VM);
                self.load(1, cond);
                self.helper(JitHelperId::SlowToBool);
                if matches!(inst.op, Op::JTrue { .. }) {
                    self.a.cbnz_w(0, take);
                } else {
                    self.a.cbz_w(0, take);
                }
            }
            Op::JNullish { cond, .. } | Op::JNotNullish { cond, .. } if self.mode.regions() => {
                self.nullish(cond, matches!(inst.op, Op::JNullish { .. }), take);
            }
            Op::JTypeOf { src, tag, .. } if self.mode.regions() => {
                self.load(9, src);
                type_test::test(&mut self.a, tag);
                self.a.cbnz_w(9, take);
            }
            Op::JStrictEqI8 { a, imm, .. } | Op::JStrictNeqI8 { a, imm, .. }
                if self.mode.regions() =>
            {
                let equal = matches!(inst.op, Op::JStrictEqI8 { .. });
                // All tagged nonnumbers are unordered with a numeric literal.
                self.a.ldr_d(0, SLOTS, u32::from(a) * 8);
                self.a.mov_imm64(9, f64::from(imm).to_bits());
                self.a.fmov_d_x(1, 9);
                self.a.fcmp_d(0, 1);
                self.a
                    .b_cond(if equal { ArmCond::Eq } else { ArmCond::Ne }, take);
            }
            _ => return Err(reject(inst.pc, "unsupported branch")),
        }
        if backward {
            let miss = self.retry(flow, i)?;
            let skip = self.a.buf.new_label();
            self.a.b(skip);
            self.a.buf.bind(take);
            self.a.ldr_w(9, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            self.a.cmp_w_imm(9, 1);
            self.a.b_cond(ArmCond::Ls, miss);
            self.a.sub_w_imm(9, 9, 1);
            self.a.str_w(9, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
            self.a.b(target);
            self.a.buf.bind(skip);
        }
        Ok(())
    }
}
