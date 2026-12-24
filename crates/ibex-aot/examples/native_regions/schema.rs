//! @ref LLP 0037.000.001#compile-connected-regions — verified operands and space for the SSA experiment.
use crate::input::Op;
use ibex_aot::{
    PgoFeedback,
    analyze::{
        DecodedOp::{self, *},
        FuncAnalysis, op_normal_succs,
    },
    pgo_feedback::ValueFeedback as V,
    program::{CallSite, Effects, Program},
};

pub const HEADER: usize = 68;
pub const BINDING: usize = 5;
pub const ANY: u32 = 0x3fff;
pub const CLOSURE: u32 = 1 << 13;
pub const UNDEFINED: u32 = V::UNDEFINED as u32;

// Site tags shared by the adapter and ssa.lsrr. A fact about the
// original effect is separate from a successful guard in the load pass.
const BRANCH: u32 = 1;
pub const COPY: u32 = 2;
const ITER: u32 = 4;
const RETURN: u32 = 8;
const EFFECT: u32 = 16;

pub struct Schema {
    pub sites: Vec<[u32; 7]>,
    pub args: Vec<u32>,
    pub locals: Vec<[u32; 4]>,
    pub votes: Vec<[u32; 9]>,
    pub slots: usize,
    pub links: usize,
}

fn known(op: DecodedOp) -> u32 {
    match op {
        LoadZero(_) | LoadI8 { .. } | LoadI32 { .. } | LoadConstF64 { .. } => V::NUMBER as u32,
        LoadFalse(_) | LoadTrue(_) | StrictEq { .. } | StrictNeq { .. } | Not { .. } => {
            V::BOOL as u32
        }
        LoadStr { .. } | TypeOf { .. } => V::STRING as u32,
        LoadNull(_) => V::NULL as u32,
        LoadUndef(_) => UNDEFINED,
        NewObject { .. } | NewObjectWithBuffer { .. } => V::PLAIN as u32,
        NewArray { .. } | NewArrayWithBuffer { .. } | NewRestArray { .. } => V::ARRAY as u32,
        NewCell { .. } => V::CELL as u32,
        NewClosure { .. } | NewClosure1 { .. } => CLOSURE,
        _ => ANY,
    }
}

fn hypothesis(op: DecodedOp, hint: Option<&V>) -> u32 {
    // Guard the actual result after a successful value-producing operation.
    // Mixed types, general objects and missing observations give no form.
    let k = known(op);
    if k != ANY
        || !matches!(
            op,
            GetById { .. }
                | GetLength { .. }
                | GetByVal { .. }
                | GetByIdx { .. }
                | LoadCell { .. }
                | Add { .. }
                | Sub { .. }
                | Mul { .. }
                | Div { .. }
                | Mod { .. }
                | Neg { .. }
                | AddN { .. }
                | SubN { .. }
                | MulN { .. }
                | DivN { .. }
        )
    {
        return k;
    }
    let observed = hint.map_or(0, |p| p.result);
    if observed != 0 && observed & !(V::SMI | V::NUMBER) == 0 {
        return V::NUMBER as u32;
    }
    match observed {
        V::BOOL | V::STRING | V::PLAIN | V::ARRAY | V::TYPED | V::NULL | V::UNDEFINED => {
            observed as u32
        }
        _ => ANY,
    }
}

// Repeated uses inside a block refer directly to the defining name.
// Flow::blocks independently determines the expected output offsets.
pub fn parameters(f: &FuncAnalysis, i: usize) -> usize {
    if i == 0
        || f.cfg_label_pcs.contains(&f.insts[i].pc)
        || f.insts[i - 1].op.jump_target().is_some()
        || matches!(
            f.insts[i - 1].op,
            Ret(_) | RetUndef | Throw(_) | ThrowError { .. }
        )
    {
        f.live_in[i].iter().count()
    } else {
        0
    }
}

impl Schema {
    pub fn from_program(
        p: &Program,
        ops: &[Op],
        feedback: Option<&PgoFeedback>,
    ) -> Result<Self, String> {
        const MAX: usize = 1 << 24;
        let mut graph = Self {
            sites: vec![[0; 7]],
            args: vec![],
            locals: vec![],
            votes: vec![],
            slots: p.bodies.len() + 2,
            links: 0,
        };
        for f in &p.bodies {
            for (i, inst) in f.insts.iter().enumerate() {
                let op = inst.op;
                let info = &ops[graph.sites.len()];
                let impact = Effects::of(inst).0;
                let branch = op.jump_target().is_some();
                let (mut tags, operand) = match op {
                    Mov { src, .. } => (COPY, src as u32),
                    IterNext { dst, .. } => (ITER, dst as u32),
                    Ret(r) => (RETURN, r as u32),
                    RetUndef => (RETURN, 256),
                    _ => (0, 0),
                };
                if branch {
                    tags |= BRANCH;
                }
                if impact != Effects::default() {
                    tags |= EFFECT;
                }
                let hint = feedback.and_then(|u| u.values.get(&(f.fn_id, inst.pc as u32)));
                let first = graph.args.len();
                graph.slots += parameters(f, i)
                    + info.defs.iter().count()
                    + usize::from(matches!(op, IterNext { .. }));
                for j in op_normal_succs(op, i, f.insts.len(), &f.pc_to_idx)
                    .into_iter()
                    .flatten()
                {
                    if branch || f.cfg_label_pcs.contains(&f.insts[j].pc) {
                        graph.links += f.live_in[j].iter().count();
                    }
                }
                if matches!(op, Ret(_) | RetUndef) {
                    graph.links += 1;
                }
                if info.callee != 0 {
                    let site = CallSite::at(inst).ok_or("callee at non-call")?;
                    graph.args.extend(site.args.into_iter().map(u32::from));
                    let target = &p.bodies[info.callee - 1];
                    graph.links += 1 + target.live_in[0]
                        .iter()
                        .filter(|&r| u16::from(r) < target.meta.num_params)
                        .count();
                }
                if graph.slots > MAX || graph.links > MAX || graph.args.len() > MAX {
                    return Err("SSA trial exceeds buffer limits".into());
                }
                graph.sites.push([
                    tags,
                    operand,
                    impact.writes as u32,
                    hypothesis(op, hint),
                    f.meta.num_params as u32,
                    first as u32,
                    graph.args.len() as u32,
                ]);
            }
        }
        Ok(graph)
    }
    pub fn words(&self) -> usize {
        self.sites.len() * 10 + self.slots * BINDING + self.links * 4
    }
}
