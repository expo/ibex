//! @ref LLP 0037.000#242 — hold values only within one activation of
//! a checked loop. A side exit discards the entire proof.
use super::*;
use crate::analyze::{FuncAnalysis, op_normal_succs, op_use_def};
use crate::program::{Effects, Locations};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Policy {
    #[default]
    Off,
    Stack,
    Reuse,
    Check,
}

impl Policy {
    pub fn for_level(level: Level) -> Self {
        if level < Level::Dense {
            return Self::Off;
        }
        match std::env::var("IBEX_AOT_IBEX4_LOOP_VALUES").as_deref() {
            Ok("stack") => Self::Stack,
            Ok("reuse") => Self::Reuse,
            Ok("check") => Self::Check,
            _ => Self::Off,
        }
    }

    pub fn holds(self) -> bool {
        matches!(self, Self::Reuse | Self::Check)
    }
}

#[derive(Default)]
pub(super) struct Plan {
    pub policy: Policy,
    pub fixed: RegSet,
    pub guards: Vec<(u8, u32)>,
    pub writes: bool,
    pub projected: bool,
}

impl Plan {
    pub fn new(f: &FuncAnalysis, start: usize, policy: Policy) -> Self {
        let mut plan = Self {
            policy,
            ..Self::default()
        };
        if !policy.holds() {
            return plan;
        }
        // Follow normal edges even if they jump above the header.
        // A throw or any reentry ends this activation of the region.
        let mut fixed = f.live_in[start];
        let mut seen = vec![false; f.insts.len()];
        let mut todo = vec![start];
        while let Some(i) = todo.pop() {
            if i >= seen.len() || std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let op = f.insts[i].op;
            fixed = fixed.difference(op_use_def(op, f.meta.num_regs).1);
            todo.extend(
                op_normal_succs(op, i, seen.len(), &f.pc_to_idx)
                    .into_iter()
                    .flatten(),
            );
        }
        plan.fixed = fixed;
        plan.observe(f);
        plan
    }

    // Include all attempted children, even those which later decline.
    // The successful native operations can change packed arrays, but
    // cannot mutate an ordinary object's fields or invoke a callback.
    pub fn observe(&mut self, f: &FuncAnalysis) {
        if self.policy.holds() && !self.writes {
            self.writes = f.insts.iter().any(|op| {
                Effects::of(op).1.writes & (Locations::FIELDS | Locations::PROTOTYPES) != 0
            });
        }
    }
    pub fn args(&self, site: &CallSite) -> RegSet {
        let mut fixed = RegSet::EMPTY;
        if self.policy.holds() && !self.writes {
            for (index, r) in site.args.iter().enumerate() {
                if self.fixed.contains(*r) {
                    fixed.insert(index as u8);
                }
            }
        }
        fixed
    }
}
