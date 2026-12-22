//! @ref LLP 0037.000#17 — specialize numeric indexed reads without
//! relying on runtime profiling or eagerly exiting on a cold arm.
mod entry;
use crate::hir::{
    BlockId, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId, ValueType,
};
use crate::prove::{compute_dom_tree, dominates};
use ibex_heap::TypedArrayKind;
use std::collections::{BTreeMap, BTreeSet};

const WORD: u8 = TypedArrayKind::Uint32 as u8;
const SIGNED: u8 = TypedArrayKind::Int32 as u8;
const DOUBLE: u8 = TypedArrayKind::Float64 as u8;

fn literal(h: &HirFunction, v: ValId) -> Option<f64> {
    let v = match h.inst(v).op {
        HirOp::BoxF64(x) => x,
        _ => v,
    };
    match h.inst(v).op {
        HirOp::ConstTagged(bits) | HirOp::ConstF64(bits) => Some(f64::from_bits(bits)),
        _ => None,
    }
}

// A word used as a scaled subscript suggests a numeric table. These
// are predictions only. Each input has its own exact kind check.
// Recognize table[word * stride + field] only for a nonnegative
// integer field within one complete record. The multiply and add are
// exact in binary64 even at UINT32_MAX (the largest stride is eight).
fn scaled(h: &HirFunction, key: ValId) -> Option<(ValId, u32, i32)> {
    let HirOp::BoxF64(n) = h.inst(key).op else {
        return None;
    };
    let (n, field) = match h.inst(n).op {
        HirOp::F64Bin {
            op: NumBinOp::Add,
            a,
            b,
        } => {
            if let Some(k) = literal(h, b) {
                (a, k)
            } else {
                (b, literal(h, a)?)
            }
        }
        _ => (n, 0.),
    };
    let HirOp::F64Bin {
        op: NumBinOp::Mul,
        a,
        b,
    } = h.inst(n).op
    else {
        return None;
    };
    let (value, stride) = if let Some(k) = literal(h, b) {
        (a, k)
    } else {
        (b, literal(h, a)?)
    };
    if !matches!(stride, 2.0 | 4.0 | 8.0)
        || !(0.0..stride).contains(&field)
        || field.trunc() != field
    {
        return None;
    }
    let HirOp::GuardNum { val, .. } = h.inst(value).op else {
        return None;
    };
    Some((val, (stride as u32).trailing_zeros(), field as i32))
}

fn source(h: &HirFunction, key: ValId) -> Option<ValId> {
    receiver(h, scaled(h, key)?.0)
}

fn receiver(h: &HirFunction, v: ValId) -> Option<ValId> {
    match h.inst(v).op {
        HirOp::GetByVal {
            obj,
            can_speculate: true,
            ..
        } => Some(obj),
        _ => None,
    }
}

struct Plan {
    extension: Option<entry::Entry>,
    entry: BlockId,
    blocks: BTreeSet<BlockId>,
    kinds: BTreeMap<ValId, u8>,
}

fn plan(h: &HirFunction, header: BlockId, dom: &[Option<usize>], extend: bool) -> Option<Plan> {
    let hdr = header.0 as usize;
    if h.blocks[hdr].preds.len() < 2 {
        return None;
    }
    let (mut stack, outside): (Vec<_>, Vec<_>) = h.blocks[hdr]
        .preds
        .iter()
        .copied()
        .partition(|b| dominates(dom, hdr, b.0 as usize));
    let &[entry] = outside.as_slice() else {
        return None;
    };
    if stack.is_empty()
        || !matches!(h.blocks[entry.0 as usize].term,
        Terminator::Jump { target, is_backedge:false, .. } if target==header)
    {
        return None;
    }
    let mut blocks = BTreeSet::from([header]);
    while let Some(id) = stack.pop() {
        if blocks.insert(id) {
            if !dominates(dom, hdr, id.0 as usize) {
                return None;
            }
            stack.extend(&h.blocks[id.0 as usize].preds);
        }
    }
    let mut extension = if extend {
        Some(entry::Entry::find(h, entry)?)
    } else {
        None
    };
    let mut defs = BTreeSet::new();
    let mut arrays = BTreeSet::new();
    let mut kinds = BTreeMap::new();
    let mut reads = 0;
    let start = extension.as_ref().map(|e| e.start);
    for (id, skip) in start
        .map(|s| (entry, s))
        .into_iter()
        .chain(blocks.iter().map(|&b| (b, 0)))
    {
        let b = &h.blocks[id.0 as usize];
        if id != entry {
            defs.extend(b.params.iter().copied());
        }
        for iid in &b.insts[skip..] {
            let i = &h.insts[iid.0 as usize];
            if i.dead {
                continue;
            }
            defs.insert(i.val);
            if extension.as_mut().is_some_and(|e| e.accepts(h, i)) {
                continue;
            }
            if !matches!(i.op, HirOp::GetByVal { .. }) && !i.op.effect().is_pure_for_gvn() {
                return None;
            }
            match i.op {
                HirOp::GetByVal {
                    obj,
                    key,
                    deopt,
                    can_speculate: true,
                } if h.deopts[deopt as usize].bc_pc == i.bc_pc => {
                    arrays.insert(obj);
                    reads += 1;
                    if let Some(table) = source(h, key)
                        && table != obj
                    {
                        kinds.insert(table, WORD);
                        kinds.insert(obj, DOUBLE);
                    }
                }
                HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b } => {
                    for (x, y) in [(a, b), (b, a)] {
                        if literal(h, y) == Some(-1.)
                            && let Some(obj) = receiver(h, x)
                        {
                            kinds.insert(obj, SIGNED);
                        }
                    }
                }
                // @ref LLP 0032.003#2.2 — after rewriting all the
                // speculative reads, only a GC-free loop may retain
                // a raw base. A fuel refill cannot collect or detach.
                // Use a positive list as well as the effect model.
                // For example, a general typeof can allocate a string.
                HirOp::ConstTagged(_)
                | HirOp::ConstF64(_)
                | HirOp::ConstI32(_)
                | HirOp::ConstBool(_)
                | HirOp::GuardNum { .. }
                | HirOp::BoxF64(_)
                | HirOp::BoxBool(_)
                | HirOp::F64ToI32(_)
                | HirOp::I32ToF64(_)
                | HirOp::U32ToF64(_)
                | HirOp::F64Bin { .. }
                | HirOp::I32Bin { .. }
                | HirOp::F64Cmp { .. }
                | HirOp::I32Cmp { .. }
                | HirOp::F64Neg(_)
                | HirOp::F64Sqrt(_)
                | HirOp::F64Abs(_)
                | HirOp::F64Floor(_)
                | HirOp::F64Min { .. }
                | HirOp::F64Max { .. }
                | HirOp::I32BitNot(_)
                | HirOp::TaggedIsNullish(_) => {}
                _ => return None,
            }
        }
    }
    if extend {
        // A sentinel test anywhere is a prediction only. Each guessed
        // signed receiver gets its own exact view and bounds guards.
        for i in &h.insts {
            if !i.dead
                && let HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b } = i.op
            {
                for (x, y) in [(a, b), (b, a)] {
                    if literal(h, y) == Some(-1.)
                        && let Some(obj) = receiver(h, x)
                        && arrays.contains(&obj)
                    {
                        kinds.entry(obj).or_insert(SIGNED);
                    }
                }
            }
        }
    }
    if reads < 4
        || !(2..=5).contains(&arrays.len())
        || arrays.len() != kinds.len()
        || !kinds.values().any(|&kind| kind == DOUBLE)
        || arrays
            .iter()
            .any(|v| defs.contains(v) || !kinds.contains_key(v))
    {
        return None;
    }
    Some(Plan {
        extension,
        entry,
        blocks,
        kinds,
    })
}

fn specialize(h: &mut HirFunction, mut p: Plan) {
    // @ref LLP 0037.000#30 — validate the word at the first read. The
    // successor gets a number, never a raw address from its predecessor.
    if let Some((pred, at, later, receiver)) = entry::repeat(h, &p) {
        let tail = h.blocks[pred.0 as usize].insts.split_off(at);
        let first = tail[0];
        let input = Plan {
            entry: pred,
            extension: None,
            blocks: BTreeSet::new(),
            kinds: BTreeMap::from([(receiver, SIGNED)]),
        };
        lower_reads(h, input, Some(tail));
        let op = h.insts[first.0 as usize].op.clone();
        debug_assert!(matches!(op, HirOp::BoxF64(_)));
        let i = &mut h.insts[later.0 as usize];
        i.op = op;
        i.ty = ValueType::TAGGED_NUMBER;
        p.kinds.remove(&receiver);
    }
    // Leave everything before the proof in place. Rewrite the remaining
    // entry reads first, followed by the natural loop itself.
    let tail = p.extension.as_ref().map(|e| {
        e.apply(h, p.entry, &p.blocks);
        h.blocks[p.entry.0 as usize].insts.split_off(e.start)
    });
    lower_reads(h, p, tail);
}

fn lower_reads(h: &mut HirFunction, p: Plan, tail: Option<Vec<crate::hir::InstId>>) {
    let mut views = BTreeMap::new();
    let pc = h.blocks[p.entry.0 as usize].bc_pc;
    for (ta, kind) in p.kinds {
        let ptr_ty = ValueType {
            repr: Repr::RawPtr,
            ..ValueType::VOID
        };
        let data_ptr = h.emit(p.entry, pc, ptr_ty, HirOp::TryView { ta, kind });
        let len = h.emit(
            p.entry,
            pc,
            ValueType::i32_range(0, i32::MAX),
            HirOp::ViewLen { ta, data_ptr },
        );
        views.insert(ta, (data_ptr, len, kind));
    }
    let narrow = std::env::var_os("IBEX_AOT_NO_ARM_RECORD_INDEX").is_none();
    let ty = ValueType::UNBOXED_I32;
    let fp = ValueType::UNBOXED_F64;
    let mut counts = BTreeMap::new();
    let mut words = BTreeMap::new();
    let mut tail = tail;
    for b in tail.as_ref().map(|_| p.entry).into_iter().chain(p.blocks) {
        let mut offsets = BTreeMap::new();
        let ids = tail
            .take()
            .unwrap_or_else(|| std::mem::take(&mut h.blocks[b.0 as usize].insts));
        for id in ids {
            let i = &h.insts[id.0 as usize];
            if !i.dead
                && let HirOp::GetByVal {
                    obj, key, deopt, ..
                } = i.op
            {
                let pc = i.bc_pc;
                let (data_ptr, len, kind) = views[&obj];
                let loaded = i.val;
                let record = scaled(h, key)
                    .and_then(|(word, shift, field)| Some((*words.get(&word)?, shift, field)));
                let idx = if let Some((word, shift, field)) = record {
                    // floor(length / stride) bounds the complete record
                    // before the shift, so neither operation can wrap.
                    // A partial tail resumes at this read, never at a
                    // predecessor that may have already performed work.
                    let (amount, count) = *counts.entry((len, shift)).or_insert_with(|| {
                        let amount = h.emit(p.entry, pc, ty, HirOp::ConstI32(shift as i32));
                        let count = h.emit(
                            p.entry,
                            pc,
                            ty,
                            HirOp::I32Bin {
                                op: IntBinOp::UShr,
                                a: len,
                                b: amount,
                            },
                        );
                        (amount, count)
                    });
                    h.emit(
                        b,
                        pc,
                        ValueType::VOID,
                        HirOp::GuardBounds {
                            idx: word,
                            len: count,
                            deopt,
                        },
                    );
                    let base = *offsets.entry((word, shift)).or_insert_with(|| {
                        h.emit(
                            b,
                            pc,
                            ty,
                            HirOp::I32Bin {
                                op: IntBinOp::Shl,
                                a: word,
                                b: amount,
                            },
                        )
                    });
                    if field == 0 {
                        base
                    } else {
                        let off = h.emit(b, pc, ty, HirOp::ConstI32(field));
                        h.emit(
                            b,
                            pc,
                            ty,
                            HirOp::I32Bin {
                                op: IntBinOp::Add,
                                a: base,
                                b: off,
                            },
                        )
                    }
                } else {
                    let number = match h.inst(key).op {
                        HirOp::BoxF64(x) => x,
                        _ => h.emit(b, pc, fp, HirOp::GuardNum { val: key, deopt }),
                    };
                    let idx = h.emit(b, pc, ty, HirOp::GuardIndex { val: number, deopt });
                    h.emit(
                        b,
                        pc,
                        ValueType::VOID,
                        HirOp::GuardBounds { idx, len, deopt },
                    );
                    idx
                };
                let x = if narrow && matches!(kind, WORD | SIGNED) {
                    let value = h.emit(b, pc, ty, HirOp::LoadTaWord { data_ptr, idx });
                    words.insert(loaded, value);
                    let op = if kind == WORD {
                        HirOp::U32ToF64(value)
                    } else {
                        HirOp::I32ToF64(value)
                    };
                    h.emit(b, pc, fp, op)
                } else {
                    h.emit(
                        b,
                        pc,
                        fp,
                        HirOp::LoadTaElemFast {
                            data_ptr,
                            idx,
                            kind,
                        },
                    )
                };
                // Preserve the original tagged identity in exit maps.
                // The ordinary rules remove intermediate box/unbox pairs.
                let i = &mut h.insts[id.0 as usize];
                i.op = HirOp::BoxF64(x);
                i.ty = ValueType::TAGGED_NUMBER;
            }
            h.blocks[b.0 as usize].insts.push(id);
        }
    }
}

pub(crate) fn lower(h: &mut HirFunction) -> bool {
    if h.entry_bc_pc != 0
        || h.has_exc_handlers
        || std::env::var_os("IBEX_AOT_NO_ARM_VIEW_LOOP").is_some()
        || !h
            .insts
            .iter()
            .any(|i| !i.dead && matches!(i.op,HirOp::GetByVal{key,..} if source(h,key).is_some()))
    {
        return false;
    }
    let (dom, _) = compute_dom_tree(h);
    let mut changed = false;
    let extended = std::env::var_os("IBEX_AOT_NO_ARM_VIEW_ENTRY").is_none();
    for hdr in 1..h.blocks.len() {
        let header = BlockId(hdr as u32);
        let trial = if extended {
            plan(h, header, &dom, true)
        } else {
            None
        };
        if let Some(p) = trial.or_else(|| plan(h, header, &dom, false)) {
            specialize(h, p);
            changed = true;
        }
    }
    changed
}

// @ref LLP 0037.000#17 — only a comparison can ignore the sign of
// zero. Leave the original floating remainder for any other user or
// snapshot. The normal sweep drops it when the comparison was its only use.
pub(crate) fn simplify_indices(h: &mut HirFunction) {
    let remainder = std::env::var_os("IBEX_AOT_NO_ARM_INDEX_REM").is_none();
    let offsets = std::env::var_os("IBEX_AOT_NO_ARM_VIEW_ENTRY").is_none()
        && std::env::var_os("IBEX_AOT_NO_ARM_VIEW_OFFSETS").is_none();
    if !remainder && !offsets {
        return;
    }
    let (dom, _) = compute_dom_tree(h);
    let mut checked = BTreeMap::new();
    let mut additions = Vec::new();
    for (block, b) in h.blocks.iter().enumerate() {
        for (at, id) in b.insts.iter().enumerate() {
            let i = &h.insts[id.0 as usize];
            if i.dead {
                continue;
            }
            if let HirOp::GuardBounds { idx, len, .. } = i.op
                && let HirOp::ViewLen { data_ptr, .. } = h.inst(len).op
                && matches!(
                    h.inst(data_ptr).op,
                    HirOp::TryView {
                        kind: WORD | SIGNED | DOUBLE,
                        ..
                    }
                )
            {
                // @ref LLP 0037.000#28 — after unboxing a signed loop
                // parameter there may be no GuardIndex left. The unsigned
                // bounds check still excludes negatives (at least four
                // bytes per element in a u32-sized buffer).
                checked.insert(idx, (block, idx));
                if let HirOp::GuardIndex { val, .. } = h.inst(idx).op {
                    checked.insert(val, (block, idx));
                }
            }
            // A checked word is below 2^30. A small integral offset is
            // exact in both representations, even if the result becomes
            // negative. Keep the next unsigned bounds guard in place.
            if offsets
                && let HirOp::F64Bin {
                    op: NumBinOp::Add,
                    a,
                    b,
                } = i.op
                && let HirOp::I32ToF64(word) = h.inst(a).op
                && let Some(&(guard, _)) = checked.get(&word)
                && dominates(&dom, guard, block)
                && let Some(delta) = literal(h, b)
                && delta.abs() <= 4095.
                && delta.trunc() == delta
            {
                additions.push((block, at, word, delta as i32));
            }
            if !remainder {
                continue;
            }
            let HirOp::F64Cmp { op, a, b } = i.op else {
                continue;
            };
            let HirOp::F64Bin {
                op: NumBinOp::Mod,
                a: x,
                b: y,
            } = h.inst(a).op
            else {
                continue;
            };
            let key = match h.inst(x).op {
                HirOp::I32ToF64(word) => word,
                _ => x,
            };
            let Some(&(guard, idx)) = checked.get(&key) else {
                continue;
            };
            let (Some(d), Some(rhs)) = (literal(h, y), literal(h, b)) else {
                continue;
            };
            if dominates(&dom, guard, block)
                && (1.0..=f64::from(i32::MAX)).contains(&d)
                && d.trunc() == d
                && (0.0..4096.0).contains(&rhs)
                && rhs.trunc() == rhs
            {
                h.insts[id.0 as usize].op = HirOp::IndexRemCmp {
                    idx,
                    divisor: d as u32,
                    op,
                    rhs: rhs as u32,
                };
            }
        }
    }
    // Work backwards to keep instruction positions stable. Ordinary
    // parameter unboxing can now see both sides of an integer join.
    for (block, at, word, delta) in additions.into_iter().rev() {
        let id = h.blocks[block].insts[at];
        let pc = h.insts[id.0 as usize].bc_pc;
        let bb = BlockId(block as u32);
        let k = h.emit(
            bb,
            pc,
            ValueType::i32_range(delta, delta),
            HirOp::ConstI32(delta),
        );
        let next = h.emit(
            bb,
            pc,
            ValueType::UNBOXED_I32,
            HirOp::I32Bin {
                op: IntBinOp::Add,
                a: word,
                b: k,
            },
        );
        h.insts[id.0 as usize].op = HirOp::I32ToF64(next);
        h.blocks[block].insts[at..].rotate_right(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, TargetArch, build::BuildConfig, compile_function_detailed,
        snapshot::FeedbackSnapshot,
    };

    fn compile(extra: &str) -> HirFunction {
        let js = format!(
            r#"
            function gather(ids, data, links, start, count, callback) {{
                let i = start, sum = 0;
                do {{
                    const t = ids[i];
                    {extra}
                    sum += (data[t*2]-1) * (data[t*2+1]-3);
                    if (--count === 0) break;
                    i = links[i];
                }} while (i !== -1);
                return sum;
            }}"#
        );
        compile_js(&js)
    }

    pub(super) fn compile_js(js: &str) -> HirFunction {
        let bc = ibex_compile::compile_source(
            js,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bc).unwrap();
        let cfg = CompileConfig {
            target: TargetArch::Aarch64,
            build: BuildConfig {
                skip_profitability: true,
                ..Default::default()
            },
            verify_always: true,
            ..Default::default()
        };
        compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg)
            .unwrap()
            .0
    }

    #[test]
    fn complete_records_retain_the_original_read_exits() {
        let h = compile("");
        let mut counts = [0; 5];
        for i in h.insts.iter().filter(|i| !i.dead) {
            match i.op {
                HirOp::TryView { .. } => counts[0] += 1,
                HirOp::ViewLen { .. } => counts[1] += 1,
                HirOp::LoadTaWord { .. } => counts[2] += 1,
                HirOp::LoadTaElemFast { .. } => counts[3] += 1,
                HirOp::GuardBounds { deopt, .. } => {
                    assert_eq!(h.deopts[deopt as usize].bc_pc, i.bc_pc);
                    counts[4] += 1;
                }
                _ => {}
            }
        }
        let expected = if std::env::var_os("IBEX_AOT_NO_ARM_VIEW_LOOP").is_some() {
            [0; 5]
        } else if std::env::var_os("IBEX_AOT_NO_ARM_RECORD_INDEX").is_some() {
            [3, 3, 0, 4, 4]
        } else {
            [3, 3, 2, 2, 3]
        };
        assert_eq!(counts, expected);
    }

    #[test]
    fn remainder_comparison_needs_an_exact_dominating_index() {
        let enabled = std::env::var_os("IBEX_AOT_NO_ARM_VIEW_LOOP").is_none()
            && std::env::var_os("IBEX_AOT_NO_ARM_INDEX_REM").is_none();
        for (extra, expected) in [
            ("if (i % 3 === 2) sum += 100;", enabled),
            ("if (i % 0.5 === 0) sum += 100;", false),
            ("if (count % 3 === 2) sum += 100;", false),
        ] {
            let h = compile(extra);
            let found = h
                .insts
                .iter()
                .any(|i| !i.dead && matches!(i.op, HirOp::IndexRemCmp { .. }));
            assert_eq!(found, expected, "{extra}");
        }
    }

    #[test]
    fn calls_and_stores_prevent_view_hoisting() {
        for extra in ["callback(i);", "data[i] = t;"] {
            let h = compile(extra);
            assert!(
                h.insts
                    .iter()
                    .all(|i| i.dead || !matches!(i.op, HirOp::TryView { .. }))
            );
        }
    }
}
