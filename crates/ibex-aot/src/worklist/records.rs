//! @ref LLP 0037.000#51 — represent strictly local two-field records by their projections.
use super::*;
use ibex_bc::ModuleView;
use std::collections::BTreeMap;

pub(super) struct Records {
    pub sites: BTreeMap<usize, String>,
    pub lazy: Option<u8>,
    pub pairs: BTreeMap<usize, [u8; 2]>,
}

// A closure can allocate an upvalue cell for its cold suffix and still
// return early. Skip only that allocation and stop before the first use.
// All unsupported instructions recover at the enclosing function entry.
pub(super) fn prefix(f: &FuncAnalysis) -> Option<(usize, usize)> {
    if f.meta.num_regs > 32
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || f.insts.len() > 128
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let pos = f
        .insts
        .iter()
        .position(|i| matches!(i.op, NewCell { .. }))?;
    let NewCell { dst, .. } = f.insts[pos].op else {
        unreachable!()
    };
    let cut = pos
        + 1
        + f.insts[pos + 1..].iter().position(|i| {
            let (r, w) = op_use_def(i.op, f.meta.num_regs);
            r.contains(dst) || w.contains(dst) || i.op.jump_target().is_some_and(|t| t <= i.pc)
        })?;
    if !f.insts[pos + 1..cut].iter().any(|i| matches!(i.op, Ret(_))) {
        return None;
    }
    if f.insts[..cut]
        .iter()
        .any(|i| i.op.jump_target().is_some_and(|t| t <= i.pc))
    {
        return None;
    }
    // A protected range or handler may still exist in the cold suffix.
    let boundary = f.insts[cut].pc;
    if f.handlers
        .iter()
        .any(|h| (h.try_start as usize) < boundary || (h.handler_pc as usize) < boundary)
    {
        return None;
    }
    Some((pos, cut))
}

pub(super) fn plan(f: &FuncAnalysis, stack: u8, view: &ModuleView<'_>) -> Option<Records> {
    // A concrete stack item carries ETAG_EMPTY in its second slot. A
    // projected pair never carries that sentinel. The projection must
    // consume the popped object completely, in the original read order.
    let mut sites = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    let mut fields = None;
    let mut lazy = None;
    let mut records = false;
    for (n, i) in f.insts.iter().enumerate() {
        match i.op {
            Add { dst, a, b } if dst == a && b != a => {
                if lazy.is_none()
                    && f.insts[..n]
                        .iter()
                        .any(|j| matches!(j.op,LoadStr{dst:d,..} if d==dst))
                {
                    lazy = Some(dst);
                }
            }
            CallProp0 {
                dst: obj,
                obj: recv,
                ..
            } if recv == stack => {
                let seg = f.insts.get(n..n + 4)?;
                let [_, require, first, second] = seg else {
                    unreachable!()
                };
                let GetById {
                    dst: x,
                    obj: o1,
                    atom: k1,
                    ic: i1,
                } = first.op
                else {
                    return None;
                };
                let GetById {
                    dst: y,
                    obj: o2,
                    atom: k2,
                    ic: i2,
                } = second.op
                else {
                    return None;
                };
                if require.op != (RequireObject { src: obj })
                    || o1 != obj
                    || o2 != obj
                    || x == obj
                    || y == obj
                    || x == y
                    || f.live_after[n + 3].contains(obj)
                    || fields.is_some()
                    || seg[1..].iter().any(|i| f.cfg_label_pcs.contains(&i.pc))
                {
                    return None;
                }
                fields = Some([k1, k2]);
                sites.insert(
                    i.pc,
                    format!(
                        "{{ WL_REQUIRE(n); --n;
                  if (second[n] == ETAG_EMPTY) {{
                   uint64_t record=pending[n]; WL_REQUIRE(WL_TAG(record,PTAG_OBJECT));
                   WL_REQUIRE(wl_read(vm,last,record,{k1}u,&ics[{i1}],&v{x}));
                   WL_REQUIRE(wl_read(vm,last,record,{k2}u,&ics[{i2}],&v{y}));
                  }} else {{ v{x}=pending[n]; v{y}=second[n]; }} }}"
                    ),
                );
                for l in &seg[1..] {
                    sites.insert(l.pc, String::new());
                }
            }
            _ => (),
        }
    }
    let keys = fields?;
    // Do not cross a control-flow entry, retain the literal, or depend
    // on the template's key order matching destructuring order.
    for (n, i) in f.insts.iter().enumerate() {
        match i.op {
            NewObjectWithBuffer { dst: record, tid } => {
                let seg = f.insts.get(n..n + 4)?;
                let [_, p, q, call] = seg else { unreachable!() };
                let PutOwnBySlot {
                    obj: o1,
                    slot: 0,
                    val: x,
                } = p.op
                else {
                    return None;
                };
                let PutOwnBySlot {
                    obj: o2,
                    slot: 1,
                    val: y,
                } = q.op
                else {
                    return None;
                };
                let CallThis1 {
                    dst,
                    callee,
                    this_r,
                    a0,
                } = call.op
                else {
                    return None;
                };
                if o1 != record
                    || o2 != record
                    || [x, y, callee, stack].contains(&record)
                    || this_r != stack
                    || a0 != record
                    || (dst != record && f.live_after[n + 3].contains(record))
                    || seg[1..].iter().any(|i| f.cfg_label_pcs.contains(&i.pc))
                {
                    return None;
                }
                let entries = view.obj_template(tid)?;
                let [(a, _), (b, _)] = entries.as_slice() else {
                    return None;
                };
                let a = view.string_to_rust(*a)?;
                let b = view.string_to_rust(*b)?;
                if a == b
                    || [a, b].iter().any(|s| {
                        s.is_empty()
                            || s == "__proto__"
                            || !s
                                .bytes()
                                .all(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'$'))
                    })
                {
                    return None;
                }
                let mut pair = [0u8; 2];
                for (j, k) in keys.iter().enumerate() {
                    let k = entries.iter().position(|(a, _)| *a == u32::from(*k))?;
                    pair[j] = [x, y][k];
                }
                let [a, b] = pair;
                pairs.insert(i.pc, pair);
                sites.insert(i.pc,format!("WL_REQUIRE(n<{MAX_WORK} && wl_builtin(cage,v{callee},BID_ARRAY_PUSH) && v{b}!=ETAG_EMPTY);
                    pending[n]=v{a}; second[n++]=v{b}; v{dst}=f64_to_u64((double)n);"));
                for l in &seg[1..] {
                    sites.insert(l.pc, String::new());
                }
                records = true;
            }
            ArrayPush { arr, .. } if arr == stack => {
                sites.insert(
                    i.pc,
                    format!("{} second[n-1]=ETAG_EMPTY;", stack_op(i, stack)?),
                );
            }
            CallThis1 { this_r, .. } if this_r == stack && !sites.contains_key(&i.pc) => {
                sites.insert(
                    i.pc,
                    format!("{} second[n-1]=ETAG_EMPTY;", stack_op(i, stack)?),
                );
            }
            CallThis2 { this_r, .. } if this_r == stack => {
                sites.insert(
                    i.pc,
                    format!(
                        "{} second[n-1]=second[n-2]=ETAG_EMPTY;",
                        stack_op(i, stack)?
                    ),
                );
            }
            _ => (),
        }
    }
    records.then_some(Records { sites, lazy, pairs })
}
