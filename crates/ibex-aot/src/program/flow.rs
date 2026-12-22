//! @ref LLP 0037.000.000#3 — bytecode SSA for whole-program AOT regions.
//!
//! Use bytecode liveness on the complete function. A block parameter names
//! each live-in value, including the ones needed only by an exception handler.
//! Each incoming edge supplies the arguments in register order. The first
//! lowering uses a VM register as the common location for every block argument.
use crate::analyze::{DecodedOp, FuncAnalysis, RegSet, op_normal_succs, op_use_def};
use crate::program::{Effects, Program};
use std::collections::BTreeSet;
use std::ops::Range;

mod available;
pub(crate) use available::Reload;
mod fields;
mod origins;
pub use fields::Field;
mod recovery;
pub use recovery::{Call, Checkpoint, FrameState, Phase};

/// A parameter and an operation at the same bytecode PC have different names.
/// Names are local to a particular function and inlined activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Parameter(usize),
    Operation(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub origin: Origin,
    pub register: u8,
}

/// Last committed effect and the producer of each memory version. A join
/// initially drops every incoming memory proof, even when all inputs match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub order: Origin,
    memory: [Origin; 5],
}

impl State {
    fn entry(pc: usize) -> Self {
        let order = Origin::Parameter(pc);
        Self {
            order,
            memory: [order; 5],
        }
    }

    fn advance(mut self, pc: usize, effects: Effects) -> Self {
        if effects != Effects::default() {
            self.order = Origin::Operation(pc);
            for (i, version) in self.memory.iter_mut().enumerate() {
                if effects.writes & (1 << i) != 0 {
                    *version = self.order;
                }
            }
        }
        self
    }

    pub fn unchanged(&self, other: &Self, locations: u8) -> bool {
        self.memory
            .iter()
            .zip(other.memory)
            .enumerate()
            .all(|(i, (a, b))| locations & (1 << i) == 0 || *a == b)
    }
}

#[derive(Debug)]
pub struct Step {
    pub before: State,
    pub after: State,
    /// Includes every input and live-through value. A write can replace the
    /// destination on normal completion and retain its old value on a throw.
    pub live: Vec<(u8, Value)>,
    pub definitions: Vec<(u8, Value)>,
}

impl Step {
    pub fn input(&self, reg: u8) -> Option<Value> {
        lookup(&self.live, reg)
    }

    pub fn output(&self, reg: u8) -> Option<Value> {
        lookup(&self.definitions, reg).or_else(|| self.input(reg))
    }
}

fn lookup(bindings: &[(u8, Value)], reg: u8) -> Option<Value> {
    bindings
        .binary_search_by_key(&reg, |&(r, _)| r)
        .ok()
        .map(|i| bindings[i].1)
}

#[derive(Debug)]
pub struct Transfer {
    pub target: usize,
    pub arguments: Vec<(u8, Value)>,
    pub state: State,
    pub charge: bool,
}

#[derive(Debug)]
pub struct Block {
    pub range: Range<usize>,
    pub successors: Vec<Transfer>,
}

pub struct Flow<'a> {
    digest: u64,
    body: &'a FuncAnalysis,
    steps: Vec<Step>,
    blocks: Vec<Block>,
}

fn values(regs: RegSet, mut get: impl FnMut(u8) -> Option<Value>) -> Option<Vec<(u8, Value)>> {
    regs.iter().map(|r| Some((r, get(r)?))).collect()
}

impl<'a> Flow<'a> {
    pub fn new(program: &'a Program, id: u32) -> Option<Self> {
        let body = program.bodies.get(id as usize)?;
        if body.fn_id != id || body.insts.is_empty() {
            return None;
        }
        let n = body.insts.len();
        let mut leaders = BTreeSet::from([0, n]);
        for pc in &body.cfg_label_pcs {
            leaders.insert(*body.pc_to_idx.get(pc)?);
        }
        for (i, inst) in body.insts.iter().enumerate() {
            if inst.op.jump_target().is_some()
                || matches!(
                    inst.op,
                    DecodedOp::Ret(_)
                        | DecodedOp::RetUndef
                        | DecodedOp::Throw(_)
                        | DecodedOp::ThrowError { .. }
                )
            {
                leaders.insert(i + 1);
            }
        }
        let mut steps = Vec::with_capacity(n);
        let mut blocks = Vec::with_capacity(leaders.len());
        let mut first = 0;
        for end in leaders.into_iter().skip(1) {
            let pc = body.insts[first].pc;
            let mut state = State::entry(pc);
            let mut current = [None; 256];
            for r in body.live_in[first].iter() {
                current[r as usize] = Some(Value {
                    origin: Origin::Parameter(pc),
                    register: r,
                });
            }
            for i in first..end {
                let inst = &body.insts[i];
                let (uses, mut defs) = op_use_def(inst.op, body.meta.num_regs);
                if !uses.difference(body.live_in[i]).is_empty() {
                    return None;
                }
                let live = values(body.live_in[i], |r| current[r as usize])?;
                // IterNext writes only on its non-done edge. Liveness
                // deliberately includes the old destination as an input.
                if let DecodedOp::IterNext { dst, .. } = inst.op {
                    defs.insert(dst);
                }
                let definitions = values(defs, |r| match inst.op {
                    DecodedOp::Mov { src, .. } => current[src as usize],
                    _ => Some(Value {
                        origin: Origin::Operation(inst.pc),
                        register: r,
                    }),
                })?;
                for &(r, value) in &definitions {
                    current[r as usize] = Some(value);
                }
                let before = state;
                state = state.advance(inst.pc, Effects::of(inst).0);
                steps.push(Step {
                    live,
                    definitions,
                    before,
                    after: state,
                });
            }
            let i = end - 1;
            let inst = &body.insts[i];
            let mut successors = Vec::new();
            let edges = op_normal_succs(inst.op, i, n, &body.pc_to_idx);
            for (arm, &next) in edges.iter().enumerate() {
                let Some(next) = next else { continue };
                let target = body.insts[next].pc;
                let arguments = values(body.live_in[next], |r| {
                    if arm == 0 && matches!(inst.op, DecodedOp::IterNext { dst, .. } if dst == r) {
                        steps[i].input(r)
                    } else {
                        steps[i].output(r)
                    }
                })?;
                successors.push(Transfer {
                    target,
                    arguments,
                    state,
                    charge: target <= inst.pc,
                });
            }
            blocks.push(Block {
                range: first..end,
                successors,
            });
            first = end;
        }
        Some(Self {
            digest: program.digest,
            body,
            steps,
            blocks,
        })
    }

    pub fn body(&self) -> &'a FuncAnalysis {
        self.body
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn step(&self, index: usize) -> &Step {
        &self.steps[index]
    }

    /// Validate control-flow edges, def-use order and effect dependencies.
    /// No instruction can use a name from another block without a parameter.
    pub fn verify(&self) -> bool {
        let mut next = 0;
        for block in &self.blocks {
            let first = block.range.start;
            if first != next || block.range.is_empty() || block.range.end > self.steps.len() {
                return false;
            }
            let pc = self.body.insts[first].pc;
            let mut names = [None; 256];
            let mut state = State::entry(pc);
            for r in self.body.live_in[first].iter() {
                names[r as usize] = Some(Value {
                    origin: Origin::Parameter(pc),
                    register: r,
                });
            }
            for i in block.range.clone() {
                let step = self.step(i);
                let inst = &self.body.insts[i];
                let expect = values(self.body.live_in[i], |r| names[r as usize]);
                if Some(&step.live) != expect.as_ref() || step.before != state {
                    return false;
                }
                let (_, mut defs) = op_use_def(inst.op, self.body.meta.num_regs);
                if let DecodedOp::IterNext { dst, .. } = inst.op {
                    defs.insert(dst);
                }
                if !defs.iter().eq(step.definitions.iter().map(|x| x.0)) {
                    return false;
                }
                for &(r, value) in &step.definitions {
                    let need = match inst.op {
                        DecodedOp::Mov { src, .. } => step.input(src),
                        _ => Some(Value {
                            origin: Origin::Operation(inst.pc),
                            register: r,
                        }),
                    };
                    if need != Some(value) {
                        return false;
                    }
                    names[r as usize] = Some(value);
                }
                state = state.advance(inst.pc, Effects::of(inst).0);
                if state != step.after {
                    return false;
                }
            }
            next = block.range.end;
            let i = next - 1;
            let inst = &self.body.insts[i];
            let edges = op_normal_succs(inst.op, i, self.steps.len(), &self.body.pc_to_idx);
            if block.successors.len() != edges.iter().flatten().count() {
                return false;
            }
            for (target, edge) in edges.into_iter().flatten().zip(&block.successors) {
                if edge.target != self.body.insts[target].pc
                    || edge.state != state
                    || edge.charge != (edge.target <= inst.pc)
                    || !self.body.live_in[target]
                        .iter()
                        .eq(edge.arguments.iter().map(|a| a.0))
                {
                    return false;
                }
                for &(reg, v) in &edge.arguments {
                    let old = matches!(inst.op, DecodedOp::IterNext { dst, target, .. }
                        if dst == reg && target == edge.target);
                    if Some(v)
                        != if old {
                            self.step(i).input(reg)
                        } else {
                            names[reg as usize]
                        }
                    {
                        return false;
                    }
                }
            }
        }
        next == self.body.insts.len()
    }
}

#[cfg(test)]
mod tests;
