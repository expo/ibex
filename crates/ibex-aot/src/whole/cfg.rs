//! Basic blocks of one bytecode function.

use crate::analyze::{DecodedOp, FuncAnalysis};
use std::collections::BTreeMap;

pub(crate) struct Block {
    /// Instructions `start..end`.
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) succs: Vec<usize>,
    pub(crate) in_loop: bool,
    /// Every path that returns passes here, exactly once.
    pub(crate) certain: bool,
    /// Target of a jump back from inside its loop.
    pub(crate) header: bool,
}

pub(crate) struct Cfg {
    pub(crate) blocks: Vec<Block>,
    /// First instruction of each block -> block.
    pub(crate) at: BTreeMap<usize, usize>,
    /// Position of each block in reverse postorder.
    pub(crate) rank: Vec<usize>,
    /// Position of each block's first instruction when blocks are laid out in that order.
    pub(crate) order: Vec<u32>,
}

pub(crate) fn ends_flow(op: DecodedOp) -> bool {
    matches!(op, DecodedOp::Jmp { .. } | DecodedOp::Jmp32 { .. } | DecodedOp::Ret(_) | DecodedOp::RetUndef | DecodedOp::Throw(_) | DecodedOp::ThrowError { .. })
}

impl Cfg {
    pub(crate) fn new(fa: &FuncAnalysis) -> Self {
        let mut starts: Vec<usize> = vec![0];
        for (i, inst) in fa.insts.iter().enumerate() {
            if let Some(t) = inst.op.jump_target() {
                starts.push(fa.pc_to_idx[&t]);
                starts.push(i + 1);
            } else if ends_flow(inst.op) {
                starts.push(i + 1);
            }
        }
        for h in &fa.handlers {
            for pc in [h.handler_pc, h.try_start, h.try_end] {
                starts.extend(fa.pc_to_idx.get(&(pc as usize)));
            }
        }
        starts.retain(|&s| s < fa.insts.len());
        starts.sort_unstable();
        starts.dedup();
        let at: BTreeMap<usize, usize> = starts.iter().enumerate().map(|(b, &s)| (s, b)).collect();
        let mut blocks: Vec<Block> = starts
            .iter()
            .enumerate()
            .map(|(b, &start)| {
                let end = starts.get(b + 1).copied().unwrap_or(fa.insts.len());
                let last = fa.insts[end - 1].op;
                let mut succs: Vec<usize> = last.jump_target().map(|t| at[&fa.pc_to_idx[&t]]).into_iter().collect();
                if !ends_flow(last) && b + 1 < starts.len() && !succs.contains(&(b + 1)) {
                    succs.push(b + 1);
                }
                Block { start, end, succs, in_loop: false, certain: false, header: false }
            })
            .collect();
        let n = blocks.len();
        let mut extra = vec![Vec::new(); n];
        for h in &fa.handlers {
            let Some(&t) = fa.pc_to_idx.get(&(h.handler_pc as usize)) else { continue };
            for (b, block) in blocks.iter().enumerate() {
                let pc = fa.insts[block.start].pc;
                if pc >= h.try_start as usize && pc < h.try_end as usize {
                    extra[b].push(at[&t]);
                }
            }
        }
        let next = |b: usize| blocks[b].succs.iter().chain(&extra[b]).copied().collect::<Vec<_>>();
        let reach = |from: &[usize], without: Option<usize>| {
            let mut seen = vec![false; n];
            let mut todo: Vec<usize> = from.iter().copied().filter(|b| Some(*b) != without).collect();
            while let Some(b) = todo.pop() {
                if !std::mem::replace(&mut seen[b], true) {
                    todo.extend(next(b).into_iter().filter(|s| Some(*s) != without));
                }
            }
            seen
        };
        let returns: Vec<usize> = (0..n).filter(|&b| matches!(fa.insts[blocks[b].end - 1].op, DecodedOp::Ret(_) | DecodedOp::RetUndef)).collect();
        // Large functions are straight-line data; the quadratic search below is for the rest.
        let flags: Vec<(bool, bool)> = (0..n)
            .map(|b| {
                let in_loop = reach(&next(b), None)[b];
                let certain = !in_loop && fa.handlers.is_empty() && (n == 1 || { let r = reach(&[0], Some(b)); !returns.iter().any(|&x| r[x]) });
                (in_loop, certain)
            })
            .collect();
        for (b, (in_loop, certain)) in flags.into_iter().enumerate() {
            (blocks[b].in_loop, blocks[b].certain) = (in_loop, certain);
        }
        // Reverse postorder.
        let (mut seen, mut seq) = (vec![false; n], Vec::new());
        let mut stack = vec![(0, false)];
        while let Some((b, done)) = stack.pop() {
            if done {
                seq.push(b);
            } else if !std::mem::replace(&mut seen[b], true) {
                stack.push((b, true));
                let next: Vec<usize> = blocks[b].succs.iter().chain(&extra[b]).copied().collect();
                stack.extend(next.into_iter().filter(|&s| !seen[s]).map(|s| (s, false)));
            }
        }
        let mut rank = vec![usize::MAX; n];
        for (i, &b) in seq.iter().rev().enumerate() {
            rank[b] = i;
        }
        for b in 0..n {
            for s in blocks[b].succs.clone() {
                if rank[s] != usize::MAX && rank[b] != usize::MAX && rank[s] <= rank[b] {
                    blocks[s].header = true;
                }
            }
        }
        let (mut order, mut pos) = (vec![u32::MAX; n], 0);
        for &b in seq.iter().rev() {
            order[b] = pos;
            pos += (blocks[b].end - blocks[b].start) as u32;
        }
        Self { blocks, at, rank, order }
    }
}

/// Code that runs into a `throw` unless it branches away. Leaving for the interpreter is fine there.
pub(super) fn leads_to_throw(fa: &FuncAnalysis, pos: usize) -> bool {
    use DecodedOp::*;
    for (j, i) in fa.insts.iter().enumerate().skip(pos) {
        match i.op {
            Throw(_) => return true,
            Jmp { .. } | Jmp32 { .. } | Ret(_) | RetUndef => return false,
            _ if j > pos && fa.label_pcs.contains(&i.pc) => return false,
            _ => {}
        }
    }
    false
}
