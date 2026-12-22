//! @ref LLP 0037.000#25 — the inline computation consumes live operands.
//! Only unchanged, own numeric fields can feed more than one iteration.
use super::*;
use crate::build_inline::profile::Fields;

#[derive(Debug)]
struct Reduction {
    sum: ValId,
    index: ValId,
    boxed: ValId,
    limit: ValId,
}

impl HirFunction {
    /// @ref LLP 0037.000#29 — reenter on the original Call2. Read the
    /// limit register from bytecode, since SSA may have forwarded its value.
    pub fn profiled_field_resume(
        &self,
        view: &ibex_bc::ModuleView<'_>,
        lir: &LirFunction,
    ) -> Option<(ibex_vm::abi::AotEditRow, u32)> {
        use crate::build_inline::profile::Leaf;
        use ibex_bc::decode::{DecodedOp, decode_inst};
        use ibex_vm::abi::AotEditRow;
        if self.leaf_calls.is_empty()
            || std::env::var("IBEX_AOT_ARM_FIELD_CALLS").as_deref() != Ok("resume")
        {
            return None;
        }
        let code = view.function_code(&view.function_meta(self.fn_id)?)?;
        self.leaf_calls.iter().find_map(|&(v, target, op)| {
            let Leaf::Fields(fields) = op else {
                return None;
            };
            let (second, _) = fields.second?;
            let call = self.inst(v);
            if call.dead {
                return None;
            }
            let HirOp::Call { post_pc, .. } = call.op else {
                return None;
            };
            Reduction::plan(self, lir, v)?;
            let add = decode_inst(code, post_pc as usize).ok()?;
            let edge = decode_inst(code, add.pc + add.len).ok()?;
            let DecodedOp::Add { dst: sum, .. } = add.op else {
                return None;
            };
            let DecodedOp::IncAndJLessN { rb: limit, .. } = edge.op else {
                return None;
            };
            let plan = AotEditRow::field_run(
                self.fn_id,
                call.bc_pc,
                target,
                sum,
                limit,
                fields.first.ic,
                second.ic,
            );
            plan.valid_field_run(view).then_some((plan, target))
        })
    }

    /// @ref LLP 0037.000#25 — expose the final guarded site in the AOT report.
    pub fn profiled_leaf_regions(&self, lir: &LirFunction) -> Vec<(u32, &'static str)> {
        self.leaf_calls
            .iter()
            .filter_map(|&(v, _, op)| {
                use crate::build_inline::profile::Leaf;
                let inst = self.inst(v);
                if inst.dead || !matches!(inst.op, HirOp::Call { .. } | HirOp::CallProp { .. }) {
                    return None;
                }
                let kind = match op {
                    Leaf::Fields(_) if Reduction::select(self, lir, v).is_some() => {
                        "profiled_field_run"
                    }
                    Leaf::Fields(_) => "profiled_field_call",
                    Leaf::Stores(s) if s.inferred => "checked_store_call",
                    Leaf::Stores(_) => "profiled_store_call",
                    Leaf::Arithmetic(_) => return None,
                };
                Some((inst.bc_pc, kind))
            })
            .chain(lir.exchange.iter().map(|p| (p.header, "typed_edge_exchange")))
            .chain(self.blocks.iter().enumerate().filter_map(|(bi, b)| {
                crate::regions::scan::select(self, lir, bi).map(|_| (b.bc_pc, "record_scan"))
            }))
            .collect()
    }
}

impl Reduction {
    fn select(h: &HirFunction, l: &LirFunction, dst: ValId) -> Option<Self> {
        if !matches!(
            std::env::var("IBEX_AOT_ARM_FIELD_CALLS").as_deref(),
            Ok("run" | "resume")
        ) {
            return None;
        }
        Self::plan(h, l, dst)
    }

    // Match final SSA, including the actual backedge arguments. At the call
    // only the box has executed. Restarting this block must not replay effects.
    fn plan(h: &HirFunction, l: &LirFunction, dst: ValId) -> Option<Self> {
        let b = h
            .blocks
            .iter()
            .find(|b| b.insts.iter().any(|id| h.insts[id.0 as usize].val == dst))?;
        let Terminator::Branch {
            cond,
            then_bb,
            then_args,
            then_backedge: true,
            else_backedge: false,
            ..
        } = &b.term
        else {
            return None;
        };
        if *then_bb != b.id || b.params.len() != then_args.len() {
            return None;
        }
        let mut ops = b
            .insts
            .iter()
            .map(|id| &h.insts[id.0 as usize])
            .filter(|i| !i.dead);
        let boxed = ops.next()?;
        let call = ops.next()?;
        let add = ops.next()?;
        let inc = ops.next()?;
        let cmp = ops.next()?;
        let HirOp::BoxF64(index) = boxed.op else {
            return None;
        };
        let HirOp::Call {
            callee, ref args, ..
        } = call.op
        else {
            return None;
        };
        let HirOp::TaggedAdd {
            a: sum, b: result, ..
        } = add.op
        else {
            return None;
        };
        let HirOp::F64Bin {
            op: NumBinOp::Add,
            a: prev,
            b: step,
        } = inc.op
        else {
            return None;
        };
        let HirOp::F64Cmp {
            op: CmpOp::Lt,
            a: next,
            b: limit,
        } = cmp.op
        else {
            return None;
        };
        if ops.next().is_some()
            || call.val != dst
            || result != dst
            || args.len() != 2
            || args[1] != boxed.val
            || prev != index
            || next != inc.val
            || cmp.val != *cond
            || !matches!(h.inst(step).op,HirOp::ConstF64(n) if n==1.0f64.to_bits())
            || !b.params.contains(&index)
            || !b.params.contains(&sum)
            || ![args[0], callee, limit]
                .iter()
                .all(|v| *v != index && *v != sum && l.block_live_in[b.id.0 as usize].contains(v))
            || !matches!(l.val_loc[limit.0 as usize], Loc::FpReg(_) | Loc::FpStack(_))
        {
            return None;
        }
        for (&param, &arg) in b.params.iter().zip(then_args) {
            let loc = l.val_loc[param.0 as usize];
            if param == sum {
                if arg != add.val || !matches!(loc, Loc::RootSlot(_) | Loc::GpReg(_)) {
                    return None;
                }
            } else if param == index {
                if arg != inc.val || !matches!(loc, Loc::FpReg(_) | Loc::FpStack(_)) {
                    return None;
                }
            } else if loc != Loc::None && param != arg {
                return None;
            }
        }
        Some(Self {
            sum,
            index,
            boxed: boxed.val,
            limit,
        })
    }
}

fn arithmetic(a: &mut Arm64Asm<'_>, op: NumBinOp, out: u32, lhs: u32, rhs: u32) {
    match op {
        NumBinOp::Add => a.fadd_d(out, lhs, rhs),
        NumBinOp::Sub => a.fsub_d(out, lhs, rhs),
        NumBinOp::Mul => a.fmul_d(out, lhs, rhs),
        NumBinOp::Div => a.fdiv_d(out, lhs, rhs),
        NumBinOp::Mod => unreachable!("unverified numeric callback"),
    }
}

fn tagged(a: &mut Arm64Asm<'_>, d: u32) {
    let done = a.buf.new_label();
    a.fmov_x_d(X_SCR2, d);
    a.fcmp_d(d, d);
    a.b_cond(ArmCond::Vc, done);
    a.mov_imm64(X_SCR2, VAL_CANONICAL_NAN);
    a.buf.bind(done);
}

impl Arm64Emitter<'_> {
    // The common entry already checked closure, module, ID, depth and guest
    // stack. X5 and the current call operands must be valid on every miss.
    pub(super) fn field_call(
        &mut self,
        dst: ValId,
        id: u32,
        args: [ValId; 2],
        fields: Fields,
        miss: Label,
        returned: Label,
    ) {
        let run = Reduction::select(self.hir, self.lir, dst);
        self.load_gp(6, args[0]);
        self.load_gp(2, args[1]);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.ldr_w(9, X_VM, VM_OFF_GC_STRESS as u32);
        a.cbnz_w(9, miss);
        a.mov_imm64(9, VAL_FIRST_TAG_BITS);
        a.cmp_x(2, 9);
        a.b_cond(ArmCond::Cs, miss);
        a.fmov_d_x(2, 2);
        a.ldr_x(4, X_VM, VM_OFF_FUNCS as u32);
        a.add_x_offset(4, 4, 9, id * SIZE_FUNC_EXEC_META as u32);
        for off in [FM_OFF_CODE, FM_OFF_AOT_FN] {
            a.ldr_x(9, 4, off as u32);
            a.cbz_x(9, miss);
        }
        a.ldr_x(4, 4, FM_OFF_ICS as u32);
        a.cbz_x(4, miss);
        a.mov_x(3, X_CAGE);
        a.cmp_pointer_tag(6, 9, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, miss);
        a.cbz_w(6, miss);
        a.add_x_uxtw(6, 3, 6);
        a.ldrb_w(9, 6, 0);
        a.cmp_w_imm(9, u32::from(CELL_OBJECT));
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(8, 6, 4);
        a.cbz_w(8, miss);
        a.ldrh_w(10, 6, 2);
        a.add_x_imm(6, 6, OBJ_OFF_SLOTS as u32);
        record_cmp::number(&mut a, fields.first, 1, 0, miss);
        if let Some((field, op)) = fields.second {
            record_cmp::number(&mut a, field, 1, 1, miss);
            arithmetic(&mut a, op, 0, 0, 1);
        }
        a.ldr_w(7, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        if let Some(run) = run {
            // @ref LLP 0037.000#34 — the scalar proof still holds if only
            // the reduction fails, and for the call following a taken run.
            let single = a.buf.new_label();
            self.reduce_fields(run, fields.finish, single);
            self.buf.bind(single);
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.subs_w_imm(7, 7, 1);
        a.b_cond(ArmCond::Ls, miss);
        a.str_w(7, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        arithmetic(&mut a, fields.finish, 0, 0, 2);
        tagged(&mut a, 0);
        self.store_gp(dst, X_SCR2);
        Arm64Asm::new(&mut self.buf).b(returned);
    }

    // D0 is the invariant numeric part of the callback. D2 still holds
    // its second argument. Only skip complete call + taken-backedge pairs.
    // All branches to single precede any change to D2, W7 or guest state.
    fn reduce_fields(&mut self, run: Reduction, op: NumBinOp, single: Label) {
        self.load_gp(9, run.sum);
        self.load_fp(1, run.limit);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_imm64(10, VAL_FIRST_TAG_BITS);
        a.cmp_x(9, 10);
        a.b_cond(ArmCond::Cs, single);
        a.fmov_d_x(4, 9);
        // Use a bounded exact integer trip count, even when caller bytecode
        // reached this loop through a generic numeric comparison.
        a.mov_imm64(11, 1 << 24);
        for (d, w) in [(2, 9), (1, 10)] {
            a.fcvtzs_w_d(w, d);
            a.cmp_w(w, 11);
            a.b_cond(ArmCond::Hi, single);
            a.scvtf_d_w(5, w);
            a.fcmp_d(5, d);
            a.b_cond(ArmCond::Ne, single);
        }
        // Require at least one taken pair and reserve the refill tick.
        a.add_w_imm(9, 9, 1);
        a.cmp_w(10, 9);
        a.b_cond(ArmCond::Ls, single);
        a.sub_w(10, 10, 9);
        a.cmp_w_imm(7, 3);
        a.b_cond(ArmCond::Cc, single);
        a.sub_w_imm(9, 7, 1);
        a.lsr_w_imm(9, 9, 1);
        a.cmp_w(10, 9);
        a.csel_w(10, 10, 9, ArmCond::Ls);
        a.lsl_w_imm(9, 10, 1);
        a.sub_w(7, 7, 9);
        a.mov_imm64(9, 1.0f64.to_bits());
        a.fmov_d_x(3, 9);
        // Unroll without reassociation. Each addition still consumes the
        // previous sum, even across the boundary to the scalar remainder.
        a.and_w_low_three(9, 10);
        a.lsr_w_imm(10, 10, 3);
        for (counter, width) in [(10, 8), (9, 1)] {
            let head = a.buf.new_label();
            let done = a.buf.new_label();
            a.cbz_w(counter, done);
            a.buf.bind(head);
            for _ in 0..width {
                arithmetic(&mut a, op, 5, 0, 2);
                a.fadd_d(2, 2, 3);
                a.fadd_d(4, 4, 5);
            }
            a.subs_w_imm(counter, counter, 1);
            a.b_cond(ArmCond::Ne, head);
            a.buf.bind(done);
        }
        // No calls, allocation, poll or exits between proof and publication.
        a.str_w(7, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        tagged(&mut a, 4);
        self.store_gp(run.sum, X_SCR2);
        self.store_fp(run.index, 2);
        // Recreate the header's only instruction before Call2. The new
        // index is exact, so boxing is a bit copy. The ordinary bridge may
        // need this argument immediately if only the refill tick remains.
        Arm64Asm::new(&mut self.buf).fmov_x_d(X_SCR2, 2);
        self.store_gp(run.boxed, X_SCR2);
    }
}

#[cfg(test)]
#[test]
fn reduction_requires_an_invariant_object_and_exact_loop_carried_state() {
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use ibex_compile::{CompileOptions, compile_source};
    let compile = |body: &str| {
        let bytes = compile_source(
            &format!("function walk(f,o,n){{let s=0; {body} return s}}"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (hir, lir, _) = compile_function_detailed(
            &view,
            1,
            &FeedbackSnapshot::default(),
            CompileConfig {
                target: TargetArch::Aarch64,
                aarch64_jscvt: false,
                verify_always: true,
                build: BuildConfig {
                    skip_profitability: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        let dst = hir
            .insts
            .iter()
            .find(|inst| matches!(inst.op, HirOp::Call { .. }) && !inst.dead)
            .unwrap()
            .val;
        (hir, lir, dst)
    };
    let (mut hir, mut lir, dst) = compile("for(let i=0;i<n;i++) s+=f(o,i);");
    let run = Reduction::plan(&hir, &lir, dst).expect("pure loop");
    let limit = lir.val_loc[run.limit.0 as usize];
    lir.val_loc[run.limit.0 as usize] = Loc::None;
    assert!(Reduction::plan(&hir, &lir, dst).is_none());
    lir.val_loc[run.limit.0 as usize] = limit;
    let header = hir
        .blocks
        .iter_mut()
        .find(|b| b.params.contains(&run.index))
        .unwrap();
    let slot = header.params.iter().position(|&p| p == run.sum).unwrap();
    let Terminator::Branch { then_args, .. } = &mut header.term else {
        panic!()
    };
    then_args[slot] = run.sum;
    assert!(Reduction::plan(&hir, &lir, dst).is_none());

    for src in [
        "for(let i=0;i<n;i+=2) s+=f(o,i);",
        "for(let i=0;i<n;i++) s+=f(s,i);",
        "for(let i=0;i<n;i++) s+=f(o,i+1);",
        "for(let i=0;i<n;i++) {s+=f(o,i);o.x=i;}",
        "for(let i=0;i<=n;i++) s+=f(o,i);",
    ] {
        let (hir, lir, dst) = compile(src);
        assert!(Reduction::plan(&hir, &lir, dst).is_none(), "{src}");
    }
}
