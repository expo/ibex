//! Keep successive integer updates of one captured variable in a register.
//! @ref LLP 0024#33-static-whole-program-aot — reserve space for the final box before deferring stores.
use super::super::solve::Func;
use super::super::types::INT;
use super::{Emit, Form, form};
use crate::analyze::DecodedOp::*;
use crate::num_opt::{CellStoreAction, plan_cell_cache, plan_known_num};

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Action {
    #[default]
    Normal,
    Begin,
    Update,
    Read,
    Pure,
}

impl Emit<'_, '_> {
    pub(super) fn cell_actions(&self, f: &Func, enabled: bool) -> Vec<Action> {
        let fa = &f.fa;
        let mut actions = vec![Action::Normal; fa.insts.len()];
        let mut stores = fa.insts.iter().filter(|i| matches!(i.op, StoreCell { .. }));
        if !enabled || stores.nth(1).is_none() {
            return actions;
        }
        // The common cell plan excludes intervening observers, aliased reads,
        // redefinitions of the cell register, calls and branch targets.
        let cache = plan_cell_cache(fa, &mut plan_known_num(fa), false);
        let facts = &self.p.groups[self.g].facts;
        let integer = |t| {
            let ty = self.p.s.types.get(t);
            ty.bits == INT && ty.objs.is_empty()
        };
        let integer_store = |i: usize| {
            let StoreCell { val, .. } = fa.insts[i].op else {
                return false;
            };
            facts.before[i]
                .get(val as usize)
                .is_some_and(|&t| integer(t))
        };
        let mut last = None;
        for block in &f.cfg.blocks {
            for i in block.start..block.end {
                if !matches!(
                    cache.store_action[i],
                    CellStoreAction::CacheAndElide | CellStoreAction::Elide
                ) || !integer_store(i)
                {
                    continue;
                }
                let Some(end) =
                    (i + 1..block.end).find(|&j| matches!(fa.insts[j].op, StoreCell { .. }))
                else {
                    continue;
                };
                if !integer_store(end) || (i + 1..end).any(|j| !integer(facts.def[j])) {
                    continue;
                }
                actions[i] = if last == Some(i) {
                    Action::Update
                } else {
                    Action::Begin
                };
                for (action, &load) in actions[i + 1..end]
                    .iter_mut()
                    .zip(&cache.forwarded_load[i + 1..end])
                {
                    *action = if load { Action::Read } else { Action::Pure };
                }
                last = Some(end);
            }
        }
        actions
    }

    pub(super) fn cell_op(&mut self, op: crate::analyze::DecodedOp, action: Action) {
        match (action, op) {
            (Action::Begin | Action::Update, StoreCell { val, .. }) => {
                if action == Action::Begin {
                    // Nothing in the interval can allocate, collect, or leave
                    // the block. The ordinary final store still runs its barrier.
                    self.check("wh_vm->nursery_ptr>wh_vm->nursery_end||wh_vm->nursery_end-wh_vm->nursery_ptr<16u");
                }
                self.line(format!("carried_=i{val};"));
            }
            (Action::Read, LoadCell { dst, .. }) => self.set(dst, Form::Int, "carried_"),
            (_, LoadCell { dst, cell }) => {
                let d = self.def_type();
                if Self::literal(form(&d), &d).is_some() {
                    self.set(dst, form(&d), "0");
                } else {
                    self.load(dst, &format!("rd_u32(cage+(s{cell}&~7u)+OFF_UPVAL_VALUE)"));
                }
            }
            (_, StoreCell { cell, val }) => {
                let v = self.slot(val);
                self.line(format!(
                    "{{uint32_t c_=s{cell}&~7u,v_={v};memcpy(cage+c_+OFF_UPVAL_VALUE,&v_,4);"
                ));
                let t = self.reg(cell);
                self.barrier("c_", &t, val, "v_");
                self.line("}");
            }
            _ => unreachable!(),
        }
    }
}
