//! @ref LLP 0037.000#20 — a bounded, effect-free decision graph derived from final SSA.
//! The fallback sees the original arguments. Every accepted operation either
//! proves an own numeric field, compares two numbers or forwards a boolean.
use crate::hir::{BlockId, CmpOp, HirFunction, HirInst, HirOp, Terminator, ValId};

#[cfg(not(feature = "jit"))]
pub(crate) mod exchange;
#[cfg(not(feature = "jit"))]
pub(crate) mod scan;

/// A prediction about a live own property, never a physical slot or shape ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Field {
    pub receiver: u8,
    pub pc: u32,
    pub atom: u16,
    pub ic: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Test {
    pub fields: [Field; 2],
    pub op: CmpOp,
    pub pc: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edge {
    Compare(usize),
    Return(bool),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    pub block: usize,
    pub test: Test,
    pub yes: Edge,
    pub no: Edge,
}

/// Every guard shares this continuation. The caller has already charged
/// function entry. Retry the original SSA body with its untouched frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Predicate {
    pub function: u32,
    pub retry_pc: u32,
    pub decisions: Vec<Decision>,
}

// Each block compares two fields or forwards its single boolean parameter.
// Folding a known outcome through the latter eliminates phi/box/branch chains.
#[derive(Clone, Debug)]
struct Block {
    test: Option<Test>,
    next: [Option<usize>; 2],
}

fn block(h: &HirFunction, bi: usize) -> Option<Block> {
    let b = &h.blocks[bi];
    let mut ops = b
        .insts
        .iter()
        .map(|id| &h.insts[id.0 as usize])
        .filter(|i| !i.dead && !matches!(i.op, HirOp::EntryReg(_)));
    let (test, result) = match b.params.as_slice() {
        [v] if bi != 0 => (None, *v),
        [] => {
            let field = |read: &HirInst| {
                let HirOp::GetById { obj, atom, ic, .. } = read.op else {
                    return None;
                };
                let HirOp::EntryReg(reg @ 0..=1) = h.inst(obj).op else {
                    return None;
                };
                (u16::from(ic) < h.num_ics).then_some(Field {
                    receiver: reg,
                    pc: read.bc_pc,
                    atom,
                    ic,
                })
            };
            let (x, y) = (ops.next()?, ops.next()?);
            let fields = [field(x)?, field(y)?];
            let (gx, gy, cmp) = (ops.next()?, ops.next()?, ops.next()?);
            let HirOp::F64Cmp { a, b, op } = cmp.op else {
                return None;
            };
            if !matches!(gx.op, HirOp::GuardNum { val, .. } if val == x.val)
                || !matches!(gy.op, HirOp::GuardNum { val, .. } if val == y.val)
                || (a, b) != (gx.val, gy.val)
            {
                return None;
            }
            (
                Some(Test {
                    fields,
                    op,
                    pc: cmp.bc_pc,
                }),
                cmp.val,
            )
        }
        _ => return None,
    };
    let boxed = match ops.next() {
        Some(i) if matches!(i.op, HirOp::BoxBool(v) if v == result) => i.val,
        None => result,
        _ => return None,
    };
    if ops.next().is_some() {
        return None;
    }
    let edge = |id: BlockId, args: &[ValId]| {
        let to = id.0 as usize;
        let params = &h.blocks.get(to)?.params;
        (to > bi
            && params.len() == args.len()
            && args.len() <= 1
            && args.iter().all(|v| *v == result || *v == boxed))
        .then_some(to)
    };
    let next = match &b.term {
        Terminator::Return(v) if *v == result || *v == boxed => [None; 2],
        Terminator::Jump {
            target,
            args,
            is_backedge: false,
        } => [Some(edge(*target, args)?); 2],
        Terminator::Branch {
            cond,
            then_bb,
            then_args,
            else_bb,
            else_args,
            then_backedge: false,
            else_backedge: false,
        } if *cond == result => [
            Some(edge(*else_bb, else_args)?),
            Some(edge(*then_bb, then_args)?),
        ],
        _ => return None,
    };
    Some(Block { test, next })
}

fn blocks(h: &HirFunction) -> Option<Vec<Block>> {
    if h.entry_bc_pc != 0
        || h.has_exc_handlers
        || h.num_bc_regs < 2
        || !(2..=16).contains(&h.blocks.len())
        || h.num_ics < 4
    {
        return None;
    }
    let blocks: Vec<_> = (0..h.blocks.len())
        .map(|bi| block(h, bi))
        .collect::<Option<_>>()?;
    // A live shape match certifies a slot only for the key at this site.
    // A bounded cache index alone cannot establish a unique key.
    let mut keys = [None; 256];
    for field in blocks.iter().filter_map(|b| b.test).flat_map(|t| t.fields) {
        let key = &mut keys[field.ic as usize];
        if key
            .replace(field.atom)
            .is_some_and(|previous| previous != field.atom)
        {
            return None;
        }
    }
    let count = blocks.iter().filter(|b| b.test.is_some()).count();
    (2..=8).contains(&count).then_some(blocks)
}

fn enabled() -> bool {
    std::env::var_os("IBEX_AOT_NO_ARM_RECORD_CMP").is_none()
}

pub(crate) fn candidate(h: &HirFunction) -> bool {
    enabled() && blocks(h).is_some()
}

#[cfg(not(feature = "jit"))]
pub(crate) fn plan(h: &HirFunction) -> Option<Predicate> {
    if !enabled() {
        return None;
    }
    let blocks = blocks(h)?;
    // Number comparisons before threading the boolean through control-only
    // blocks. An untaken branch never speculates on its field values.
    let mut numbers = vec![None; blocks.len()];
    let mut count = 0;
    for (bi, b) in blocks.iter().enumerate() {
        if b.test.is_some() {
            numbers[bi] = Some(count);
            count += 1;
        }
    }
    let mut decisions = Vec::with_capacity(count);
    for (bi, b) in blocks.iter().enumerate() {
        let Some(test) = b.test else { continue };
        let edge = |outcome: bool| {
            let mut next = b.next[outcome as usize];
            while let Some(to) = next {
                if let Some(id) = numbers[to] {
                    return Edge::Compare(id);
                }
                next = blocks[to].next[outcome as usize];
            }
            Edge::Return(outcome)
        };
        decisions.push(Decision {
            block: bi,
            test,
            yes: edge(true),
            no: edge(false),
        });
    }
    Some(Predicate {
        function: h.fn_id,
        retry_pc: h.entry_bc_pc,
        decisions,
    })
}

impl Predicate {
    /// Compare the planned trace with the unthreaded SSA for every assignment
    /// of true/false outcomes. Equal results alone would miss an eager read.
    pub(crate) fn agrees(&self, h: &HirFunction) -> bool {
        let Some(blocks) = blocks(h) else {
            return false;
        };
        if self.function != h.fn_id
            || self.retry_pc != h.entry_bc_pc
            || self.decisions.len() != blocks.iter().filter(|b| b.test.is_some()).count()
        {
            return false;
        }
        for mask in 0..(1usize << self.decisions.len()) {
            let mut next = Edge::Compare(0);
            let mut pc = Some(0);
            let mut result = false;
            while let Some(bi) = pc {
                let b = &blocks[bi];
                if let Some(test) = b.test {
                    let Edge::Compare(id) = next else {
                        return false;
                    };
                    let Some(step) = self.decisions.get(id) else {
                        return false;
                    };
                    if step.block != bi || step.test != test {
                        return false;
                    }
                    result = mask & (1 << id) != 0;
                    next = if result { step.yes } else { step.no };
                }
                pc = b.next[result as usize];
            }
            if next != Edge::Return(result) {
                return false;
            }
        }
        true
    }
}
#[cfg(all(test, not(feature = "jit")))]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    use crate::{arch::TargetArch, lir::LirFunction};
    use ibex_compile::{CompileOptions, compile_source};

    fn compile(expr: &str) -> (HirFunction, LirFunction) {
        let bytes = compile_source(
            &format!("function f(a,b){{return {expr};}}"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let cfg = CompileConfig {
            target: TargetArch::Aarch64,
            build: BuildConfig {
                skip_profitability: true,
                ..Default::default()
            },
            verify_always: true,
            ..Default::default()
        };
        let (hir, lir, _) =
            compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
        (hir, lir)
    }

    #[test]
    fn only_forward_edges_carrying_the_comparison_result_can_fold() {
        let enabled = std::env::var_os("IBEX_AOT_NO_ARM_RECORD_CMP").is_none()
            && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
        for expr in [
            "a.x < b.x && a.y >= b.y",
            "a.x <= b.x || a.y > b.y || b.z < a.z",
            "(a.x < b.x && a.y >= b.y) || b.z > a.z",
        ] {
            let (mut h, lir) = compile(expr);
            assert_eq!(lir.record_predicate().is_some(), enabled, "{expr}");
            if let Some(original) = lir.record_predicate() {
                assert!(original.agrees(&h));
                let mut wrong = original.clone();
                wrong.decisions[0].no = wrong.decisions[0].yes;
                assert!(!wrong.agrees(&h));
                let mut wrong = original.clone();
                wrong.decisions[0].test.fields[0].ic += 1;
                assert!(!wrong.agrees(&h));
            }
            h.has_exc_handlers = true;
            assert!(plan(&h).is_none());
            h.has_exc_handlers = false;
            h.entry_bc_pc = 1;
            assert!(plan(&h).is_none());
            h.entry_bc_pc = 0;
            let Terminator::Branch { then_backedge, .. } = &mut h.blocks[0].term else {
                panic!()
            };
            *then_backedge = true;
            assert!(plan(&h).is_none());
            let Terminator::Branch { then_backedge, .. } = &mut h.blocks[0].term else {
                panic!()
            };
            *then_backedge = false;
            // Direct lowering may keep the first comparison in control
            // flow only. Corrupt the edge which actually supplies a value.
            let carried = h
                .blocks
                .iter_mut()
                .find_map(|b| match &mut b.term {
                    Terminator::Branch {
                        then_args,
                        else_args,
                        ..
                    } => then_args.iter_mut().chain(else_args).next(),
                    Terminator::Jump { args, .. } => args.first_mut(),
                    _ => None,
                })
                .expect("a comparison result reaches the return block");
            *carried = ValId(1);
            assert!(plan(&h).is_none());
        }
    }

    #[test]
    fn one_cache_cannot_certify_two_different_keys() {
        let (mut h, _) = compile("a.x < b.u && a.y < b.v");
        let mut first = None;
        for i in &mut h.insts {
            if let HirOp::GetById { ic, atom, .. } = &mut i.op {
                if let Some((old_ic, old_atom)) = first {
                    assert_ne!(*atom, old_atom);
                    *ic = old_ic;
                    break;
                }
                first = Some((*ic, *atom));
            }
        }
        assert!(blocks(&h).is_none());
    }

    #[test]
    fn no_speculation_across_a_store_call_or_unrelated_return() {
        for expr in [
            "a.x < b.x && (a.z=1,a.y < b.y)",
            "a.x < b.x && a.y() < b.y",
            "a.x < b.x && a.y < b.y && b",
            "a.x < b.x && a.y + 1 < b.y",
        ] {
            assert!(compile(expr).1.record_predicate().is_none(), "{expr}");
        }
    }
}
