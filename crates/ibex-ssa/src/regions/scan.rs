//! @ref LLP 0037.000#124 — reduce a call-free prefix of a loop on record fields.
//! The only guest values that change on a taken edge are the numeric sum and
//! index. A failed row can run again because it performed no observable work.
use crate::hir::{CmpOp, HirFunction, HirOp, IntBinOp, NumBinOp, Terminator, ValId};
use crate::lir::{LirFunction, Loc};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    pub atom: u16,
    pub ic: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    Field(usize),
    Constant(u64),
    MaskedIndex(u32),
    Binary(NumBinOp, usize, usize),
}

#[derive(Debug)]
pub(crate) struct Plan {
    pub rows: ValId,
    pub sum: ValId,
    pub index: ValId,
    pub limit: ValId,
    pub fields: Vec<Field>,
    pub steps: Vec<Step>,
    pub result: usize,
}

pub(crate) fn select(h: &HirFunction, l: &LirFunction, bi: usize) -> Option<Plan> {
    if !matches!(
        h.blocks[bi].term,
        Terminator::Branch {
            then_backedge: true,
            ..
        }
    ) || std::env::var("IBEX_AOT_ARM_RECORD_SCAN").as_deref() != Ok("1")
    {
        return None;
    }
    plan(h, l, bi)
}

fn plan(h: &HirFunction, l: &LirFunction, bi: usize) -> Option<Plan> {
    let block = &h.blocks[bi];
    let Terminator::Branch {
        cond,
        then_bb,
        then_args,
        then_backedge: true,
        else_backedge: false,
        ..
    } = &block.term
    else {
        return None;
    };
    if *then_bb != block.id
        || block.params.len() != then_args.len()
        || h.has_exc_handlers
        || l.count_blocks
        || block.insts.len() > 96
    {
        return None;
    }
    let mut ops = block
        .insts
        .iter()
        .map(|id| &h.insts[id.0 as usize])
        .filter(|i| !i.dead);
    let boxed = ops.next()?;
    let row = ops.next()?;
    let HirOp::BoxF64(index) = boxed.op else {
        return None;
    };
    let HirOp::GetByVal {
        obj: rows,
        key,
        can_speculate: true,
        ..
    } = row.op
    else {
        return None;
    };
    let HirOp::F64Cmp {
        op: CmpOp::Lt,
        a: inc,
        b: limit,
    } = h.inst(*cond).op
    else {
        return None;
    };
    let HirOp::F64Bin {
        op: NumBinOp::Add,
        a: prev,
        b: one,
    } = h.inst(inc).op
    else {
        return None;
    };
    let fp = |v: ValId| matches!(l.val_loc[v.0 as usize], Loc::FpReg(_) | Loc::FpStack(_));
    if prev != index
        || key != boxed.val
        || !matches!(h.inst(one).op,HirOp::ConstF64(x) if x == 1f64.to_bits())
        || !fp(limit)
        || !fp(index)
        || !block.params.contains(&index)
        || !matches!(l.val_loc[rows.0 as usize], Loc::RootSlot(_) | Loc::GpReg(_))
        || ![rows, limit]
            .iter()
            .all(|v| l.block_live_in[bi].contains(v) && !block.params.contains(v))
    {
        return None;
    }
    let mut pair = None;
    for (&param, &arg) in block.params.iter().zip(then_args) {
        if param == index {
            if arg != inc {
                return None;
            }
        } else if param != arg
            && l.val_loc[param.0 as usize] != Loc::None
            && (!fp(param) || pair.replace((param, arg)).is_some())
        {
            return None;
        }
    }
    let (sum, add) = pair?;
    let HirOp::F64Bin {
        op: NumBinOp::Add,
        a,
        b: result,
    } = h.inst(add).op
    else {
        return None;
    };
    if sum != a {
        return None;
    }

    // Rebuild the computation from the final SSA. Admit only checks that the
    // prefix can prove, and arithmetic that needs neither a helper nor a poll.
    let mut fields = vec![];
    let mut reads = vec![];
    let mut steps = vec![];
    let mut positions = vec![];
    let mut have_index = false;
    let mut have_add = false;
    let mut have_cond = false;
    for inst in ops {
        let step = match inst.op {
            HirOp::GetById { obj, ic, atom, .. } if obj == row.val => {
                if fields.len() == 8
                    || u16::from(ic) >= h.num_ics
                    || fields.iter().any(|f: &Field| f.ic == ic)
                {
                    return None;
                }
                reads.push(inst.val);
                fields.push(Field { ic, atom });
                continue;
            }
            HirOp::GuardNum { val, .. } => Step::Field(reads.iter().position(|&v| v == val)?),
            HirOp::F64ToI32(v) if v == index => continue,
            HirOp::I32Bin {
                op: IntBinOp::BitAnd,
                a,
                b,
            } if matches!(h.inst(a).op, HirOp::F64ToI32(v) if v == index)
                && matches!(h.inst(b).op, HirOp::ConstI32(_)) =>
            {
                continue;
            }
            HirOp::I32ToF64(value) => {
                let HirOp::I32Bin {
                    op: IntBinOp::BitAnd,
                    a,
                    b,
                } = h.inst(value).op
                else {
                    return None;
                };
                let HirOp::ConstI32(mask) = h.inst(b).op else {
                    return None;
                };
                if !matches!(h.inst(a).op, HirOp::F64ToI32(v) if v == index) {
                    return None;
                }
                Step::MaskedIndex(mask as u32)
            }
            HirOp::F64Bin { .. } if inst.val == inc => {
                have_index = true;
                continue;
            }
            HirOp::F64Bin { .. } if inst.val == add => {
                have_add = true;
                continue;
            }
            HirOp::F64Cmp { .. } if inst.val == *cond => {
                have_cond = true;
                continue;
            }
            HirOp::BoxF64(v) if v == add => continue,
            HirOp::ConstI32(_) | HirOp::ConstF64(_) => continue,
            HirOp::F64Bin { op, a, b } if op != NumBinOp::Mod => {
                let mut source = |v| {
                    if let Some(pos) = positions.iter().position(|&x| x == v) {
                        return Some(pos);
                    }
                    let HirOp::ConstF64(bits) = h.inst(v).op else {
                        return None;
                    };
                    positions.push(v);
                    steps.push(Step::Constant(bits));
                    Some(steps.len() - 1)
                };
                Step::Binary(op, source(a)?, source(b)?)
            }
            _ => return None,
        };
        positions.push(inst.val);
        steps.push(step);
    }
    // d0 holds the accumulator. d1..7 and d16..31 are caller-saved.
    if fields.len() < 2
        || !steps.iter().any(|s| matches!(s, Step::Field(_)))
        || steps.len() > 23
        || !have_add
        || !have_index
        || !have_cond
    {
        return None;
    }
    let result = positions.iter().position(|&v| v == result)?;
    if h.insts.iter().any(|i| match i.op {
        HirOp::GetById { ic, atom, .. }
        | HirOp::CallProp { ic, atom, .. }
        | HirOp::GetGlobalById { ic, atom, .. }
        | HirOp::PutById { ic, atom, .. } => fields.iter().any(|f| f.ic == ic && f.atom != atom),
        _ => false,
    }) {
        return None;
    }
    Some(Plan {
        rows,
        sum,
        index,
        limit,
        fields,
        steps,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, arch::TargetArch, build::BuildConfig, compile_function_detailed,
        snapshot::FeedbackSnapshot,
    };
    use ibex_compile::{CompileOptions, compile_source};

    fn fixture() -> (HirFunction, LirFunction, usize) {
        let bytes = compile_source(
            r#"
            function total(a,n) {
                let sum=0;
                for(let i=0;i<n;++i) {
                    const p=a[i];
                    sum+=(p.debit*2-p.credit*3)/((i&15)+1);
                }
                return sum;
            }
        "#,
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (h, l, _) = compile_function_detailed(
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
        let bi = (0..h.blocks.len())
            .find(|&b| plan(&h, &l, b).is_some())
            .expect("one eligible loop");
        (h, l, bi)
    }

    #[test]
    fn scan_preserves_operands_and_only_moves_two_live_values() {
        if std::env::var("IBEX_SSA_NO_OPT").as_deref() == Ok("1") {
            return;
        }
        let (mut h, mut l, bi) = fixture();
        let p = plan(&h, &l, bi).unwrap();
        assert_eq!(p.fields.len(), 2);
        assert!(p.steps.iter().any(|s| matches!(s, Step::MaskedIndex(15))));
        assert!(matches!(
            p.steps[p.result],
            Step::Binary(NumBinOp::Div, _, _)
        ));
        assert_eq!(
            select(&h, &l, bi).is_some(),
            std::env::var("IBEX_AOT_ARM_RECORD_SCAN").as_deref() == Ok("1")
        );
        l.count_blocks = true;
        assert!(plan(&h, &l, bi).is_none());
        l.count_blocks = false;
        let b = &mut h.blocks[bi];
        let pos = b.params.iter().position(|&v| v == p.sum).unwrap();
        let Terminator::Branch { then_args, .. } = &mut b.term else {
            panic!()
        };
        then_args[pos] = p.index;
        assert!(plan(&h, &l, bi).is_none());
    }

    #[test]
    fn scan_declines_reused_cache_and_effects_before_recovery() {
        if std::env::var("IBEX_SSA_NO_OPT").as_deref() == Ok("1") {
            return;
        }
        let (mut h, l, bi) = fixture();
        let p = plan(&h, &l, bi).unwrap();
        let id = h.blocks[bi]
            .insts
            .iter()
            .copied()
            .find(|id| {
                matches!(
                    h.insts[id.0 as usize].op,HirOp::GetById{ic,..} if ic==p.fields[1].ic
                )
            })
            .unwrap();
        let op = &mut h.insts[id.0 as usize].op;
        let HirOp::GetById { ic, .. } = op else {
            panic!()
        };
        *ic = p.fields[0].ic;
        assert!(plan(&h, &l, bi).is_none());
        h.insts[id.0 as usize].op = HirOp::ChargeCallFuel { count: 1, deopt: 0 };
        assert!(plan(&h, &l, bi).is_none());
    }
}
