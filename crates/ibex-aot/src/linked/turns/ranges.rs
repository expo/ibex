//! @ref LLP 0037.000#240 — fixed views and private integer arithmetic.
//! A failed early check rolls back the current iteration. Never hoist
//! the actual loads. An intervening store may alias the view.
use super::{
    FuncAnalysis, Op,
    compile::{Kind, Registers},
};
use crate::analyze::op_use_def;
use std::collections::BTreeSet;

use super::reserve::Guard;

pub(super) struct Ranges {
    mode: Guard,
    covered: BTreeSet<usize>,
}

#[derive(Clone, Copy)]
struct Read {
    array: u8,
    base: u8,
    stride: i8,
    end: usize,
}

impl Read {
    // Match a constant stride and a displacement strictly within the
    // record. A new label anywhere past the guard could bypass it.
    fn at(fa: &FuncAnalysis, i: usize) -> Option<Self> {
        let insts = &fa.insts;
        let Op::LoadI8 {
            dst: scale,
            imm: stride @ 2..=16,
        } = insts.get(i)?.op
        else {
            return None;
        };
        let (base, mut index) = match insts.get(i + 1)?.op {
            Op::Mul { dst, a, b } | Op::MulN { dst, a, b } if a != b && a == scale => (b, dst),
            Op::Mul { dst, a, b } | Op::MulN { dst, a, b } if a != b && b == scale => (a, dst),
            _ => return None,
        };
        let mut end = i + 2;
        if let Op::AddI8N { dst, src, imm } = insts.get(end)?.op {
            if src != index || imm < 0 || imm >= stride {
                return None;
            }
            index = dst;
            end += 1;
        }
        let Op::GetByVal { obj, key, .. } = insts.get(end)?.op else {
            return None;
        };
        (key == index && (i + 1..=end).all(|k| !fa.cfg_label_pcs.contains(&insts[k].pc))).then_some(
            Self {
                array: obj,
                base,
                stride,
                end,
            },
        )
    }
    fn same(&self, other: &Self) -> bool {
        self.base == other.base && self.array == other.array && self.stride == other.stride
    }
}

impl Ranges {
    pub(super) fn new(mode: Guard) -> Self {
        Self {
            mode,
            covered: BTreeSet::new(),
        }
    }

    pub(super) fn begin(
        &mut self,
        fa: &FuncAnalysis,
        i: usize,
        regs: &Registers,
        text: &mut String,
    ) -> Guard {
        if self.mode == Guard::Local {
            return Guard::Local;
        }
        if self.covered.contains(&i) {
            return self.mode;
        }
        let Some(first) = Read::at(fa, i) else {
            return Guard::Local;
        };
        let Read {
            base,
            array,
            stride,
            ..
        } = first;
        let (Some(Kind::I), Some(Kind::View(n, _))) = (regs.get(&base), regs.get(&array)) else {
            return Guard::Local;
        };
        // The first load may kill either source itself. Scan from
        // the guard, stopping at every redefinition, join or branch.
        // The loop is speculative and cannot detach or resize a view.
        let mut hits = vec![(i, first.end)];
        for k in i..(i + 48).min(fa.insts.len()) {
            let inst = &fa.insts[k];
            if inst.op.jump_target().is_some() || (k > i && fa.cfg_label_pcs.contains(&inst.pc)) {
                break;
            }
            if k > first.end
                && let Some(next) = Read::at(fa, k)
                && first.same(&next)
            {
                hits.push((k, next.end));
            }
            let (_, written) = op_use_def(inst.op, fa.meta.num_regs);
            if written.contains(base) || written.contains(array) {
                break;
            }
        }
        if hits.len() > 1 {
            // Every displacement is in [0,stride). Taking the minimum
            // also proves the product and sum fit the narrower SMI.
            *text += &format!(
                "TRY((uint32_t)i{base} < ((s->a{n}.n<0x10000000u?s->a{n}.n:0x10000000u)/{stride}u));"
            );
            for (from, to) in hits {
                self.covered.extend(from + 1..=to);
            }
        }
        Guard::Local
    }
}
