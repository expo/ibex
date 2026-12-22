//! @ref LLP 0037.000.000#4 — VM-slot assignment for recovery across calls.
//!
//! x19 VM, x20 physical activation, x21 current cage, x22 VM slots,
//! x23 output, x24 metadata. x0..x17 are scratch. No native pointer
//! survives a suspension. Keep no unrooted guest references across a call.
use super::*;
use ibex_aot::analyze::{DecodedOp as Op, Inst};
use ibex_aot::program::flow::{Checkpoint, Flow, FrameState, Phase};
use ibex_aot::program::{CallSite, Program};
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};

mod calls;
mod dynamic;
mod link;
mod numeric;
mod ops;
mod region;
mod scalar;

const SLOTS: u32 = 22;
const META: u32 = 24;
const RESULT: u32 = 0;
const ARGS: u32 = 8;
const SAVED_OUT: u32 = 72;
const SAVED_LR: u32 = 80;
const SPACE: u32 = 144; // result, arguments, saved output, LR and d8..d13
const _: () = assert!(SIZE_CALL_FRAME == 64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Frames,
    Inline,
    Private,
    Scalar,
    Verify,
    Regions,
    Linked,
    Dynamic,
    Joined,
}

impl Mode {
    fn regions(self) -> bool {
        matches!(self, Self::Regions | Self::Linked) || self.dynamic()
    }

    fn dynamic(self) -> bool {
        matches!(self, Self::Dynamic | Self::Joined)
    }
}

pub struct Image {
    pub code: CompiledCode,
    pub checkpoints: usize,
    pub inlined: Vec<(usize, u32)>,
    pub private: Vec<(usize, u32, bool)>,
    pub forwarded: usize,
    pub stops: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct Refusal {
    pub pc: usize,
    pub reason: &'static str,
}

type Result<T> = std::result::Result<T, Refusal>;

fn reject(pc: usize, reason: &'static str) -> Refusal {
    Refusal { pc, reason }
}

/// Hold the verified module and its graph together. A caller cannot pair
/// an old set of recovery maps with a replacement module's constants.
pub struct Unit<'v, 'm> {
    view: &'v ModuleView<'m>,
    graph: Program,
}

impl<'v, 'm> Unit<'v, 'm> {
    pub fn new(
        view: &'v ModuleView<'m>,
        feedback: Option<&ibex_aot::PgoFeedback>,
    ) -> std::result::Result<Self, String> {
        Ok(Self {
            view,
            graph: Program::analyze(view, feedback)?,
        })
    }

    pub fn graph(&self) -> &Program {
        &self.graph
    }

    pub fn opcode(&self, id: u32, pc: usize) -> Option<ibex_bc::Opcode> {
        let meta = self.view.function_meta(id)?;
        let code = self.view.function_code(&meta)?;
        ibex_bc::Opcode::from_u8(*code.get(pc)?)
    }

    pub fn emit(&self, id: u32, mode: Mode) -> Result<Image> {
        emit(self.view, &self.graph, id, mode).or_else(|error| {
            if mode == Mode::Frames {
                Err(error)
            } else {
                // Never lose a frame-only body to a larger specialization.
                emit(self.view, &self.graph, id, Mode::Frames)
            }
        })
    }
}

fn verified<'p>(view: &ModuleView<'_>, program: &'p Program, id: u32) -> Result<Flow<'p>> {
    if id == view.header.entry_func {
        return Err(reject(0, "module entry"));
    }
    let f = program
        .bodies
        .get(id as usize)
        .ok_or(reject(0, "missing function"))?;
    if !f.handlers.is_empty() {
        return Err(reject(0, "protected body"));
    }
    if f.meta.flags & !(ibex_bc::FUNC_FLAG_NO_PROTOTYPE | ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR) != 0 {
        return Err(reject(0, "special entry"));
    }
    if f.insts.len() > 2048 {
        return Err(reject(0, "body size"));
    }
    Flow::new(program, id)
        .filter(Flow::verify)
        .ok_or(reject(0, "SSA verification"))
}

fn emit(view: &ModuleView<'_>, program: &Program, id: u32, mode: Mode) -> Result<Image> {
    let flow = verified(view, program, id)?;
    let mut buf = CodeBuf::new();
    let done = buf.new_label();
    let mut m = Lower {
        a: Arm64Asm::new(&mut buf),
        done,
        checkpoints: 0,
        exits: 0,
        callers: &[],
        stops: vec![],
        mode,
        scalars: scalar::Scalars::assign(mode, view, &flow, 8),
        inner_reads: 0,
    };
    let mut links = link::select(view, program, id, mode, m.a.buf);
    m.enter(id);
    let reached = m.body(view, &flow, &links)?;
    links.retain(|i, _| reached.contains(i));
    m.leave();
    m.private_entries(view, &flow, &links)?;
    let (exits, checkpoints) = (m.exits, m.checkpoints);
    let forwarded = m.inner_reads + m.scalars.count();
    let stops = m.stops;
    let (bytes, hot_len) = buf
        .finish()
        .map_err(|_| reject(0, "machine branch reach"))?;
    Ok(Image {
        code: CompiledCode {
            arch: TargetArch::Aarch64,
            fn_id: id,
            bytes,
            hot_len,
            num_root_slots: 0,
            deopt_stubs: exits,
            #[cfg(not(feature = "jit"))]
            block_calls: vec![],
            #[cfg(not(feature = "jit"))]
            block_ranges: vec![],
        },
        checkpoints,
        forwarded,
        stops,
        inlined: links
            .iter()
            .filter(|(_, child)| child.entry.is_none())
            .map(|(&i, child)| (flow.body().insts[i].pc, child.flow.body().fn_id))
            .collect(),
        private: links
            .iter()
            .filter(|(_, child)| child.entry.is_some())
            .map(|(&i, child)| {
                (
                    flow.body().insts[i].pc,
                    child.flow.body().fn_id,
                    child.numeric,
                )
            })
            .collect(),
    })
}

struct Lower<'a> {
    a: Arm64Asm<'a>,
    done: Label,
    checkpoints: usize,
    exits: usize,
    callers: &'a [link::Caller<'a>],
    scalars: scalar::Scalars,
    inner_reads: usize,
    stops: Vec<u32>,
    mode: Mode,
}

impl Lower<'_> {
    fn enter(&mut self, id: u32) {
        let a = &mut self.a;
        for (x, y) in [(19, 20), (21, 22), (23, 24), (X_FP_REG, X_LR)] {
            a.stp_x_pre(x, y, X_SP, -16);
        }
        a.add_x_imm(X_FP_REG, X_SP, 0);
        a.sub_x_imm(X_SP, X_SP, SPACE);
        self.scalars.save(a);
        a.mov_x(X_VM, 0);
        a.mov_x(X_FP, 1);
        a.mov_x(X_OUT, 2);
        self.reload(id);
    }

    fn leave(&mut self) {
        let a = &mut self.a;
        a.buf.bind(self.done);
        self.scalars.restore(a);
        a.add_x_imm(X_SP, X_SP, SPACE);
        for (x, y) in [(X_FP_REG, X_LR), (23, 24), (21, 22), (19, 20)] {
            a.ldp_x_post(x, y, X_SP, 16);
        }
        a.ret();
    }

    fn reload(&mut self, id: u32) {
        let a = &mut self.a;
        a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
        a.ldr_x(SLOTS, X_FP, FP_OFF_REGS as u32);
        a.ldr_x(META, X_VM, VM_OFF_FUNCS as u32);
        a.add_x_offset(META, META, 9, id * SIZE_FUNC_EXEC_META as u32);
    }

    fn load(&mut self, to: u32, reg: u8) {
        self.a.ldr_x(to, SLOTS, u32::from(reg) * 8);
    }

    fn store(&mut self, dst: u8, from: u32) {
        self.a.str_x(from, SLOTS, u32::from(dst) * 8);
    }

    fn helper(&mut self, helper: JitHelperId) {
        self.a.ldr_x(16, X_VM, VM_OFF_JIT_HELPERS as u32);
        self.a.ldr_x(16, 16, helper as u32 * 8);
        self.a.blr(16);
    }

    fn publish(&mut self, pc: usize) {
        self.a.ldr_x(10, META, FM_OFF_CODE as u32);
        self.a.add_x_offset(10, 10, 11, pc as u32);
        self.a.str_x(10, X_VM, VM_OFF_CUR_IP as u32);
        self.a.str_x(X_FP, X_VM, VM_OFF_FP as u32);
    }

    fn checkpoint(&mut self, flow: &Flow<'_>, index: usize, phase: Phase) -> Result<FrameState> {
        let at = Checkpoint { index, phase };
        let pc = flow.body().insts[index].pc;
        let map = flow.frame(at).ok_or(reject(pc, "missing frame"))?;
        if !flow.check_frame(at, &map) || !map.roots.iter().eq(map.slots.iter().map(|x| x.0)) {
            return Err(reject(pc, "missing root or invalid continuation"));
        }
        for caller in self.callers {
            if !caller.flow.check_child(
                caller.index,
                &caller.pending,
                caller.target,
                flow,
                at,
                &map,
            ) {
                return Err(reject(pc, "invalid call chain"));
            }
        }
        self.checkpoints += 1;
        Ok(map)
    }

    // A guard runs before any visible effect at the instruction. A child
    // that has already run cannot return to this stub.
    fn retry(&mut self, flow: &Flow<'_>, index: usize) -> Result<Label> {
        let map = self.checkpoint(flow, index, Phase::Before)?;
        let label = self.a.buf.new_label();
        self.a.buf.set_section(Section::Far);
        self.a.buf.bind(label);
        self.a.mov_x(0, X_VM);
        self.a.mov_x(1, X_FP);
        self.a.mov_imm64(2, map.resume as u64);
        self.a.mov_x(3, X_OUT);
        self.helper(JitHelperId::DeoptToInterp);
        self.a.b(self.done);
        self.a.buf.set_section(Section::Hot);
        self.exits += 1;
        Ok(label)
    }

    fn body(
        &mut self,
        view: &ModuleView<'_>,
        flow: &Flow<'_>,
        links: &link::Links<'_>,
    ) -> Result<BTreeSet<usize>> {
        // Visit only successors of a fully lowered block. A cold exit can
        // make a whole chain unreachable, including predicted call sites.
        let mut labels = BTreeMap::new();
        let mut blocks = BTreeMap::new();
        for block in flow.blocks() {
            let pc = flow.body().insts[block.range.start].pc;
            labels.insert(pc, self.a.buf.new_label());
            blocks.insert(pc, block);
        }
        let mut pending = vec![0];
        let mut reached = BTreeSet::new();
        'blocks: while let Some(pc) = pending.pop() {
            let Some(block) = blocks.remove(&pc) else {
                continue;
            };
            self.a.buf.bind(labels[&pc]);
            for i in block.range.clone() {
                let inst = &flow.body().insts[i];
                let lowered = if let Some(site) = CallSite::at(inst) {
                    self.invoke(view, flow, i, &site, links.get(&i))
                } else if let Some(target) = inst.op.jump_target() {
                    self.branch(flow, i, labels[&target], target)
                } else {
                    self.operation(view, flow, i)
                };
                if let Err(error) = lowered {
                    // A missing opcode ends just this path. Never recover
                    // from a verification failure or skip a handler.
                    if !self.mode.regions()
                        || i == 0
                        || !matches!(
                            error.reason,
                            "unsupported operation" | "unsupported branch" | "call shape"
                        )
                    {
                        return Err(error);
                    }
                    let end = self.retry(flow, i)?;
                    self.stops.push(inst.pc as u32);
                    self.a.b(end);
                    continue 'blocks;
                }
                if links.contains_key(&i) {
                    reached.insert(i);
                }
            }
            // op_normal_succs orders the branch first and fallthrough
            // last. Emit the latter next, or jump to it if already bound.
            for edge in &block.successors {
                if blocks.contains_key(&edge.target) {
                    pending.push(edge.target);
                } else if flow.body().insts.get(block.range.end).map(|inst| inst.pc)
                    == Some(edge.target)
                {
                    self.a.b(labels[&edge.target]);
                }
            }
        }
        Ok(reached)
    }
}
