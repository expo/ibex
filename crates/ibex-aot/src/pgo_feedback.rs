//! Offline PGO shape-cardinality and monomorphic-callee feedback for `ibex-aot` (`LLP 0023`).
//!
//! Feedback is exported by `ibex3 --pgo-feedback <out.pgo>` after running a workload and
//! consumed by `ibex3c --aot --aot-feedback <in.pgo>`.
//!
//! Key soundness invariants:
//! - Feedback NEVER hardcodes runtime `shape_id`s (which depend on allocation order or snapshots);
//!   it records only site-level IC cardinality & kind (`IcFeedbackKind`) so runtime `Pic4`
//!   validation remains 100% dynamic and falls back seamlessly if production diverges.
//! - Callee feedback keys by `(caller_fn_id, call_end_pc)` (compile-time `.ibc` constants) and
//!   emits a runtime `_cfid == TARGET && _cfm->aot_fn == {prefix}_fn_TARGET` guard with exact
//!   fallback and bit-exact fuel accounting.
//! - A mismatching `.ibc` content hash (`fnv1a64`) causes feedback to be ignored safely.
//!
//! @ref LLP 0023#4-offline-pgo-shape-and-callee-feedback — offline PGO shape & callee feedback

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Site-level inline-cache cardinality & dominant kind observed during offline PGO training.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum IcFeedbackKind {
    /// Never populated during training (cold branch) -> emit compact OOL helper call.
    Cold = 0,
    /// Monomorphic ordinary object `PIC_OWN_INLINE` (1 observed shape).
    MonoOwnInline = 1,
    /// Bimorphic ordinary object `PIC_OWN_INLINE` (2 observed shapes).
    DiOwnInline = 2,
    /// Polymorphic ordinary object `PIC_OWN_INLINE` (3-4 observed shapes).
    PolyOwnInline = 3,
    /// Monomorphic prototype inline read `PIC_PROTO_INLINE` (epoch-guarded).
    MonoProtoInline = 4,
    /// Monomorphic ordinary object overflow read `PIC_OWN_OVERFLOW`.
    MonoOwnOverflow = 5,
    /// Monomorphic absent property read `PIC_ABSENT` (epoch-guarded).
    MonoAbsent = 6,
    /// Monomorphic property addition `PIC_ADD_INLINE` (for `PutById`).
    MonoAddInline = 7,
    /// Synthetic cell / primitive / getter / megamorphic / mixed.
    NonObjOrOther = 8,
}

impl IcFeedbackKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Cold),
            1 => Some(Self::MonoOwnInline),
            2 => Some(Self::DiOwnInline),
            3 => Some(Self::PolyOwnInline),
            4 => Some(Self::MonoProtoInline),
            5 => Some(Self::MonoOwnOverflow),
            6 => Some(Self::MonoAbsent),
            7 => Some(Self::MonoAddInline),
            8 => Some(Self::NonObjOrOther),
            _ => None,
        }
    }
}

/// @ref LLP 0037.000#132 — three unions of observed representation classes.
/// These are hints for emitting guards, never a proof that a class holds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ValueFeedback {
    pub first: u16,
    pub second: u16,
    pub result: u16,
    pub native: u32,
    pub hits: u64,
}

impl ValueFeedback {
    pub const SMI: u16 = 1;
    pub const NUMBER: u16 = 2;
    pub const STRING: u16 = 4;
    pub const BOOL: u16 = 8;
    pub const OBJECT: u16 = 16;
    pub const PLAIN: u16 = 32;
    pub const ARRAY: u16 = 64;
    pub const TYPED: u16 = 128;
    pub const CELL: u16 = 256;
    pub const SYMBOL: u16 = 512;
    pub const UNDEFINED: u16 = 1024;
    pub const NULL: u16 = 2048;
    pub const OTHER: u16 = 4096;
}

/// Parsed offline PGO feedback for one `.ibc` module.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PgoFeedback {
    /// Expected FNV-1a 64-bit hash of the `.ibc` module (`0` = wildcard, e.g. unit tests).
    pub module_hash: u64,
    /// Functions verified (executed) during training; absent IC slots in these functions are `Cold`.
    pub verified_fns: BTreeSet<u32>,
    /// Observed `(fn_id, ic_slot) -> IcFeedbackKind` for populated IC slots.
    pub ic_kinds: BTreeMap<(u32, u8), IcFeedbackKind>,
    /// Monomorphic `(caller_fn_id, call_end_pc) -> (callee_fn_id, hits)` edges.
    pub mono_calls: BTreeMap<(u32, u32), (u32, u64)>,
    /// Opcode start for operands and results, last byte for resolved builtins.
    pub values: BTreeMap<(u32, u32), ValueFeedback>,
}

impl PgoFeedback {
    /// Build an exact-length native selection. Unset entries keep the ordinary VM fallback.
    pub fn observed_mask(&self, count: u32) -> Result<Vec<bool>, String> {
        if self.verified_fns.is_empty() || self.verified_fns.last().is_some_and(|&id| id >= count) {
            return Err("missing or out-of-range observed function IDs in AOT feedback".into());
        }
        let mut mask = vec![false; count as usize];
        for &id in &self.verified_fns {
            mask[id as usize] = true;
        }
        Ok(mask)
    }

    /// Returns `true` when this feedback applies to an `.ibc` with content hash `hash`.
    #[inline]
    pub fn matches_hash(&self, hash: u64) -> bool {
        self.module_hash == 0 || self.module_hash == hash
    }

    /// Look up observed IC feedback for `(fn_id, ic_slot)`.
    /// Returns `Some(IcFeedbackKind::Cold)` if `fn_id` executed during training and `ic_slot` was
    /// never populated; returns `None` if `fn_id` never ran during training.
    #[inline]
    pub fn ic_kind(&self, fn_id: u32, ic_slot: u8) -> Option<IcFeedbackKind> {
        if let Some(&k) = self.ic_kinds.get(&(fn_id, ic_slot)) {
            return Some(k);
        }
        if self.verified_fns.contains(&fn_id) {
            return Some(IcFeedbackKind::Cold);
        }
        None
    }

    /// Look up a monomorphic same-module callee `fn_id` for a call instruction at `(pc, len)`.
    #[inline]
    pub fn mono_callee(&self, caller_fn_id: u32, pc: usize, len: usize) -> Option<u32> {
        if len == 0 {
            return None;
        }
        let end_pc = (pc + len - 1) as u32;
        self.mono_calls.get(&(caller_fn_id, end_pc)).map(|&(cid, _)| cid)
    }

    /// Collect all monomorphic callee `fn_id`s summed by total observed hits.
    pub fn hot_callees(&self) -> BTreeMap<u32, u64> {
        let mut totals = BTreeMap::new();
        for &(cid, hits) in self.mono_calls.values() {
            let entry = totals.entry(cid).or_insert(0u64);
            *entry = entry.saturating_add(hits);
        }
        totals
    }
}

/// Load and parse an offline `.pgo` feedback file from disk.
pub fn load_pgo_feedback(path: &Path) -> Result<PgoFeedback, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read PGO feedback {}: {e}", path.display()))?;
    parse_pgo_feedback(&text)
        .map_err(|e| format!("invalid PGO feedback {}: {e}", path.display()))
}

/// Parse deterministic line-oriented `.pgo` feedback text.
pub fn parse_pgo_feedback(text: &str) -> Result<PgoFeedback, String> {
    let mut fb = PgoFeedback::default();
    let mut saw_hash = false;
    let mut mixed_sites = BTreeSet::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            let r = rest.trim();
            if let Some(hex) = r.strip_prefix("hash=") {
                let hash = u64::from_str_radix(hex.trim(), 16)
                    .map_err(|_| format!("line {}: invalid hash '{hex}'", line_no + 1))?;
                if saw_hash && hash != fb.module_hash {
                    return Err(format!("line {}: conflicting module hash", line_no + 1));
                }
                saw_hash = true;
                fb.module_hash = hash;
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("fn") => {
                let fid: u32 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing fn_id", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid fn_id", line_no + 1))?;
                fb.verified_fns.insert(fid);
            }
            Some("ic") => {
                let fid: u32 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing fn_id", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid fn_id", line_no + 1))?;
                let slot: u8 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing ic_slot", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid ic_slot", line_no + 1))?;
                let kind_u8: u8 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing ic_kind", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid ic_kind", line_no + 1))?;
                let kind = IcFeedbackKind::from_u8(kind_u8)
                    .ok_or_else(|| format!("line {}: unknown ic_kind {kind_u8}", line_no + 1))?;
                fb.verified_fns.insert(fid);
                fb.ic_kinds.insert((fid, slot), kind);
            }
            Some("call") => {
                let caller: u32 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing caller_fn_id", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid caller_fn_id", line_no + 1))?;
                let end_pc: u32 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing call_pc", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid call_pc", line_no + 1))?;
                let callee: u32 = parts
                    .next()
                    .ok_or_else(|| format!("line {}: missing callee_fn_id", line_no + 1))?
                    .parse()
                    .map_err(|_| format!("line {}: invalid callee_fn_id", line_no + 1))?;
                let hits: u64 = parts
                    .next()
                    .unwrap_or("1")
                    .parse()
                    .map_err(|_| format!("line {}: invalid call hits", line_no + 1))?;
                // @ref LLP 0037.000#33 — once a site has two targets, later
                // samples cannot make it monomorphic again.
                let site = (caller, end_pc);
                if hits == 0 || mixed_sites.contains(&site) {
                    continue;
                }
                let (target, count) = fb.mono_calls.entry(site).or_insert((callee, 0));
                if *target == callee {
                    *count = count.saturating_add(hits);
                } else {
                    fb.mono_calls.remove(&site);
                    mixed_sites.insert(site);
                }
            }
            Some("values") => {
                let invalid = || format!("line {}: invalid value feedback", line_no + 1);
                let mut field = || parts.next().ok_or_else(invalid);
                let id: u32 = field()?.parse().map_err(|_| invalid())?;
                let pc: u32 = field()?.parse().map_err(|_| invalid())?;
                let masks: u64 = field()?.parse().map_err(|_| invalid())?;
                let native: u32 = field()?.parse().map_err(|_| invalid())?;
                let hits: u64 = field()?.parse().map_err(|_| invalid())?;
                if parts.next().is_some()
                    || hits == 0
                    || masks & !0x1fff_1fff_1fff != 0
                    || (masks != 0 && native != 0)
                {
                    return Err(invalid());
                }
                // Never select bodies from this table. Duplicate observations
                // can only widen the mask or veto a builtin prediction.
                let seen = fb.values.entry((id, pc)).or_default();
                if seen.hits == 0 {
                    seen.native = native;
                } else if seen.native != native {
                    seen.native = 0;
                }
                seen.hits = seen.hits.saturating_add(hits);
                seen.first |= masks as u16;
                seen.second |= (masks >> 16) as u16;
                seen.result |= (masks >> 32) as u16;
            }
            Some(other) => {
                return Err(format!("line {}: unknown record '{other}'", line_no + 1));
            }
            None => {}
        }
    }
    Ok(fb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_classes_only_widen() {
        let text = concat!(
            "values 3 7 4294967298 0 17\nvalues 3 7 65537 0 1\n",
            "values 2 5 0 133 100\nvalues 2 5 0 43 1\nvalues 2 5 0 133 10\n"
        );
        let fb = parse_pgo_feedback(text).unwrap();
        let s = fb.values[&(3, 7)];
        assert_eq!((s.first, s.second, s.result, s.hits), (3, 1, 1, 18));
        assert_eq!(fb.values[&(2, 5)].native, 0);
        assert!(fb.verified_fns.is_empty());
        for bad in [
            "values 3 7 8192 0 1",
            "values 0 0 1 2 1",
            "values 2 1 0 89 0",
        ] {
            assert!(parse_pgo_feedback(bad).is_err());
        }
    }

    #[test]
    fn observed_functions_include_ic_free_bodies_and_keep_holes() {
        let feedback = parse_pgo_feedback("# hash=ab\nfn 1\nic 3 0 1").unwrap();
        assert_eq!(feedback.observed_mask(5).unwrap(), [false, true, false, true, false]);
        assert!(feedback.observed_mask(3).is_err());
        assert!(PgoFeedback::default().observed_mask(5).is_err());
    }

    #[test]
    fn mixed_calls_stay_excluded_even_after_a_strong_majority() {
        let fb = parse_pgo_feedback(
            "call 3 18 7 1000\ncall 3 18 9 1\ncall 3 18 7 2000\n\
             call 3 19 8 2\ncall 4 18 8 3\ncall 4 20 9 0\n",
        )
        .unwrap();
        assert_eq!(fb.mono_callee(3, 14, 5), None);
        assert_eq!(fb.mono_callee(3, 15, 5), Some(8));
        assert_eq!(fb.mono_callee(4, 14, 5), Some(8));
        assert_eq!(fb.mono_calls.len(), 2);
        assert_eq!(fb.hot_callees(), BTreeMap::from([(8, 5)]));
    }

    #[test]
    fn repeated_target_counts_saturate_and_omitted_counts_default_to_one() {
        let fb = parse_pgo_feedback(
            "call 3 18 7\ncall 3 18 7 4\n\
             call 3 19 8 18446744073709551615\ncall 3 19 8 1\n",
        )
        .unwrap();
        assert_eq!(fb.mono_calls[&(3, 18)], (7, 5));
        assert_eq!(fb.mono_calls[&(3, 19)], (8, u64::MAX));
    }

    #[test]
    fn repeated_hash_headers_must_agree_even_for_an_explicit_wildcard() {
        let fb = parse_pgo_feedback("# hash=ab\ncall 3 18 7\n# hash=00AB\ncall 3 18 7").unwrap();
        assert_eq!(fb.module_hash, 0xab);
        assert_eq!(fb.mono_calls[&(3, 18)], (7, 2));
        for (a, b) in [("ab", "cd"), ("0", "ab"), ("ab", "0")] {
            let err = parse_pgo_feedback(&format!("# hash={a}\n# hash={b}")).unwrap_err();
            assert_eq!(err, "line 2: conflicting module hash");
        }
    }

    #[test]
    fn roundtrip_and_lookup_pgo_feedback() {
        let text = "\
# ibex-pgo-feedback v1
# hash=0123456789abcdef
fn 3
fn 7
ic 3 0 1
ic 3 1 4
call 3 18 7 42
";
        let fb = parse_pgo_feedback(text).unwrap();
        assert!(fb.matches_hash(0x0123_4567_89ab_cdef));
        assert!(!fb.matches_hash(0x1111));
        assert_eq!(fb.ic_kind(3, 0), Some(IcFeedbackKind::MonoOwnInline));
        assert_eq!(fb.ic_kind(3, 1), Some(IcFeedbackKind::MonoProtoInline));
        assert_eq!(fb.ic_kind(3, 2), Some(IcFeedbackKind::Cold));
        assert_eq!(fb.ic_kind(99, 0), None);
        assert_eq!(fb.mono_callee(3, 14, 5), Some(7));
        assert_eq!(fb.mono_callee(3, 14, 4), None);
        assert_eq!(fb.hot_callees().get(&7), Some(&42));
    }
}
