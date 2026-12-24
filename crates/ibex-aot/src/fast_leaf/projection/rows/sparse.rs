//! @ref LLP 0037.000#99 — specialize the all-missing path of a projection.
//! Reuse only a loop-invariant string hash and the template preflight.
//! The regular projection still owns all other paths and the row commit.
use super::{Graph, Plan, op_use_def};
use crate::analyze::DecodedOp::*;
use ibex_bc::spec::{TYPEOF_TAG_NEGATE, TYPEOF_TAG_UNDEFINED};
use std::fmt::Write;

pub(super) fn emit(p: &mut Plan<'_>, graph: &Graph<'_>, j: usize) {
    let f = p.ctx.fa;
    let Call2 { a0, a1, .. } = f.insts[j].op else {
        return;
    };
    if a1 == p.index
        || f.insts[p.top..p.commit]
            .iter()
            .any(|i| op_use_def(i.op, f.meta.num_regs).1.contains(a1))
    {
        return;
    }
    let Some(([first, second], [left, right], tid)) = missing_pair(graph) else {
        return;
    };
    let _ = writeln!(
        p.probes,
        "    const ObjTmplEntry *tmpl{j}=vm->obj_tmpls+{tid}u;
    int sparse{j}=(r{a1}&PTAG_MASK)==PTAG_STRING && tmpl{j}->ready &&
        row_shared_misses(vm,item{j},{left}u,{right}u) &&
        tmpl{j}->slot_count==2 && tmpl{j}->inline_cap>=2 &&
        (uint64_t)vm->nursery_ptr+tmpl{j}->alloc_bytes<=vm->nursery_end;
    uint32_t hash{j}=sparse{j}?inline_by_val_str_slot(vm,cage,0u,(uint32_t)r{a1}):0u;"
    );
    let pair = graph.pair;
    let result = pair.result;
    let [(_, x), (_, y)] = pair.fields;
    let _ = writeln!(
        p.body,
        "        if (sparse{j} && budget>cost+1u &&
            row_missing(vm,cage,w{a0},(uint32_t)r{a1},hash{j},{first}u,{second}u)) {{ /* missing pair */
            w{result}=w{x}=w{y}=ETAG_UNDEFINED;
            ++cost; goto row_{}_{};
        }}",
        p.top, pair.resume
    );
}

fn missing_pair(graph: &Graph<'_>) -> Option<([u16; 2], [u8; 2], u16)> {
    let f = graph.child;
    let GetByVal {
        dst,
        obj: 0,
        key: 1,
    } = f.insts.first()?.op
    else {
        return None;
    };
    if dst == 0 {
        return None;
    }
    // Follow only tests on the missing value. Other branches can still
    // return an existing object or call a getter via the ordinary path.
    let mut i = 1;
    while let JTypeOf { src, tag, target } = f.insts.get(i)?.op {
        if src != dst || target <= f.insts[i].pc {
            return None;
        }
        let matches =
            (tag & !TYPEOF_TAG_NEGATE == TYPEOF_TAG_UNDEFINED) ^ (tag & TYPEOF_TAG_NEGATE != 0);
        i = if matches {
            *f.pc_to_idx.get(&target)?
        } else {
            i + 1
        };
    }
    let [one, two, create, first, second, ret] = f.insts.get(i..i + 6)? else {
        return None;
    };
    let GetById {
        dst: x,
        obj: 0,
        atom: left,
        ic: left_site,
    } = one.op
    else {
        return None;
    };
    let GetById {
        dst: y,
        obj: 0,
        atom: right,
        ic: right_site,
    } = two.op
    else {
        return None;
    };
    let NewObjectWithBuffer { dst: object, tid } = create.op else {
        return None;
    };
    if x == 0
        || x == y
        || object == x
        || object == y
        || first.op
            != (PutOwnBySlot {
                obj: object,
                slot: 0,
                val: x,
            })
        || second.op
            != (PutOwnBySlot {
                obj: object,
                slot: 1,
                val: y,
            })
        || ret.op != Ret(object)
    {
        return None;
    }
    graph.commit(tid, [x, y])?;
    Some(([left, right], [left_site, right_site], tid))
}
