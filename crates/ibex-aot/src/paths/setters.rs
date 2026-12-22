//! @ref LLP 0037.000#173 — a setter can be a private leaf too.
//! Bytecode definitions only nominate a possible target. The live
//! accessor decides whether to enter it at the original assignment.
use super::*;
use ibex_bc::spec::{DEFINE_KIND_MASK, DEFINE_KIND_SET};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Setters(BTreeMap<u16, Option<u32>>);

impl Setters {
    pub(super) fn collect(graph: &Program) -> Self {
        let mut map = Self::default();
        if std::env::var("IBEX_AOT_IBEX4_SETTERS").as_deref() != Ok("leaf") {
            return map;
        }
        for f in &graph.bodies {
            for seq in f.insts.windows(3) {
                let (Op::NewClosure { dst, fn_id, .. } | Op::NewClosure1 { dst, fn_id, .. }) =
                    seq[0].op
                else {
                    continue;
                };
                let Op::LoadStr { dst: k, sid } = seq[1].op else {
                    continue;
                };
                let Op::DefineOwn {
                    val, key, flags, ..
                } = seq[2].op
                else {
                    continue;
                };
                if flags & DEFINE_KIND_MASK == DEFINE_KIND_SET
                    && val == dst
                    && key == k
                    && k != dst
                    && let Ok(atom) = u16::try_from(sid)
                {
                    let id = u32::from(fn_id);
                    map.0
                        .entry(atom)
                        .and_modify(|v| {
                            if *v != Some(id) {
                                *v = None
                            }
                        })
                        .or_insert(Some(id));
                }
            }
        }
        map
    }

    pub(super) fn target(&self, atom: u16) -> Option<u32> {
        self.0.get(&atom).copied().flatten()
    }
}

pub(super) fn exits(flow: &Flow<'_>, i: usize) -> bool {
    let f = flow.body();
    let Some(next) = f.insts.get(i + 1) else {
        return false;
    };
    if !matches!(next.op, Op::Jmp { .. } | Op::Jmp32 { .. }) {
        return false;
    }
    next.op.jump_target().is_some_and(|p| {
        p > next.pc
            && f.pc_to_idx
                .get(&p)
                .is_some_and(|&idx| matches!(f.insts[idx].op, Op::Ret(_) | Op::RetUndef))
    })
}
pub(super) const LOOKUP: &str = r#"
#ifndef IB4_SETTER_LEAF
#define IB4_SETTER_LEAF
extern int ibex_try_setter_entry(const VmState *,const uint8_t *,const uint8_t *,const PicEntry *,uint64_t *);
IBEX_ALWAYS_INLINE int ib4_setter(VmState *vm,const uint8_t *c,uint64_t obj,const Pic4 *pic,uint64_t *target) {
    if ((obj & PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *p=c+(uint32_t)obj;
    if (*p!=CELL_OBJECT) return 0;
    uint32_t shape=rd_u32(p+4);
    const PicEntry *e=pic->entries;
    return shape && e->shape_id==shape && ibex_try_setter_entry(vm,c,p,e,target);
}
#endif
"#;
