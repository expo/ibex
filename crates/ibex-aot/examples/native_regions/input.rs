//! @ref LLP 0037.000.001#use-laser-s-for-the-optimizer-and-recovery-planner — verified inputs to a private offline experiment.
use super::schema::{HEADER, Schema};
use ibex_aot::analyze::{DecodedOp::*, RegSet, op_normal_succs, op_use_def};
use ibex_aot::program::{CallSite, Effects, Locations, Program};
use ibex_bc::{FUNC_FLAG_ASYNC, FUNC_FLAG_CLASS_CTOR, FUNC_FLAG_GENERATOR};
use sha2::{Digest, Sha256};

pub const CALL: u32 = 1;
pub const ENTRY: u32 = 2;
const LOOKUP: u32 = 4;
const CAP: usize = 1 << 20;

#[derive(Default)]
pub struct Op {
    pub owner: usize,
    pub pc: usize,
    pub next: [usize; 2],
    pub handlers: std::ops::Range<usize>,
    pub callee: usize,
    pub writes: u8,
    pub reads: u8,
    pub base: u8,
    pub key: u16,
    pub dst: u8,
    pub flags: u32,
    pub uses: RegSet,
    pub defs: RegSet,
}

pub struct Input {
    pub ops: Vec<Op>,
    pub handlers: Vec<(usize, u16)>,
    pub functions: usize,
    pub graph: Schema,
    pub demand: bool,
}

impl Input {
    pub fn from_program(
        program: &Program,
        profile: Option<&ibex_aot::PgoFeedback>,
    ) -> Result<Self, String> {
        let mut ops = vec![Op::default()];
        let mut handlers = Vec::new();
        for (f, summary) in program.bodies.iter().zip(&program.functions) {
            let base = ops.len();
            if f.insts.is_empty() || f.insts.len() > CAP - base {
                return Err(format!("fn#{} exceeds trial limits or is empty", f.fn_id));
            }
            let mut targets = vec![0; f.insts.len()];
            for edge in &summary.calls {
                if let Some(p) = edge.prediction {
                    let target = p.id() as usize;
                    let flags = program.bodies[target].meta.flags;
                    if flags & (FUNC_FLAG_ASYNC | FUNC_FLAG_GENERATOR | FUNC_FLAG_CLASS_CTOR) == 0 {
                        targets[edge.index] = target + 1;
                    }
                }
            }
            for (i, inst) in f.insts.iter().enumerate() {
                let next = op_normal_succs(inst.op, i, f.insts.len(), &f.pc_to_idx)
                    .map(|n| n.map_or(0, |n| base + n));
                let first = handlers.len();
                for h in &f.handlers {
                    if (h.try_start..h.try_end).contains(&(inst.pc as u32)) {
                        if handlers.len() == CAP {
                            return Err("too many exception edges for this trial".into());
                        }
                        let target = f
                            .pc_to_idx
                            .get(&(h.handler_pc as usize))
                            .ok_or("handler outside verified instruction stream")?;
                        handlers.push((base + target, h.exc_reg));
                    }
                }
                // A proposal is conditional on a live own-data check for each
                // GetById and a closure guard for each predicted call.
                // Misses discard the proposal, including in nested callees.
                let (reads, receiver, key, dst) = match inst.op {
                    GetById { obj, atom, dst, .. } => {
                        (Locations::FIELDS | Locations::PROTOTYPES, obj, atom, dst)
                    }
                    LoadCell { cell, dst } => (Locations::CAPTURES, cell, 0, dst),
                    _ => (0, 0, 0, 0),
                };
                // @ref LLP 0037.000.001#15-check-method-targets-after-lookup — retain getter effects.
                // A prediction on a method applies only to the actual
                // function after property resolution. Keep all lookup
                // effects even for a callee with an empty write set.
                let (receiver, key, lookup) = match inst.op {
                    CallProp0 { obj, atom, .. }
                    | CallProp1 { obj, atom, .. }
                    | CallProp2 { obj, atom, .. } => (obj, atom, LOOKUP),
                    _ => (receiver, key, 0),
                };
                let writes = if reads != 0 || (targets[i] != 0 && lookup == 0) {
                    0
                } else {
                    Effects::of(inst).0.writes
                };
                let (uses, defs) = op_use_def(inst.op, f.meta.num_regs);
                let call = match inst.op {
                    GetById { dst, .. } | GetLength { dst, .. } => Some(dst),
                    _ => CallSite::at(inst).map(|site| site.dst),
                };
                ops.push(Op {
                    owner: f.fn_id as usize + 1,
                    pc: inst.pc,
                    next,
                    handlers: first..handlers.len(),
                    callee: targets[i],
                    writes,
                    reads,
                    base: receiver,
                    key,
                    dst: call.unwrap_or(dst),
                    flags: lookup
                        | (u32::from(call.is_some()) * CALL)
                        | (u32::from(i == 0) * ENTRY),
                    uses,
                    defs,
                });
            }
        }
        let graph = Schema::from_program(program, &ops, profile)?;
        Ok(Self {
            graph,
            demand: false,
            ops,
            handlers,
            functions: program.bodies.len() + 1,
        })
    }

    // No transmuted Rust layouts. Operation, function and successor zero
    // are reserved. Handler lists instead use ordinary half-open ranges.
    pub fn encode(&self, ibc: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let counts = [
            if self.demand { 0x08525849 } else { 0x07525849 },
            self.ops.len(),
            self.handlers.len(),
            self.functions,
            self.graph.args.len(),
            self.graph.slots,
            self.graph.links,
            self.graph.votes.len(),
            self.graph.locals.len(),
        ];
        for n in counts {
            bytes.extend((n as u32).to_le_bytes());
        }
        bytes.resize(HEADER, 0);
        for op in &self.ops {
            for n in [
                op.owner,
                op.pc,
                op.next[0],
                op.next[1],
                op.handlers.start,
                op.handlers.end,
                op.callee,
                op.writes as usize,
                op.reads as usize,
                op.base as usize,
                op.key as usize,
                op.dst as usize,
                op.flags as usize,
            ] {
                bytes.extend((n as u32).to_le_bytes());
            }
            for regs in [op.uses, op.defs] {
                for word in regs.words() {
                    bytes.extend(word.to_le_bytes());
                }
            }
        }
        for &(to, reg) in &self.handlers {
            bytes.extend((to as u32).to_le_bytes());
            bytes.extend(u32::from(reg).to_le_bytes());
        }
        for &word in self
            .graph
            .sites
            .iter()
            .flatten()
            .chain(self.graph.args.iter())
            .chain(self.graph.locals.iter().flatten())
            .chain(self.graph.votes.iter().flatten())
        {
            bytes.extend(word.to_le_bytes());
        }
        let hash = Sha256::new()
            .chain_update(Sha256::digest(ibc))
            .chain_update(&bytes)
            .finalize();
        bytes[36..HEADER].copy_from_slice(&hash);
        bytes
    }
}
