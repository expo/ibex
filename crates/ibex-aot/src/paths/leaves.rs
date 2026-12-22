//! @ref LLP 0037.000#135 — separate a nested atomic comparison or
//! collector from the caller's previously committed work.
use super::*;

impl Builder<'_> {
    pub(super) fn split(&self) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|l| l.level >= Level::Split)
    }

    pub(super) fn atomic_leaf(&mut self, flow: &Flow<'_>, name: &str) -> Space {
        let f = flow.body();
        let p = self.ctx.prefix;
        let id = f.fn_id;
        self.allowance -= f.insts.len();
        if let Some(layout) = &mut self.layout {
            layout.loans = true;
        }
        let readonly = if self
            .layout
            .as_ref()
            .is_some_and(|l| l.level >= Level::Pinned)
        {
            " && !journal.count"
        } else {
            ""
        };
        writeln!(
            self.helpers,
            r#"static inline __attribute__((always_inline)) unsigned {name}(
        VmState *vm, CallFrame *base, uint32_t *left, uint64_t *out, uint64_t fn,
        uint64_t tv,uint64_t arg0,uint64_t arg1,uint64_t arg2,const Ib4Layout *layout) {{
    TxCache cache;
    TxJournal journal;
    journal.cache=&cache; cache.stack=0; journal.count=0;
#ifdef IBEX_BORROW_BYTES
    journal.loans=layout->loans;
#endif
    uint32_t nursery=vm->nursery_ptr,remaining=*left;
    uint64_t reserve=vm->fuel_remaining_u64,spent=vm->fuel_spent;
    if ({p}_tx_{id}(vm,base,fn,tv,arg0,arg1,arg2,&remaining,out,&journal){readonly}) {{
        *left=remaining;
        return 1;
    }}
    tx_rollback(&journal);
    vm->nursery_ptr=nursery;
    vm->fuel_remaining_u64=reserve;
    vm->fuel_spent=spent;
    return 0;
}}"#
        )
        .unwrap();
        Space {
            method: None,
            params: RegSet::EMPTY,
            integer: false,
            frames: 1,
            regs: f.meta.num_regs as usize,
        }
    }
}
