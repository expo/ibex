//! @ref LLP 0037.000.001#compile-connected-regions — validate names, effects, transfers and form unions.
//! @ref LLP 0037.000.001#16-enter-at-a-taken-loop-edge — fresh entry at a charged backward jump.
//! Reconstruct names from Ibex3's Flow. Never use a worker word as an index.
use super::contracts::{self, Entry};
use super::{CallSite, DecodedOp, Flow, Input, Program, VecDeque};
use crate::schema::{ANY, BINDING, UNDEFINED};
use ibex_aot::program::flow::{Origin, Value};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub names: usize,
    pub producers: usize,
    pub native_names: usize,
    pub edges: usize,
    pub parameters: usize,
    pub single_parameters: usize,
    pub results: usize,
    pub single_results: usize,
    pub checks: contracts::Checks,
}

pub(super) struct Reference<'a> {
    program: &'a Program,
    input: &'a Input,
    starts: Vec<u32>,
    slots: Vec<[u32; 3]>,
    links: Vec<[u32; 2]>,
    candidates: Vec<(usize, u32)>,
    nodes: &'a [[u32; 10]],
    rest: &'a [u32],
    params: Vec<u32>,
    results: Vec<u32>,
    entries: Vec<(usize, Entry)>,
}

impl<'a> Reference<'a> {
    pub fn new(program: &'a Program, input: &'a Input, words: &'a [u32]) -> Result<Self, String> {
        let (nodes, rest) = words.split_at(input.ops.len() * 10);
        let nodes = nodes.as_chunks::<10>().0;
        if nodes[0] != [0; 10] {
            return Err("bad SSA sentinel".into());
        }
        let mut slots = Vec::with_capacity(input.graph.slots);
        slots.push([0, 0, ANY]);
        slots.push([0, 1, UNDEFINED]);
        for i in 0..program.bodies.len() {
            slots.push([0, i as u32 + 2, 0]);
        }
        // Calls may refer to later functions. Reserve their entry offsets.
        let mut at = slots.len();
        let mut starts = vec![];
        for f in &program.bodies {
            starts.push(at as u32);
            for (i, inst) in f.insts.iter().enumerate() {
                let defs = ibex_aot::analyze::op_use_def(inst.op, f.meta.num_regs).1;
                at += crate::schema::parameters(f, i)
                    + defs.iter().count()
                    + usize::from(matches!(inst.op, DecodedOp::IterNext { .. }));
            }
        }
        if at != input.graph.slots {
            return Err("incorrect SSA size".into());
        }
        Ok(Self {
            program,
            input,
            starts,
            slots,
            nodes,
            rest,
            links: Vec::with_capacity(input.graph.links),
            params: vec![],
            results: vec![],
            entries: vec![],
            candidates: vec![],
        })
    }

    pub fn visit(&mut self, flow: &Flow<'_>, base: usize) -> Result<(), String> {
        let f = flow.body();
        let mut at = self.slots.len() as u32;
        let mut offsets = Vec::with_capacity(f.insts.len());
        for block in flow.blocks() {
            for i in block.range.clone() {
                let step = flow.step(i);
                let first = at;
                if i == block.range.start {
                    at += step.live.len() as u32;
                }
                let defs = at;
                at += step.definitions.len() as u32;
                offsets.push([first, defs, at]);
            }
        }
        let origin = |o| match o {
            Origin::Operation(pc) => (f.pc_to_idx[&pc], 1),
            Origin::Parameter(pc) => (f.pc_to_idx[&pc], 0),
        };
        let name = |v: Value| -> Result<u32, String> {
            let (i, k) = origin(v.origin);
            let step = flow.step(i);
            let list = if k == 0 {
                &step.live
            } else {
                &step.definitions
            };
            let rank = list
                .binary_search_by_key(&v.register, |&(r, _)| r)
                .map_err(|_| "reference value has no binding")?;
            Ok(offsets[i][k] + rank as u32)
        };
        for block in flow.blocks() {
            let start = block.range.start;
            let handler = f
                .handlers
                .iter()
                .any(|h| h.handler_pc as usize == f.insts[start].pc);
            let mut memory = [((base + start) as u32) << 1; 5];
            for i in block.range.clone() {
                let inst = &f.insts[i];
                let step = flow.step(i);
                let index = base + i;
                let op = &self.input.ops[index];
                let leader = if i == start {
                    1 + u32::from(handler)
                } else {
                    0
                };
                let (last, flag) = origin(step.after.order);
                let order = (((base + last) << 1) | flag) as u32;
                for (j, token) in memory.iter_mut().enumerate() {
                    if !step.before.unchanged(&step.after, 1 << j) {
                        *token = order;
                    }
                }
                let node = self.nodes[index];
                if node[..3] != offsets[i]
                    || node[3] != leader
                    || node[4] != order
                    || node[5..] != memory
                {
                    return Err(format!(
                        "fn#{} pc {}: bad SSA node or effects",
                        f.fn_id, inst.pc
                    ));
                }
                if leader != 0 {
                    for &(r, v) in &step.live {
                        let top = leader == 2 || (i == 0 && u16::from(r) >= f.meta.num_params);
                        self.slots
                            .push([r.into(), name(v)?, if top { ANY } else { 0 }]);
                    }
                }
                for &(r, v) in &step.definitions {
                    let forms = if op.callee == 0 && !matches!(inst.op, DecodedOp::Mov { .. }) {
                        self.input.graph.sites[index][3]
                    } else {
                        0
                    };
                    let id = name(v)?;
                    // Flow must put the *same* new name in the following
                    // live map, with no intervening block boundary.
                    let profile = &self.input.graph.locals;
                    if forms == ANY
                        && i + 1 < block.range.end
                        && id as usize == self.slots.len()
                        && let Ok(k) = profile
                            .binary_search_by_key(&(index as u32, u32::from(r)), |row| {
                                (row[0], row[1])
                            })
                        && profile[k][2] >= 512
                        && contracts::storage(profile[k][3]) != 0
                        && flow.step(i + 1).live.contains(&(r, v))
                    {
                        self.candidates.push((id as usize, profile[k][3]));
                    }
                    self.slots.push([r.into(), id, forms]);
                }
                let read = |r| name(step.input(r).ok_or("missing SSA input")?);
                let ret = match inst.op {
                    DecodedOp::Ret(r) => Some(read(r)?),
                    DecodedOp::RetUndef => Some(1),
                    _ => None,
                };
                if let Some(source) = ret {
                    self.links.push([source, f.fn_id + 2]);
                }
                if op.callee != 0 {
                    let call = CallSite::at(inst).ok_or("missing predicted call")?;
                    let target = &self.program.bodies[op.callee - 1];
                    for (k, r) in target.live_in[0].iter().enumerate() {
                        if u16::from(r) >= target.meta.num_params {
                            break;
                        }
                        let arg = call
                            .args
                            .get(r as usize)
                            .copied()
                            .map(read)
                            .transpose()?
                            .unwrap_or(1);
                        let param = self.starts[op.callee - 1] + k as u32;
                        self.entries
                            .push((self.links.len(), Entry::Parameter(index as u32)));
                        self.links.push([arg, param]);
                        self.params.push(param);
                    }
                    let dst = name(step.output(call.dst).ok_or("missing SSA call result")?)?;
                    self.entries
                        .push((self.links.len(), Entry::Result(index as u32)));
                    self.links.push([target.fn_id + 2, dst]);
                    self.results.push(dst);
                }
                if i + 1 == block.range.end {
                    for edge in &block.successors {
                        let first = offsets[f.pc_to_idx[&edge.target]][0];
                        // Use the independently verified fuel edge. A handler cannot
                        // be entered with an ordinary frame alone.
                        let reopen = edge.charge
                            && !f
                                .handlers
                                .iter()
                                .any(|h| h.handler_pc as usize == edge.target);
                        for (k, &(_, v)) in edge.arguments.iter().enumerate() {
                            if reopen {
                                self.entries.push((self.links.len(), Entry::Backedge));
                            }
                            self.links.push([name(v)?, first + k as u32]);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Counts, String> {
        if self.slots.len() != self.input.graph.slots || self.links.len() != self.input.graph.links
        {
            return Err("incorrect SSA graph size".into());
        }
        let (bindings, edges) = self.rest.split_at(self.slots.len() * BINDING);
        let mut needed =
            contracts::assumptions(self.program, self.input, &self.starts, &mut self.slots)?;
        let contracts = needed.iter().filter(|&&mask| mask != 0).count();
        let mut sources = vec![false; self.slots.len()];
        for &[src, _] in &self.links {
            sources[src as usize] = true;
        }
        let mut producers = 0;
        for (id, mask) in self.candidates {
            if self.input.demand || sources[id] {
                needed[id] = mask;
                self.slots[id][2] = mask;
                producers += 1;
            }
        }
        solve(&mut self.slots, &self.links, &needed);
        let mut checks = contracts::verify(
            &self.links,
            &self.entries,
            &self.slots,
            &needed,
            self.input.functions,
            edges.as_chunks::<4>().0,
        )?;
        checks.contracts = contracts;
        let mut native_names = 0;
        for (i, (ours, theirs)) in self
            .slots
            .iter()
            .zip(bindings.as_chunks::<BINDING>().0)
            .enumerate()
        {
            let storage = contracts::storage(self.slots[ours[1] as usize][2]);
            native_names += usize::from(ours[1] as usize == i && storage != 0);
            if ours[..] != theirs[..3] || needed[i] != theirs[3] || storage != theirs[4] {
                return Err(format!("bad SSA binding or forms at slot {i}"));
            }
        }
        let single = |r: &&u32| contracts::single(self.slots[**r as usize][2]);
        Ok(Counts {
            checks,
            producers,
            native_names,
            names: self
                .slots
                .iter()
                .enumerate()
                .filter(|(i, s)| s[1] as usize == *i)
                .count(),
            edges: self.links.len(),
            parameters: self.params.len(),
            single_parameters: self.params.iter().filter(single).count(),
            results: self.results.len(),
            single_results: self.results.iter().filter(single).count(),
        })
    }
}

// Propagate from roots with a work queue, independently of Laser S's
// repeated dense scans. A pure cycle without a source is unconstrained.
fn solve(slots: &mut [[u32; 3]], links: &[[u32; 2]], needed: &[u32]) {
    let mut heads = vec![u32::MAX; slots.len()];
    let mut next = Vec::with_capacity(links.len());
    for (i, &[src, _]) in links.iter().enumerate() {
        // Leave the selected seed intact even if other entry paths disagree.
        if needed[links[i][1] as usize] == 0 {
            next.push(std::mem::replace(&mut heads[src as usize], i as u32));
        } else {
            next.push(u32::MAX);
        }
    }
    let mut todo = VecDeque::new();
    for widen in [false, true] {
        for (i, slot) in slots.iter_mut().enumerate() {
            if slot[1] as usize != i {
                continue;
            }
            if widen && slot[2] == 0 {
                slot[2] = ANY;
                todo.push_back(i);
            } else if !widen && slot[2] != 0 {
                todo.push_back(i);
            }
        }
        while let Some(i) = todo.pop_front() {
            let mut link = heads[i];
            while link != u32::MAX {
                let dst = links[link as usize][1] as usize;
                let union = slots[i][2] | slots[dst][2];
                if slots[dst][2] != union {
                    slots[dst][2] = union;
                    todo.push_back(dst);
                }
                link = next[link as usize];
            }
        }
    }
}

#[cfg(test)]
#[test]
fn union_unconstrained_cycles_and_keep_copy_names() {
    // A -> B -> A with no root is unknown. The returned E joins
    // a grounded loop with one such cycle. A copy refers to E
    // without acquiring a new type seed.
    let mut entries = [
        [0, 0, ANY],
        [0, 1, UNDEFINED],
        [0, 2, 0],
        [0, 3, 0],
        [0, 4, 2],
        [0, 5, 0],
        [0, 6, 0],
        [1, 6, 0],
    ];
    let edges = [[2, 3], [3, 2], [4, 5], [5, 4], [1, 5], [5, 6], [3, 6]];
    solve(&mut entries, &edges, &[0; 8]);
    assert_eq!(
        entries.map(|x| x[2]),
        [
            ANY,
            UNDEFINED,
            ANY,
            ANY,
            2 | UNDEFINED,
            2 | UNDEFINED,
            ANY,
            0
        ]
    );
}
