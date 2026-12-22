//! @ref LLP 0037.000#24 — place actual arm64 branches, including those inside one SSA block.
//! The ordinary emission owns every operation, register assignment, label and recovery map.
//! This pass changes fragment order and the branches connecting them.

use super::{CompiledCode, HirFunction, LirFunction};
use std::collections::BTreeMap;

type Counts = BTreeMap<u32, (u32, u64)>;

/// A single SSA block may now own several disjoint ranges. Edge destinations
/// use the original byte offsets relative to the start of the function.
pub struct Fragment {
    pub block: u32,
    pub original: u32,
    pub start: u32,
    pub end: u32,
    pub edges: Vec<(u32, u32, u64)>,
}

type Candidate = Result<Option<(CompiledCode, Vec<Fragment>)>, String>;

/// A missing profile requests a standalone diagnostic build. Only retry an
/// already admitted body with its original LIR.
pub fn apply(
    hir: &HirFunction,
    lir: &LirFunction,
    code: &CompiledCode,
    profile: Option<&Counts>,
) -> Candidate {
    #[cfg(feature = "jit")]
    {
        let _ = (hir, lir, code, profile);
        Err("machine profiles require the AOT compiler".into())
    }
    #[cfg(not(feature = "jit"))]
    {
        if lir.count_blocks || code.fn_id != hir.fn_id || code.arch != super::TargetArch::Aarch64 {
            return Err("machine placement requires ordinary arm64 SSA".into());
        }
        let stamp = ibex_vm::aot_rt::fnv1a64(&code.bytes) as u32;
        if let Some(rows) = profile
            && (rows.values().any(|&(pc, _)| pc != stamp)
                || !rows.values().any(|&(_, n)| n >= 1000))
        {
            return Ok(None);
        }
        let mut trial = Trial {
            profile,
            stamp,
            fragments: Vec::new(),
        };
        let placed = super::emit_ordered(hir, lir, false, &[], &[], Some(&mut trial))?;
        if trial.fragments.is_empty()
            || profile.is_some()
                && (placed.bytes.len() > code.bytes.len() || placed.bytes == code.bytes)
        {
            return Ok(None);
        }
        Ok(Some((placed, trial.fragments)))
    }
}

#[cfg(not(feature = "jit"))]
pub(super) struct Trial<'a> {
    profile: Option<&'a Counts>,
    stamp: u32,
    fragments: Vec<Fragment>,
}

#[cfg(not(feature = "jit"))]
mod layout {
    use super::*;
    use crate::arch::aarch64_enc::{Arm64Asm, RegPair, X_FP_REG, X_LR, X_SP, X_VM};
    use crate::arch::{CodeBuf, Fixup, FixupKind, Label, Section};
    use std::{collections::BTreeSet, ops::Range};

    const MARK: u32 = 1 << 31;

    #[derive(Clone, Copy)]
    struct Edge {
        id: u32,
        dest: usize,
        hits: u64,
    }

    struct Block {
        owner: u32,
        body: Range<usize>,
        // Original implicit successor first. Empty for a return or far exit.
        edges: Vec<Edge>,
        condition: Option<u32>,
    }

    fn word(hot: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(hot[at..at + 4].try_into().unwrap())
    }

    fn invert(op: u32) -> Result<u32, String> {
        match op {
            _ if op & 0xff00_0010 == 0x5400_0000 && op & 15 < 14 => Ok(op ^ 1), // B.cond
            _ if op & 0x7e00_0000 == 0x3400_0000 => Ok(op ^ (1 << 24)), // CBZ / CBNZ, W or X
            _ => Err("unsupported arm64 conditional branch".into()),
        }
    }

    // Split on real labels and local transfers. Calls and conditional guards
    // to far stubs stay with their continuation, with the original fixup.
    fn graph(
        buf: &CodeBuf,
        ranges: &[Range<u32>],
        profile: Option<&Counts>,
    ) -> Result<Vec<Block>, String> {
        let start = ranges[0].start as usize;
        let end = buf.hot.len();
        if start >= end || end >= MARK as usize {
            return Err("invalid arm64 body size".into());
        }
        let mut cuts = BTreeSet::from([start, end]);
        for &(section, off) in buf.labels.iter().flatten() {
            if section == Section::Hot && off >= start {
                cuts.insert(off);
            }
        }
        let mut branches = BTreeMap::new();
        for fx in &buf.fixups {
            let at = fx.patch_off;
            if fx.section != Section::Hot || at < start {
                continue;
            }
            let (s, target) = buf.labels[fx.target.0 as usize].ok_or("unbound branch")?;
            let op = word(&buf.hot, at);
            if matches!(fx.kind, FixupKind::Arm64Branch26) && op == 0x9400_0000 {
                continue;
            }
            if s != Section::Hot {
                if op == 0x1400_0000 {
                    cuts.insert(at + 4);
                }
                continue;
            }
            if !(start..end).contains(&target) {
                return Err("branch outside machine body".into());
            }
            if op != 0x1400_0000 {
                invert(op)?;
            }
            branches.insert(at, target);
        }
        // Keep an unlabelled B following a conditional in the same terminator.
        // Its target can compete for fall-through without a trampoline.
        let mut terms = BTreeMap::new();
        for (&at, &target) in &branches {
            let op = word(&buf.hot, at);
            if op == 0x1400_0000 {
                terms.entry(at + 4).or_insert((at, target, None));
            } else {
                let next = at + 4;
                let pair = !cuts.contains(&next)
                    && branches.contains_key(&next)
                    && word(&buf.hot, next) == 0x1400_0000;
                let (stop, other) = if pair {
                    (next + 4, branches[&next])
                } else {
                    (next, next)
                };
                terms.insert(stop, (at, other, Some((op, target))));
            }
        }
        cuts.extend(terms.keys().copied());
        let cuts: Vec<_> = cuts.into_iter().collect();
        let mut blocks = Vec::new();
        let mut matched = 0;
        for pair in cuts.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            let owner = ranges.partition_point(|r| r.end as usize <= lo);
            if ranges
                .get(owner)
                .is_none_or(|r| hi > r.end as usize || lo < r.start as usize)
            {
                return Err("machine fragment straddles SSA ranges".into());
            }
            let mut b = Block {
                owner: owner as u32,
                body: lo..hi,
                edges: vec![],
                condition: None,
            };
            let mut edge = |to: usize, taken: bool| -> Result<Edge, String> {
                let dest = cuts.binary_search(&to).map_err(|_| "unknown successor")?;
                if dest == cuts.len() - 1 {
                    return Err("fall-through past arm64 function".into());
                }
                let id = MARK | lo as u32 | u32::from(taken);
                let hits = profile.and_then(|p| p.get(&id)).map_or(0, |&(_, n)| {
                    matched += 1;
                    n
                });
                Ok(Edge { id, dest, hits })
            };
            if let Some(&(at, other, cond)) = terms.get(&hi) {
                b.body.end = at;
                b.edges.push(edge(other, false)?);
                if let Some((op, target)) = cond {
                    b.condition = Some(op);
                    b.edges.push(edge(target, true)?);
                }
            } else if !matches!(word(&buf.hot, hi - 4), 0xd65f_03c0 | 0x1400_0000) {
                b.edges.push(edge(hi, false)?);
            }
            blocks.push(b);
        }
        if profile.is_some_and(|p| matched != p.len()) {
            return Err("unknown machine profile edge".into());
        }
        Ok(blocks)
    }

    // A join can only follow one predecessor. Rank all competing edges by
    // dynamic transfers saved. Break ties in favor of the source with fewer
    // visits to its alternative, then existing adjacency and original order.
    fn order(blocks: &[Block]) -> Vec<usize> {
        let n = blocks.len();
        let mut ranked = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            for e in &b.edges {
                if e.dest == 0 || e.dest == i {
                    continue;
                }
                let other = b.edges.iter().find(|x| x.id != e.id).map_or(0, |x| x.hits);
                if e.hits != 0 || e.dest == i + 1 {
                    ranked.push((std::cmp::Reverse(e.hits), other, e.dest != i + 1, i, e.dest));
                }
            }
        }
        ranked.sort_unstable();
        let mut next = vec![n; n];
        let mut head: Vec<_> = (0..n).collect();
        let mut tail = head.clone();
        let mut incoming = vec![false; n];
        for (_, _, _, i, j) in ranked {
            // Only splice endpoints of different chains. Preserve entry 0.
            if next[i] != n || incoming[j] || head[i] == j {
                continue;
            }
            next[i] = j;
            incoming[j] = true;
            let (first, last) = (head[i], tail[j]);
            head[last] = first;
            tail[first] = last;
        }
        let mut order = Vec::with_capacity(n);
        for (mut i, &has_pred) in incoming.iter().enumerate() {
            if has_pred {
                continue;
            }
            while i < n {
                order.push(i);
                i = next[i];
            }
        }
        order
    }

    fn conditional(buf: &mut CodeBuf, op: u32, dest: Label) {
        buf.record_fixup(buf.hot.len(), dest, FixupKind::Arm64Cond19);
        buf.emit_u32(op);
    }

    // The two paths can meet again with flags or scratch registers still
    // live. Split the actual edge before visiting the common diagnostic stub.
    fn count(buf: &mut CodeBuf, stub: Label, id: u32) {
        let mut a = Arm64Asm::new(buf);
        a.stp_x_pre(16, X_LR, X_SP, -16);
        a.mov_imm64(16, u64::from(id));
        a.bl(stub);
        a.ldp_x_post(16, X_LR, X_SP, 16);
    }

    // Only the diagnostic object gets this call. Preserve all volatile GP and
    // scalar FP registers of the arm64 emitter, NZCV and the FP status flags.
    // The existing census helper cannot run guest code or collect.
    fn probe_stub(buf: &mut CodeBuf, stub: Label, function: u32, stamp: u32) -> u32 {
        buf.set_section(Section::Far);
        buf.bind(stub);
        let mut a = Arm64Asm::new(buf);
        let saved = || {
            (0..18).step_by(2).map(|r| RegPair::Gp(r, r + 1)).chain(
                (0..8)
                    .chain(16..32)
                    .step_by(2)
                    .map(|r| RegPair::Fp(r, r + 1)),
            )
        };
        a.stp_x_pre(X_FP_REG, X_LR, X_SP, -16);
        a.add_x_imm(X_FP_REG, X_SP, 0);
        a.sub_x_imm(X_SP, X_SP, 352);
        for (i, pair) in saved().enumerate() {
            a.save_pair(pair, i as u32 * 16);
        }
        a.buf.emit_u32(0xd53b_4200); // MRS x0, NZCV
        a.buf.emit_u32(0xd53b_4421); // MRS x1, FPSR
        a.stp_x(0, 1, X_SP, 336);
        a.mov_x(0, X_VM);
        a.mov_imm64(1, function.into());
        a.mov_x(2, 16);
        a.mov_imm64(3, stamp.into());
        let offset = a.buf.hot.len().next_multiple_of(16) + a.buf.far.len();
        a.buf.emit_u32(0x9400_0000); // BL _ibex_census_block
        a.restore_pair(RegPair::Gp(0, 1), 336);
        a.buf.emit_u32(0xd51b_4200); // MSR NZCV, x0
        a.buf.emit_u32(0xd51b_4421); // MSR FPSR, x1
        for (i, pair) in saved().enumerate() {
            a.restore_pair(pair, i as u32 * 16);
        }
        a.add_x_imm(X_SP, X_SP, 352);
        a.ldp_x_post(X_FP_REG, X_LR, X_SP, 16);
        a.ret();
        offset as u32
    }

    fn connect(
        buf: &mut CodeBuf,
        block: &Block,
        labels: &[Label],
        next: usize,
        stub: Option<Label>,
    ) -> Result<bool, String> {
        let Some(&first) = block.edges.first() else {
            return Ok(false);
        };
        let mut swap = false;
        let mut fall = first;
        if let Some(op) = block.condition {
            let mut taken = block.edges[1];
            if let Some(probe) = stub {
                let on_true = buf.new_label();
                conditional(buf, op, on_true);
                count(buf, probe, fall.id);
                Arm64Asm::new(buf).b(labels[fall.dest]);
                buf.bind(on_true);
                count(buf, probe, taken.id);
                Arm64Asm::new(buf).b(labels[taken.dest]);
                return Ok(false);
            }
            // If neither path is adjacent, take the hotter edge directly
            // and reserve the extra unconditional branch for the other one.
            swap = taken.dest == next || (fall.dest != next && fall.hits > taken.hits);
            if swap {
                std::mem::swap(&mut taken, &mut fall);
            }
            conditional(buf, if swap { invert(op)? } else { op }, labels[taken.dest]);
        } else if let Some(probe) = stub {
            count(buf, probe, first.id);
        }
        if fall.dest != next {
            Arm64Asm::new(buf).b(labels[fall.dest]);
        }
        Ok(swap)
    }

    impl Trial<'_> {
        pub(in crate::arch::aarch64) fn place(
            &mut self,
            buf: &mut CodeBuf,
            ranges: &[Range<u32>],
            function: u32,
            calls: &mut Vec<u32>,
        ) -> Result<(), String> {
            let blocks = graph(buf, ranges, self.profile)?;
            if blocks.iter().all(|b| b.edges.is_empty()) {
                return Ok(());
            }
            let order = if self.profile.is_some() {
                order(&blocks)
            } else {
                (0..blocks.len()).collect()
            };
            if order.first() != Some(&0) || order.len() != blocks.len() {
                return Err("incomplete machine order".into());
            }
            let old_labels = buf.labels.len();
            let labels: Vec<_> = blocks.iter().map(|_| buf.new_label()).collect();
            let stub = self.profile.is_none().then(|| buf.new_label());
            let base = blocks[0].body.start;
            let hot = std::mem::take(&mut buf.hot);
            buf.hot.extend_from_slice(&hot[..base]);
            buf.set_section(Section::Hot);
            let mut fixes = BTreeMap::new();
            for f in std::mem::take(&mut buf.fixups) {
                if f.section == Section::Hot && f.patch_off >= base {
                    fixes.insert(f.patch_off, f);
                } else {
                    buf.fixups.push(f);
                }
            }
            let mut moved = BTreeMap::new();
            for (i, &id) in order.iter().enumerate() {
                let b = &blocks[id];
                let start = buf.hot.len();
                moved.insert(b.body.start, start);
                buf.bind(labels[id]);
                buf.hot.extend_from_slice(&hot[b.body.clone()]);
                // Preserve local calls and guarded exits even in a zero-hit block.
                for (&off, &fx) in fixes.range(b.body.clone()) {
                    buf.fixups.push(Fixup {
                        patch_off: start + (off - b.body.start),
                        ..fx
                    });
                }
                let next = order.get(i + 1).copied().unwrap_or(blocks.len());
                let swap = connect(buf, b, &labels, next, stub)?;
                let mut edges: Vec<_> = b
                    .edges
                    .iter()
                    .map(|e| (e.id, blocks[e.dest].body.start as u32, e.hits))
                    .collect();
                if swap {
                    edges.reverse();
                }
                self.fragments.push(Fragment {
                    block: b.owner,
                    original: b.body.start as u32,
                    start: start as u32,
                    end: buf.hot.len() as u32,
                    edges,
                });
            }
            moved.insert(hot.len(), buf.hot.len());
            // Rebind original labels as well, including re-entry from a far helper.
            for (s, off) in buf.labels[..old_labels].iter_mut().flatten() {
                if *s == Section::Hot && *off >= base {
                    *off = *moved.get(off).ok_or("missing machine label")?;
                }
            }
            if let Some(probe) = stub {
                calls.push(probe_stub(buf, probe, function, self.stamp));
            }
            Ok(())
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn competing_predecessors_and_cycles() {
            let blocks = |edges: &[&[(usize, u64)]]| {
                edges
                    .iter()
                    .map(|row| Block {
                        owner: 0,
                        body: 0..0,
                        condition: None,
                        edges: row
                            .iter()
                            .enumerate()
                            .map(|(i, &(dest, hits))| Edge {
                                id: i as u32,
                                dest,
                                hits,
                            })
                            .collect(),
                    })
                    .collect::<Vec<_>>()
            };
            // The entry trace reaches 3 through 1. Reserve 3 for 2, whose
            // loop backedge must not close a cycle in the physical order.
            let graph = blocks(&[
                &[(1, 1100), (2, 900)],
                &[(3, 1100)],
                &[(3, 7200)],
                &[(2, 6300), (0, 2000)],
            ]);
            assert_eq!(order(&graph), [0, 1, 2, 3]);
            let reversed = blocks(&[
                &[(1, 100), (2, 4000)],
                &[(3, 100)],
                &[(3, 4000)],
                &[(0, 4100)],
            ]);
            assert_eq!(order(&reversed), [0, 2, 3, 1]);
        }

        #[test]
        fn relocate_calls_and_far_reentry_across_an_inverted_diamond() {
            let mut buf = CodeBuf::new();
            let [entry, no, yes, join, helper, retry] = std::array::from_fn(|_| buf.new_label());
            let mut a = Arm64Asm::new(&mut buf);
            a.buf.bind(entry);
            a.cbz_x(3, yes);
            a.b(no);
            a.buf.bind(no);
            a.mov_imm64(0, 42);
            a.b(join);
            a.buf.bind(yes);
            a.bl(helper);
            a.b(join);
            a.buf.bind(join);
            a.ret();
            a.buf.set_section(Section::Far);
            a.buf.bind(helper);
            a.ret();
            a.buf.bind(retry);
            a.b(no);
            let rows = Counts::from([
                (MARK, (7, 1)),
                (MARK | 1, (7, 10000)),
                (MARK | 8, (7, 1)),
                (MARK | 16, (7, 10000)),
            ]);
            let mut trial = Trial {
                profile: Some(&rows),
                stamp: 7,
                fragments: vec![],
            };
            let mut calls = vec![];
            trial
                .place(&mut buf, &[0..8, 8..16, 16..24, 24..28], 1, &mut calls)
                .unwrap();
            assert!(calls.is_empty());
            let (bytes, offsets) = buf
                .finish_with_labels(&[entry, yes, join, no, helper, retry])
                .unwrap();
            assert_eq!(offsets, [0, 4, 8, 12, 32, 36]);
            assert_eq!(word(&bytes, 0), 0xb500_0063); // CBNZ X3, no
            assert_eq!(word(&bytes, 4), 0x9400_0007); // BL helper
            assert_eq!(word(&bytes, 8), 0xd65f_03c0);
            assert_eq!(word(&bytes, 16), 0x17ff_fffe); // B join
            assert_eq!(word(&bytes, 36), 0x17ff_fffa); // retry: B no
        }

        #[test]
        fn invert_only_supported_branch_families() {
            for op in (0..14).map(|cc| 0x5400_0000 | cc).chain([
                0x3400_0004,
                0x3500_0001,
                0xb400_001e,
                0xb500_0000,
            ]) {
                let inverse = invert(op).unwrap();
                assert_ne!(op, inverse);
                assert_eq!(invert(inverse), Ok(op));
            }
            for op in [0x5400_000e, 0x5400_000f, 0x1400_0000, 0x9400_0000] {
                assert!(invert(op).is_err());
            }
        }
    }
}
