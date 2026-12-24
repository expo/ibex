//! @ref LLP 0037.000.001#5-recover-exactly-once — never trust a proposed load or continuation.
//! The worker solves forward availability. Validate each read by walking
//! *backwards* to the first read on every predecessor path.
use super::input::{ENTRY, Input};
use super::schema::HEADER;
use ibex_aot::analyze::{DecodedOp, RegSet};
use ibex_aot::program::flow::{Checkpoint, Flow, Phase};
use ibex_aot::program::{CallSite, Program};
use std::collections::VecDeque;

mod contracts;
mod ssa;

pub(crate) const PLAN: usize = 21;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub reads: usize,
    pub reused: usize,
    pub across_calls: usize,
    pub across_joins: usize,
    pub calls: usize,
    pub methods: usize,
    pub backedges: usize,
    pub predicted: usize,
    graph: ssa::Counts,
}

fn effects(input: &Input) -> Vec<u8> {
    let mut callers = vec![Vec::new(); input.functions];
    let mut writes = vec![0; input.functions];
    for op in &input.ops {
        writes[op.owner] |= op.writes;
        if op.callee != 0 {
            callers[op.callee].push(op.owner);
        }
    }
    let mut todo: VecDeque<_> = (1..input.functions).collect();
    while let Some(child) = todo.pop_front() {
        for &parent in &callers[child] {
            let next = writes[parent] | writes[child];
            if next != writes[parent] {
                writes[parent] = next;
                todo.push_back(parent);
            }
        }
    }
    writes
}

struct Paths {
    incoming: Vec<Vec<usize>>,
    barrier: Vec<bool>,
    visited: Vec<usize>,
}

impl Paths {
    fn new(input: &Input) -> Self {
        let n = input.ops.len();
        let mut incoming = vec![Vec::new(); n];
        let mut barrier = vec![false; n];
        for &(to, _) in &input.handlers {
            barrier[to] = true;
        }
        for (i, op) in input.ops.iter().enumerate() {
            barrier[i] |= op.flags & ENTRY != 0;
            for to in op.next {
                if to > i {
                    incoming[to].push(i);
                } else if to != 0 {
                    barrier[to] = true;
                }
            }
        }
        Self {
            incoming,
            barrier,
            visited: vec![0; n],
        }
    }

    fn available(&mut self, input: &Input, effects: &[u8], at: usize) -> Option<(usize, u32)> {
        let read = &input.ops[at];
        if read.reads == 0 {
            return None;
        }
        let mut defs = RegSet::EMPTY;
        let mut crossing = 0;
        let mut source = None;
        let mut todo = vec![at];
        while let Some(i) = todo.pop() {
            if self.visited[i] == at {
                continue;
            }
            self.visited[i] = at;
            if self.barrier[i] || self.incoming[i].is_empty() {
                return None;
            }
            if self.incoming[i].len() > 1 {
                crossing |= 2;
            }
            for &prev in &self.incoming[i] {
                let op = &input.ops[prev];
                if op.reads != 0 {
                    if op.reads != read.reads
                        || op.base != read.base
                        || op.key != read.key
                        || op.base == op.dst
                        || source.is_some_and(|s| s != prev)
                    {
                        return None;
                    }
                    source = Some(prev);
                } else {
                    if (op.writes | effects[op.callee]) & read.reads != 0 {
                        return None;
                    }
                    defs.union_with(op.defs);
                    if op.callee != 0 {
                        crossing |= 1;
                    }
                    todo.push(prev);
                }
            }
        }
        let producer = source?;
        if defs.contains(read.base) || defs.contains(input.ops[producer].dst) {
            return None;
        }
        Some((producer, crossing))
    }
}

fn agrees(mask: &[u32], regs: RegSet) -> bool {
    mask.as_chunks::<2>()
        .0
        .iter()
        .zip(regs.words())
        .all(|(m, r)| u64::from(m[0]) | (u64::from(m[1]) << 32) == r)
}

pub fn output_size(input: &Input) -> usize {
    HEADER + 4 * (input.functions + PLAN * input.ops.len() + input.graph.words())
}

pub fn validate(
    program: &Program,
    input: &Input,
    request: &[u8],
    bytes: &[u8],
) -> Result<Stats, String> {
    checked(program, input, request, bytes).map(|(stats, _)| stats)
}

// Return tables only after checking the entire worker reply.
pub(crate) fn checked(
    program: &Program,
    input: &Input,
    request: &[u8],
    bytes: &[u8],
) -> Result<(Stats, Vec<u32>), String> {
    if bytes.len() != output_size(input) || bytes[..HEADER] != request[..HEADER] {
        return Err("incomplete plan, wrong version or different input".into());
    }
    let words: Vec<u32> = bytes[HEADER..]
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    let (functions, plans) = words.split_at(input.functions);
    let (plans, graph) = plans.split_at(PLAN * input.ops.len());
    let mut reference = ssa::Reference::new(program, input, graph)?;
    let writes = effects(input);
    if functions
        .iter()
        .copied()
        .ne(writes.iter().copied().map(u32::from))
        || plans[..PLAN].iter().any(|&x| x != 0)
    {
        return Err("incorrect transitive effects or sentinel".into());
    }
    let mut paths = Paths::new(input);
    let mut stats = Stats::default();
    let mut index = 0;
    for f in &program.bodies {
        let flow = Flow::new(program, f.fn_id)
            .filter(|p| p.verify())
            .ok_or_else(|| format!("invalid reference flow in fn#{}", f.fn_id))?;
        let base = index + 1;
        reference.visit(&flow, base)?;
        for (i, inst) in f.insts.iter().enumerate() {
            index += 1;
            let op = &input.ops[index];
            let row = &plans[index * PLAN..][..PLAN];
            let error = |what: &str| format!("fn#{} pc {}: bad {what}", f.fn_id, inst.pc);
            if !agrees(&row[..8], f.live_in[i]) || !agrees(&row[8..16], f.live_after[i]) {
                return Err(error("live register map"));
            }
            if row[18] != u32::from(op.writes | writes[op.callee]) {
                return Err(error("write set"));
            }
            let (producer, crossed) = paths.available(input, &writes, index).unwrap_or_default();
            if row[19] as usize != producer || row[20] != crossed {
                return Err(error("load reuse"));
            }
            stats.reads += usize::from(op.reads != 0);
            stats.predicted += usize::from(op.callee != 0);
            stats.reused += usize::from(producer != 0);
            stats.across_calls += usize::from(crossed & 1 != 0);
            stats.across_joins += usize::from(crossed & 2 != 0);

            // Recompute the exact continuation and result phase from the
            // verified operation, never from an index supplied by the worker.
            let edge = inst.op.jump_target().filter(|&target| target <= inst.pc);
            let (action, resume, phase) = if let Some(target) = edge {
                stats.backedges += 1;
                (2, target, Phase::Backedge)
            } else if CallSite::at(inst).is_some()
                || matches!(
                    inst.op,
                    DecodedOp::GetById { .. } | DecodedOp::GetLength { .. }
                )
            {
                let pending = flow
                    .frame(Checkpoint {
                        index: i,
                        phase: Phase::Pending,
                    })
                    .ok_or_else(|| error("pending call"))?;
                if !agrees(&row[8..16], pending.roots) || pending.resume != inst.pc + inst.len {
                    return Err(error("pending continuation"));
                }
                let dst = pending
                    .call
                    .as_ref()
                    .ok_or_else(|| error("pending destination"))?
                    .site
                    .dst;
                // In the ordinary frame the VM has already written dst.
                // All other live values must still be in the saved frame.
                let returned = flow
                    .frame(Checkpoint {
                        index: i,
                        phase: Phase::Returned,
                    })
                    .ok_or_else(|| error("returned state"))?;
                for &(r, v) in &returned.slots {
                    if r == dst {
                        if v.origin != ibex_aot::program::flow::Origin::Operation(inst.pc) {
                            return Err(error("old destination after return"));
                        }
                    } else if !pending.slots.contains(&(r, v)) {
                        return Err(error("missing saved value"));
                    }
                }
                stats.calls += 1;
                let phase = if let Some(call) = CallSite::at(inst)
                    && let Some((atom, _)) = call.lookup
                {
                    let receiver = call.receiver.ok_or_else(|| error("method receiver"))?;
                    if flow.step(i).input(receiver).is_none()
                        || op.base != receiver
                        || op.key != atom
                        || op.writes != ibex_aot::program::Locations::ALL
                        || row[18] != u32::from(ibex_aot::program::Locations::ALL)
                    {
                        return Err(error("method lookup"));
                    }
                    stats.methods += 1;
                    3
                } else {
                    1
                };
                (
                    phase | (u32::from(dst) << 8),
                    inst.pc + inst.len,
                    Phase::Returned,
                )
            } else {
                if row[16] != 0 || row[17] != 0 {
                    return Err(error("unexpected continuation"));
                }
                continue;
            };
            let successor = base + f.pc_to_idx.get(&resume).ok_or_else(|| error("resume PC"))?;
            if row[16] != action || row[17] as usize != successor {
                return Err(error("continuation"));
            }
            let frame = flow
                .frame(Checkpoint { index: i, phase })
                .ok_or_else(|| error("committed state"))?;
            if frame.resume != resume || !agrees(&plans[successor * PLAN..][..8], frame.roots) {
                return Err(error("committed roots"));
            }
        }
    }
    stats.graph = reference.finish()?;
    Ok((stats, words))
}

#[cfg(test)]
pub(crate) mod tests;
