//! @ref LLP 0037.000#28 — extend checked indexed reads into the loop entry.
//! Never retain an address across an operation that can run guest code.
use super::*;
use crate::abi::BID_MATH_POW;
use crate::build_calls::{square_inputs, squares_enabled, try_lower_known_math_call};

pub(super) struct Entry {
    pub start: usize,
    // A successful unqualified lookup in this backend proves own data.
    binding: Option<(u16, ValId)>,
    duplicates: BTreeSet<ValId>,
    squares: BTreeSet<ValId>,
}

impl Entry {
    pub fn find(h: &HirFunction, b: BlockId) -> Option<Self> {
        let ids = &h.blocks[b.0 as usize].insts;
        let first = ids.iter().position(|id| {
            let i = &h.insts[id.0 as usize];
            !i.dead
                && matches!(
                    i.op,
                    HirOp::GetByVal {
                        can_speculate: true,
                        ..
                    }
                )
        })?;
        // Keep the original lookup and its exit before probing any view.
        let binding = ids[..first].iter().enumerate().rev().find_map(|(at, id)| {
            let i = &h.insts[id.0 as usize];
            if !i.dead
                && let HirOp::GetGlobalById { atom, ic, deopt } = i.op
                && u16::from(ic) < h.num_ics
                && h.deopts[deopt as usize].bc_pc == i.bc_pc
            {
                Some((at + 1, (atom, i.val)))
            } else {
                None
            }
        });
        Some(Self {
            start: binding.map_or(first, |s| s.0),
            binding: binding.map(|s| s.1),
            duplicates: BTreeSet::new(),
            squares: BTreeSet::new(),
        })
    }

    // Plan first. No change is committed if any intervening operation
    // cannot be replaced by pure arithmetic or an exit at its original PC.
    pub fn accepts(&mut self, h: &HirFunction, i: &crate::hir::HirInst) -> bool {
        match i.op {
            HirOp::GuardNativeFn {
                builtin_id: BID_MATH_POW,
                ..
            } => true,
            HirOp::GetGlobalById { atom, ic, deopt } => {
                self.binding.is_some_and(|(key, _)| key == atom)
                    && u16::from(ic) < h.num_ics
                    && h.deopts[deopt as usize].bc_pc == i.bc_pc
                    && self.duplicates.insert(i.val)
            }
            HirOp::Call { callee, bc_pc, .. } => {
                self.binding
                    .is_some_and(|(_, v)| v == callee || self.duplicates.contains(&callee))
                    && bc_pc == i.bc_pc
                    && squares_enabled()
                    && square_inputs(h, i).is_some()
                    && self.squares.insert(i.val)
            }
            HirOp::TaggedAdd { a, b, .. } => self.squares.contains(&a) && self.squares.contains(&b),
            _ => false,
        }
    }

    pub fn apply(&self, h: &mut HirFunction, entry: BlockId, blocks: &BTreeSet<BlockId>) {
        let Some((_, binding)) = self.binding else {
            return;
        };
        if !self.duplicates.is_empty() {
            let mut replace = vec![None; h.val_to_inst.len()];
            for &v in &self.duplicates {
                replace[v.0 as usize] = Some(binding);
            }
            crate::rules_phi::apply_replacements(h, &replace);
        } else if self.squares.is_empty() {
            return;
        }
        let mut values = BTreeMap::new();
        for b in std::iter::once(entry).chain(blocks.iter().copied()) {
            let ids = std::mem::take(&mut h.blocks[b.0 as usize].insts);
            for (at, id) in ids.into_iter().enumerate() {
                let i = &h.insts[id.0 as usize];
                let (v, pc) = (i.val, i.bc_pc);
                if !i.dead && (b != entry || at >= self.start) {
                    let value = match i.op {
                        HirOp::GetGlobalById { .. } => {
                            debug_assert!(self.duplicates.contains(&v));
                            h.insts[id.0 as usize].dead = true;
                            continue;
                        }
                        HirOp::Call { deopt, .. } => {
                            // Guard the saved callee after evaluating both arguments.
                            let args = square_inputs(h, i).expect("checked numeric square");
                            Some(
                                try_lower_known_math_call(
                                    h,
                                    b,
                                    pc,
                                    binding,
                                    Some(BID_MATH_POW),
                                    &args,
                                    deopt,
                                )
                                .expect("literal exponent two"),
                            )
                        }
                        HirOp::TaggedAdd { a, b: rhs, .. } => Some(h.emit(
                            b,
                            pc,
                            ValueType::UNBOXED_F64,
                            HirOp::F64Bin {
                                op: NumBinOp::Add,
                                a: values[&a],
                                b: values[&rhs],
                            },
                        )),
                        _ => None,
                    };
                    if let Some(n) = value {
                        values.insert(v, n);
                        let i = &mut h.insts[id.0 as usize];
                        i.op = HirOp::BoxF64(n);
                        i.ty = ValueType::TAGGED_NUMBER;
                    }
                }
                h.blocks[b.0 as usize].insts.push(id);
            }
        }
    }
}

// @ref LLP 0037.000#30 — a sentinel may inspect the same word that
// seeds the loop. Only the path to the second read must be pure.
// The rest of the entry and loop are already covered by the view plan.
pub(super) fn repeat(
    h: &HirFunction,
    p: &Plan,
) -> Option<(BlockId, usize, crate::hir::InstId, ValId)> {
    use HirOp::*;
    let e = p.extension.as_ref()?;
    if std::env::var_os("IBEX_AOT_NO_ARM_SENTINEL_WORD").is_some() {
        return None;
    }
    let entry = &h.blocks[p.entry.0 as usize];
    let &[pred] = entry.preds.as_slice() else {
        return None;
    };
    let parent = &h.blocks[pred.0 as usize];
    let Terminator::Branch {
        cond,
        then_backedge: false,
        else_backedge: false,
        ..
    } = parent.term
    else {
        return None;
    };
    let (TaggedStrictNeq { a, b } | TaggedStrictEq { a, b }) = h.inst(cond).op else {
        return None;
    };
    let first = if literal(h, b) == Some(-1.) {
        a
    } else if literal(h, a) == Some(-1.) {
        b
    } else {
        return None;
    };
    let read = h.inst(first);
    let GetByVal {
        obj,
        key,
        can_speculate: true,
        deopt,
    } = read.op
    else {
        return None;
    };
    if read.dead
        || p.kinds.get(&obj) != Some(&SIGNED)
        || h.deopts[deopt as usize].bc_pc != read.bc_pc
    {
        return None;
    }
    let at = parent
        .insts
        .iter()
        .position(|id| h.insts[id.0 as usize].val == first)?;
    for id in parent.insts[at + 1..].iter().chain(&entry.insts[..e.start]) {
        let i = &h.insts[id.0 as usize];
        if i.dead {
            continue;
        }
        match i.op {
            ConstTagged(_)
            | ConstF64(_)
            | ConstI32(_)
            | BoxF64(_)
            | TaggedStrictEq { .. }
            | TaggedStrictNeq { .. }
            | GuardNum { .. }
            | F64Bin { .. } => {}
            // This checked binding exits before invoking a getter.
            GetGlobalById { .. } if e.binding.is_some_and(|(_, v)| v == i.val) => {}
            _ => return None,
        }
    }
    // This receiver's only planned read must be the redundant one.
    let reads = |id: &crate::hir::InstId| {
        let i = &h.insts[id.0 as usize];
        !i.dead && matches!(i.op,GetByVal{obj:ta,..} if ta==obj)
    };
    if p.blocks
        .iter()
        .any(|b| h.blocks[b.0 as usize].insts.iter().any(reads))
    {
        return None;
    }
    let mut matches = entry.insts[e.start..].iter().copied().filter(reads);
    let later = matches.next()?;
    let GetByVal { key: index, .. } = h.insts[later.0 as usize].op else {
        return None;
    };
    if matches.next().is_some() || (index != key && literal(h, index)? != literal(h, key)?) {
        return None;
    }
    Some((pred, at, later, obj))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(extra: &str, residue: &str, exponent: &str, offset: &str) -> HirFunction {
        super::super::tests::compile_js(&source(extra, residue, exponent, offset))
    }

    fn source(extra: &str, residue: &str, exponent: &str, offset: &str) -> String {
        format!(
            r#"
            var square = Math.pow;
            function scan(start, ids, data, links, x, y, callback) {{
                if (start[0] === -1) return -1;
                let best = square(x - data[0], 2) + square(y - data[1], 2);
                let i = start[0];
                do {{
                    const t = ids[i];
                    {extra}
                    const d = square(x - data[t * 2], 2) + square(y - data[t * 2 + 1], {exponent});
                    if (d < best) best = d;
                    const next = {residue} % 3 === 2 ? i - 2 : i + {offset};
                    i = links[next];
                }} while (i !== -1);
                return best;
            }}"#
        )
    }

    #[test]
    fn require_an_unchanged_index_and_no_intervening_effects() {
        for change in [
            "let i = start[1]",
            "callback(); let i = start[0]",
            "start[0] = 2; let i = start[0]",
        ] {
            let text = source("", "i", "2", "1").replace("let i = start[0]", change);
            let h = super::super::tests::compile_js(&text);
            assert!(
                h.insts
                    .iter()
                    .any(|i| !i.dead && matches!(i.op, HirOp::GetByVal { .. })),
                "{change}"
            );
        }
    }

    #[test]
    fn entry_and_backedge_share_checked_signed_index() {
        let enabled = squares_enabled()
            && std::env::var_os("IBEX_AOT_NO_ARM_VIEW_LOOP").is_none()
            && std::env::var_os("IBEX_AOT_NO_ARM_VIEW_ENTRY").is_none();
        for residue in ["i", "x"] {
            let h = scan("", residue, "2", "1");
            if !enabled {
                assert!(
                    h.insts
                        .iter()
                        .all(|i| i.dead || !matches!(i.op, HirOp::TryView { .. }))
                );
                continue;
            }
            let mut counts = [0; 5];
            for i in h.insts.iter().filter(|i| !i.dead) {
                match i.op {
                    HirOp::TryView { .. } => counts[0] += 1,
                    HirOp::GetGlobalById { .. } => counts[1] += 1,
                    HirOp::GuardNativeFn {
                        builtin_id: BID_MATH_POW,
                        deopt,
                        ..
                    } => {
                        assert_eq!(h.deopts[deopt as usize].bc_pc, i.bc_pc);
                        counts[2] += 1;
                    }
                    HirOp::GetByVal { .. } => counts[3] += 1,
                    HirOp::IndexRemCmp { .. } => counts[4] += 1,
                    HirOp::Call { .. } => panic!("unlowered call"),
                    HirOp::GuardBounds { deopt, .. } => {
                        assert_eq!(h.deopts[deopt as usize].bc_pc, i.bc_pc);
                    }
                    _ => {}
                }
            }
            let rem = residue == "i" && std::env::var_os("IBEX_AOT_NO_ARM_INDEX_REM").is_none();
            let reread = std::env::var_os("IBEX_AOT_NO_ARM_SENTINEL_WORD").is_some();
            assert_eq!(counts, [4, 1, 1, usize::from(reread), usize::from(rem)]);
        }
    }

    #[test]
    fn keep_integral_offsets_through_the_join_only_after_proving_the_range() {
        if !squares_enabled()
            || std::env::var_os("IBEX_AOT_NO_ARM_VIEW_LOOP").is_some()
            || std::env::var_os("IBEX_AOT_NO_ARM_VIEW_ENTRY").is_some()
            || std::env::var_os("IBEX_AOT_NO_ARM_RECORD_INDEX").is_some()
        {
            return;
        }
        let enabled = std::env::var_os("IBEX_AOT_NO_ARM_VIEW_OFFSETS").is_none();
        for (offset, narrow) in [("1", enabled), ("0.5", false), ("2147483647", false)] {
            let h = scan("", "i", "2", offset);
            let idx = h
                .insts
                .iter()
                .find_map(|i| {
                    if !i.dead
                        && let HirOp::LoadTaWord { data_ptr, idx } = i.op
                        && let HirOp::TryView { ta, .. } = h.inst(data_ptr).op
                        && matches!(h.inst(ta).op, HirOp::EntryReg(3))
                    {
                        Some(idx)
                    } else {
                        None
                    }
                })
                .expect("signed link read");
            assert_eq!(
                matches!(h.inst(idx).op, HirOp::BlockParam { .. }),
                narrow,
                "{offset}"
            );
            assert!(h.insts.iter().any(|i| !i.dead && matches!(i.op, HirOp::GuardBounds {idx: x, ..} if x == idx)));
        }
    }

    #[test]
    fn intervening_effects_reject_the_whole_extension() {
        for (extra, exponent) in [
            ("callback(i);", "2"),
            ("square = callback;", "2"),
            ("data[i] = t;", "2"),
            ("x = callback.x;", "2"),
            ("", "3"),
            ("", "callback"),
        ] {
            let h = scan(extra, "i", exponent, "1");
            assert!(
                h.insts
                    .iter()
                    .all(|i| i.dead || !matches!(i.op, HirOp::TryView { .. })),
                "{extra} {exponent}"
            );
        }
    }
}
