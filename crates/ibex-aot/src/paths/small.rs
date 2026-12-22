//! @ref LLP 0037.000.000#3 — current values, not profile assertions,
//! authorize integer operations. An integer fact must hold on every
//! incoming edge. Starting a region at a loop head adds an empty edge.
use super::*;
use crate::analyze::{RegSet, op_normal_succs, op_use_def};
use crate::pgo_feedback::ValueFeedback;
use Op::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Facts {
    pub inputs: RegSet,
    pub load: bool,
}

#[derive(Default)]
pub(super) struct Plan(Vec<Facts>, Vec<u16>);

impl Plan {
    pub fn at(&self, i: usize) -> Option<Facts> {
        self.0.get(i).copied()
    }

    // The child really was emitted and every success returns an integer.
    // Refine single-entry successors. Stop at joins, backedges and any
    // external entry. A miss always resumes through a tagged VM frame.
    pub fn returned(&mut self, flow: &Flow<'_>, i: usize, dst: u8) {
        let f = flow.body();
        let mut result = RegSet::EMPTY;
        result.insert(dst);
        let mut work = vec![(i, result)];
        while let Some((from, extra)) = work.pop() {
            for j in op_normal_succs(f.insts[from].op, from, f.insts.len(), &f.pc_to_idx)
                .into_iter()
                .flatten()
            {
                if j <= from || self.1[j] != 1 {
                    continue;
                }
                let current = &mut self.0[j];
                current.inputs.union_with(extra);
                let op = f.insts[j].op;
                let mut after = extra.difference(op_use_def(op, f.meta.num_regs).1);
                if let Some(out) = current.result(op) {
                    after.insert(out);
                }
                if !after.is_empty() {
                    work.push((j, after));
                }
            }
        }
    }

    pub fn build(
        out: &mut String,
        flow: &Flow<'_>,
        entry: usize,
        profile: &PgoFeedback,
        params: RegSet,
        carry: bool,
    ) -> Self {
        let f = flow.body();
        let mut facts = f
            .insts
            .iter()
            .map(|inst| Facts {
                inputs: RegSet::EMPTY,
                load: matches!(inst.op, GetById { .. } | LoadCell { .. } | GetUpval { .. })
                    && profile
                        .values
                        .get(&(f.fn_id, inst.pc as u32))
                        .is_some_and(|v| v.result == ValueFeedback::SMI),
            })
            .collect::<Vec<_>>();
        let mut pending = vec![entry];
        let mut seen = vec![false; facts.len()];
        seen[entry] = true;
        facts[entry].inputs = params;
        let mut locals = RegSet::EMPTY;
        while let Some(i) = pending.pop() {
            let op = f.insts[i].op;
            let (_, defs) = op_use_def(op, f.meta.num_regs);
            let mut after = facts[i].inputs.difference(defs);
            if let Some(dst) = facts[i].result(op) {
                after.insert(dst);
                locals.insert(dst);
            }
            for j in op_normal_succs(op, i, facts.len(), &f.pc_to_idx)
                .into_iter()
                .flatten()
            {
                let incoming = &mut facts[j].inputs;
                let merged = if seen[j] {
                    incoming.intersect(after)
                } else {
                    after
                };
                if !seen[j] || merged != *incoming {
                    seen[j] = true;
                    *incoming = merged;
                    pending.push(j);
                }
            }
        }
        if carry {
            for r in 0..f.meta.num_regs {
                locals.insert(r as u8);
            }
        }
        for r in params.iter() {
            writeln!(out, "    uint64_t v{r}=ib4_box_i(n{r});").unwrap();
        }
        for r in locals.difference(params).iter() {
            writeln!(out, "    int32_t n{r}=0;").unwrap();
        }
        let mut incoming = Vec::new();
        if carry {
            incoming.resize(f.insts.len(), 0u16);
            incoming[entry] = 1;
            for (i, inst) in f.insts.iter().enumerate() {
                for j in op_normal_succs(inst.op, i, facts.len(), &f.pc_to_idx)
                    .into_iter()
                    .flatten()
                {
                    incoming[j] = incoming[j].saturating_add(1);
                }
            }
        }
        Self(facts, incoming)
    }
}

impl Facts {
    fn result(self, op: Op) -> Option<u8> {
        let has = |r| self.inputs.contains(r);
        match op {
            GetById { dst, .. } | LoadCell { dst, .. } | GetUpval { dst, .. } if self.load => {
                Some(dst)
            }
            LoadZero(dst) | LoadI8 { dst, .. } => Some(dst),
            LoadI32 { dst, imm } if (-268435456..=268435455).contains(&imm) => Some(dst),
            Mov { dst, src } | AddI8N { dst, src, .. } | IncDec { dst, old: src, .. }
                if has(src) =>
            {
                Some(dst)
            }
            Add { dst, a, b } | AddN { dst, a, b } | Sub { dst, a, b } | SubN { dst, a, b }
                if has(a) && has(b) =>
            {
                Some(dst)
            }
            _ => None,
        }
    }

    pub fn audit(self, op: Op, regs: u16) -> String {
        let mut check = String::new();
        for r in self.inputs.intersect(op_use_def(op, regs).0).iter() {
            write!(check, "if (ib4_box_i(n{r})!=v{r}) __builtin_trap(); ").unwrap();
        }
        check
    }

    pub fn lower(self, inst: &Inst) -> Option<String> {
        let op = inst.op;
        if let JLess { a, b, target }
        | JLessN { a, b, target }
        | JLeN { a, b, target }
        | JStrictEq { a, b, target }
        | JStrictNeq { a, b, target } = op
            && self.inputs.contains(a)
            && self.inputs.contains(b)
        {
            let cmp = match op {
                JLeN { .. } => "<=",
                JStrictEq { .. } => "==",
                JStrictNeq { .. } => "!=",
                _ => "<",
            };
            let guard = if target <= inst.pc {
                "if (*left<=1u) MISS; --*left; "
            } else {
                ""
            };
            return Some(format!("if(n{a}{cmp}n{b}) {{ {guard}goto at_{target}; }}"));
        }
        if let Lt { dst, a, b }
        | Le { dst, a, b }
        | Gt { dst, a, b }
        | Ge { dst, a, b }
        | StrictEq { dst, a, b } = op
            && self.inputs.contains(a)
            && self.inputs.contains(b)
        {
            let cmp = match op {
                Lt { .. } => "<",
                Le { .. } => "<=",
                Gt { .. } => ">",
                Ge { .. } => ">=",
                _ => "==",
            };
            return Some(format!("v{dst}=n{a}{cmp}n{b} ? ETAG_TRUE : ETAG_FALSE;"));
        }
        let dst = self.result(op)?;
        let expr = match op {
            LoadZero(_) => "0".into(),
            LoadI8 { imm, .. } => imm.to_string(),
            LoadI32 { imm, .. } => imm.to_string(),
            Mov { src, .. } => format!("n{src}"),
            AddI8N { src, imm, .. } => format!("n{src}+({imm})"),
            IncDec { old, delta, .. } => format!("n{old}+({delta})"),
            Add { a, b, .. } | AddN { a, b, .. } => format!("n{a}+n{b}"),
            Sub { a, b, .. } | SubN { a, b, .. } => format!("n{a}-n{b}"),
            _ => return None,
        };
        // The sum or difference of two signed 29-bit values always fits
        // i32. Commit both representations after the range check.
        Some(format!(
            "{{ int32_t sum={expr}; if((uint32_t)sum+268435456u>536870911u) MISS; n{dst}=sum; v{dst}=ib4_box_i(sum); }}"
        ))
    }
}
