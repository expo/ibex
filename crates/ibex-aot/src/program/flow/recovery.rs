//! @ref LLP 0037.000.000#4 — pending results belong to the VM, never to a
//! native stack address. Physical VM frames already own closure, this,
//! argument count and all argument slots. Fuel is in VmState at publication.
use super::{Flow, RegSet, State, Value};
use crate::program::CallSite;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing at the operation has committed. Safe to retry it.
    Before,
    /// The child has entered, owns the result destination and may suspend.
    Pending,
    /// The result is in its bytecode slot. Resume past the call.
    Returned,
    /// The backedge and its charge have committed.
    Backedge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub site: CallSite,
    pub return_pc: usize,
    /// The property was resolved to an accessor, without invoking it.
    pub getter: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    pub index: usize,
    pub phase: Phase,
}

/// One logical activation. Repeated arguments name the same rooted value.
/// No VM pointers, movable heap addresses or native PCs in the recipes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameState {
    pub digest: u64,
    pub function: u32,
    pub checkpoint: Checkpoint,
    pub pc: usize,
    /// For Pending, saved_ip in the child. The VM must first supply the
    /// destination or unwind through pc in the original handler table.
    pub resume: usize,
    pub call: Option<Call>,
    pub committed: State,
    pub slots: Vec<(u8, Value)>,
    pub roots: RegSet,
}

impl Flow<'_> {
    pub fn frame(&self, checkpoint: Checkpoint) -> Option<FrameState> {
        let Checkpoint { index, phase } = checkpoint;
        let inst = self.body.insts.get(index)?;
        let step = self.step(index);
        let post = inst.pc + inst.len;
        let call = if let super::DecodedOp::GetById { dst, obj, .. }
        | super::DecodedOp::GetLength { dst, obj } = inst.op
        {
            Some(Call {
                site: CallSite {
                    dst,
                    receiver: Some(obj),
                    target: None,
                    args: vec![],
                    lookup: None,
                },
                return_pc: post,
                getter: true,
            })
        } else {
            CallSite::at(inst).map(|site| Call {
                site,
                return_pc: post,
                getter: false,
            })
        };
        let (resume, roots, committed, complete) = match phase {
            Phase::Before => (inst.pc, self.body.live_in[index], step.before, false),
            Phase::Pending => {
                call.as_ref()?;
                // Keep the pre-call value of a reused destination when the
                // enclosing handler can still observe it on a throw.
                (post, self.body.live_after[index], step.before, false)
            }
            Phase::Returned => {
                call.as_ref()?;
                let next = *self.body.pc_to_idx.get(&post)?;
                (post, self.body.live_in[next], step.after, true)
            }
            Phase::Backedge => {
                let target = inst.op.jump_target().filter(|&t| t <= inst.pc)?;
                let next = *self.body.pc_to_idx.get(&target)?;
                (target, self.body.live_in[next], step.after, true)
            }
        };
        let slots = super::values(roots, |r| {
            if complete && !matches!(inst.op, super::DecodedOp::IterNext { .. }) {
                step.output(r)
            } else {
                step.input(r)
            }
        })?;
        Some(FrameState {
            digest: self.digest,
            function: self.body.fn_id,
            checkpoint,
            pc: inst.pc,
            resume,
            call,
            committed,
            slots,
            roots,
        })
    }

    /// The expected position and phase come from the instruction being
    /// emitted, independently of the (possibly rewritten) recovery map.
    /// The initial location assignment is all tagged bytecode slots.
    pub fn check_frame(&self, at: Checkpoint, frame: &FrameState) -> bool {
        self.frame(at).as_ref() == Some(frame)
    }

    /// Check a physical inline edge before publishing either activation.
    /// The actual closure, space, fuel and module are checked again at runtime.
    pub fn check_child(
        &self,
        index: usize,
        parent: &FrameState,
        target: u32,
        child: &Flow<'_>,
        at: Checkpoint,
        inner: &FrameState,
    ) -> bool {
        self.digest == child.digest
            && self.check_frame(
                Checkpoint {
                    index,
                    phase: Phase::Pending,
                },
                parent,
            )
            && child.body.fn_id == target
            && child.check_frame(at, inner)
    }
}
