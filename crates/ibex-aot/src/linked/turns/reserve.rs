//! @ref LLP 0037.000#240 — reserve space without debiting future work.
//! Between two headers every edge is forward. Counting all blocks in
//! the function (including mutually exclusive ones) bounds any such path.
//! Inline a child's bound at every call. A child with a backedge or an
//! unbounded descendant must check on entry and give up its caller's
//! proof. The instruction following that call starts a new reservation.
use super::compile::{Step, Stop};
use std::collections::BTreeSet;

use super::Policy;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Guard {
    Local,
    Checked,
    Proven,
}

impl Guard {
    pub(super) fn configured(policy: Policy) -> Self {
        // Preserve single-word rollback diagnostics with a shortened
        // log. Standalone SSA uses the original jump policy.
        if policy < Policy::Doubles || std::env::var_os("IBEX_AOT_TURN_LOG").is_some() {
            return Self::Local;
        }
        match std::env::var("IBEX_AOT_IBEX4_TURN_GUARDS").as_deref() {
            Ok("group") => Self::Proven,
            Ok("check") => Self::Checked,
            _ => Self::Local,
        }
    }
    pub(super) fn check(self, condition: &str) -> String {
        match self {
            Self::Local => format!("TRY({condition});"),
            Self::Checked => format!("if(!({condition}))__builtin_trap();"),
            Self::Proven => String::new(),
        }
    }
    pub(super) fn tick(self) -> &'static str {
        match self {
            Self::Proven => "--s->left;",
            Self::Checked => "if(s->left<=1)__builtin_trap();--s->left;",
            Self::Local => "TRY(s->left>1);--s->left;",
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Cost {
    fuel: u32,
    stores: u32,
}

#[derive(Default)]
pub(super) struct Segment {
    cost: Cost,
    check: BTreeSet<usize>,
}

impl Segment {
    pub(super) fn backedge(&mut self, target: usize) {
        self.cost.fuel += 1;
        self.check.insert(target);
    }
    pub(super) fn write(&mut self, words: u32) {
        self.cost.stores += words;
    }
    // The compiler admits at most 2048 instructions in a region.
    // Limit arithmetic after expanding the contributions of children.
    pub(super) fn call(&mut self, resume: usize, child: Option<Cost>) -> Step<()> {
        self.cost.fuel += 1;
        if let Some(c) = child {
            self.cost.fuel = self.cost.fuel.saturating_add(c.fuel);
            self.cost.stores = self.cost.stores.saturating_add(c.stores);
            if self.cost.fuel > i32::MAX as u32 || self.cost.stores > i32::MAX as u32 {
                return Err(Stop::Invalid("turn reservation overflow".into()));
            }
        } else {
            self.check.insert(resume);
        }
        Ok(())
    }
    pub(super) fn plan(
        &mut self,
        mode: Guard,
        start: usize,
        outer: bool,
    ) -> (Option<Cost>, String) {
        if mode == Guard::Local {
            return (None, String::new());
        }
        if !outer && self.check.is_empty() {
            return (Some(self.cost), String::new());
        }
        self.check.insert(start);
        let Cost { fuel, stores } = self.cost;
        let mut guard = String::new();
        if fuel > 0 {
            guard += &format!("TRY(s->left>{fuel}u);");
        }
        if stores > 0 {
            guard += &format!("TRY(s->count+{stores}u<=LOG_CAP);");
        }
        (None, guard)
    }
    pub(super) fn header(&self, pc: usize) -> bool {
        self.check.contains(&pc)
    }
}
