//! Compact outgoing transition storage on a [`Shape`](super::Shape).
//!
//! Most non-root shapes have 0 or 1 child (linear property chains); storing up to one
//! transition inline avoids heap allocation/deallocation on every shape created and rewound
//! during request turns while keeping `Shape` compact. Wide hub shapes (such as the root
//! empty object shape with thousands of outgoing first-property edges) promote once past
//! `INDEX_PROMOTE_THRESHOLD` to a flat power-of-two open-addressing index over the entry
//! `Vec`, preserving O(1) slice access and O(delta) `truncate` while eliminating O(N)
//! linear scans on every property transition.
//!
//! @ref LLP 0007.014#21-compact-shapetransitions-shallow-derive_with_attrs_cleared--pre-marked-web-prototypes-shapers-ibex-web-core — inline single-child transitions

const INDEX_PROMOTE_THRESHOLD: usize = 16;

#[inline(always)]
fn transition_hash(key: u32, attrs: u8) -> usize {
    let mut h = key.wrapping_mul(0x9e37_79b9) ^ u32::from(attrs).wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h as usize
}

#[derive(Clone, Debug)]
pub struct IndexedTransitions {
    entries: Vec<(u32, u8, u32)>,
    /// Power-of-two open-addressing table storing `entry_index + 1` (`0` = empty).
    buckets: Vec<u32>,
}

impl IndexedTransitions {
    fn from_vec(entries: Vec<(u32, u8, u32)>) -> Self {
        let mut out = Self {
            entries,
            buckets: Vec::new(),
        };
        out.rebuild_buckets();
        out
    }

    fn rebuild_buckets(&mut self) {
        let cap = (self.entries.len().saturating_mul(2))
            .next_power_of_two()
            .max(64);
        self.buckets.clear();
        self.buckets.resize(cap, 0);
        let mask = cap - 1;
        for (i, &(k, a, _)) in self.entries.iter().enumerate() {
            let mut slot = transition_hash(k, a) & mask;
            while self.buckets[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            self.buckets[slot] = (i as u32) + 1;
        }
    }

    #[inline]
    fn lookup(&self, key: u32, attrs: u8) -> Option<u32> {
        let mask = self.buckets.len() - 1;
        let mut slot = transition_hash(key, attrs) & mask;
        loop {
            let idx_p1 = self.buckets[slot];
            if idx_p1 == 0 {
                return None;
            }
            let (k, a, child) = self.entries[(idx_p1 - 1) as usize];
            if k == key && a == attrs {
                return Some(child);
            }
            slot = (slot + 1) & mask;
        }
    }

    #[inline]
    fn push(&mut self, entry: (u32, u8, u32)) {
        let idx = self.entries.len();
        self.entries.push(entry);
        if self.entries.len().saturating_mul(2) > self.buckets.len() {
            self.rebuild_buckets();
            return;
        }
        let mask = self.buckets.len() - 1;
        let mut slot = transition_hash(entry.0, entry.1) & mask;
        while self.buckets[slot] != 0 {
            slot = (slot + 1) & mask;
        }
        self.buckets[slot] = (idx as u32) + 1;
    }

    /// O(delta) reverse-pop truncation. Because entries are always inserted in index order,
    /// no older entry (`< idx_p1`) can have probed past the slot occupied by the tail entry,
    /// so clearing each popped entry's bucket directly preserves probe chains without tombstones.
    #[inline]
    fn truncate(&mut self, len: usize) {
        let mask = self.buckets.len() - 1;
        while self.entries.len() > len {
            let idx_p1 = self.entries.len() as u32;
            let (k, a, _) = self.entries.pop().unwrap();
            let mut slot = transition_hash(k, a) & mask;
            while self.buckets[slot] != idx_p1 {
                slot = (slot + 1) & mask;
            }
            self.buckets[slot] = 0;
        }
    }
}

/// Compact outgoing transition storage on a [`Shape`](super::Shape).
#[derive(Clone, Debug, Default)]
pub enum ShapeTransitions {
    #[default]
    Empty,
    One([(u32, u8, u32); 1]),
    Many(Box<Vec<(u32, u8, u32)>>),
    Indexed(Box<IndexedTransitions>),
}

impl ShapeTransitions {
    #[inline]
    pub fn from_vec(v: Vec<(u32, u8, u32)>) -> Self {
        match v.len() {
            0 => Self::Empty,
            1 => Self::One([v[0]]),
            n if n <= INDEX_PROMOTE_THRESHOLD => Self::Many(Box::new(v)),
            _ => Self::Indexed(Box::new(IndexedTransitions::from_vec(v))),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::One(_) => false,
            Self::Many(v) => v.is_empty(),
            Self::Indexed(idx) => idx.entries.is_empty(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::One(_) => 1,
            Self::Many(v) => v.len(),
            Self::Indexed(idx) => idx.entries.len(),
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[(u32, u8, u32)] {
        match self {
            Self::Empty => &[],
            Self::One(arr) => arr.as_slice(),
            Self::Many(v) => v.as_slice(),
            Self::Indexed(idx) => idx.entries.as_slice(),
        }
    }

    /// Look up the child shape ID for `(key, attrs)` in O(1) expected time.
    #[inline]
    pub fn lookup(&self, key: u32, attrs: u8) -> Option<u32> {
        match self {
            Self::Empty => None,
            Self::One(arr) => {
                let (k, a, child) = arr[0];
                (k == key && a == attrs).then_some(child)
            }
            Self::Many(v) => {
                for &(k, a, child) in v.as_slice() {
                    if k == key && a == attrs {
                        return Some(child);
                    }
                }
                None
            }
            Self::Indexed(idx) => idx.lookup(key, attrs),
        }
    }

    #[inline]
    pub fn push(&mut self, entry: (u32, u8, u32)) {
        match self {
            Self::Empty => *self = Self::One([entry]),
            Self::One(arr) => {
                let first = arr[0];
                let mut v = Vec::with_capacity(4);
                v.push(first);
                v.push(entry);
                *self = Self::Many(Box::new(v));
            }
            Self::Many(v) => {
                v.push(entry);
                if v.len() > INDEX_PROMOTE_THRESHOLD {
                    let entries = core::mem::take(v.as_mut());
                    *self = Self::Indexed(Box::new(IndexedTransitions::from_vec(entries)));
                }
            }
            Self::Indexed(idx) => idx.push(entry),
        }
    }

    #[inline]
    pub fn truncate(&mut self, len: usize) {
        match self {
            Self::Empty => {}
            Self::One(_) => {
                if len == 0 {
                    *self = Self::Empty;
                }
            }
            Self::Many(v) => {
                v.truncate(len);
                if v.is_empty() {
                    *self = Self::Empty;
                } else if v.len() == 1 {
                    *self = Self::One([v[0]]);
                }
            }
            Self::Indexed(idx) => {
                if len <= INDEX_PROMOTE_THRESHOLD {
                    idx.entries.truncate(len);
                    let entries = core::mem::take(&mut idx.entries);
                    *self = Self::from_vec(entries);
                } else {
                    idx.truncate(len);
                }
            }
        }
    }

    #[inline]
    pub fn retain<F: FnMut(&(u32, u8, u32)) -> bool>(&mut self, mut f: F) {
        match self {
            Self::Empty => {}
            Self::One(arr) => {
                if !f(&arr[0]) {
                    *self = Self::Empty;
                }
            }
            Self::Many(v) => {
                v.retain(f);
                if v.is_empty() {
                    *self = Self::Empty;
                } else if v.len() == 1 {
                    *self = Self::One([v[0]]);
                }
            }
            Self::Indexed(idx) => {
                idx.entries.retain(f);
                if idx.entries.len() <= INDEX_PROMOTE_THRESHOLD {
                    let entries = core::mem::take(&mut idx.entries);
                    *self = Self::from_vec(entries);
                } else {
                    idx.rebuild_buckets();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_looks_up_truncates_and_retains_across_threshold() {
        let mut t = ShapeTransitions::Empty;
        assert_eq!(t.lookup(1, 7), None);
        for i in 0..40u32 {
            t.push((i * 3, (i & 7) as u8, 100 + i));
        }
        assert!(matches!(t, ShapeTransitions::Indexed(_)));
        assert_eq!(t.len(), 40);
        for i in 0..40u32 {
            assert_eq!(t.lookup(i * 3, (i & 7) as u8), Some(100 + i));
            assert_eq!(t.lookup(i * 3, ((i + 1) & 7) as u8), None);
        }
        t.retain(|&(k, _, _)| k % 6 == 0);
        assert_eq!(t.len(), 20);
        assert!(matches!(t, ShapeTransitions::Indexed(_)));
        for i in 0..40u32 {
            let expected = if i % 2 == 0 { Some(100 + i) } else { None };
            assert_eq!(t.lookup(i * 3, (i & 7) as u8), expected);
        }
        t.truncate(10);
        assert!(matches!(t, ShapeTransitions::Many(_)));
        assert_eq!(t.len(), 10);
        for j in 0..10u32 {
            let i = j * 2;
            assert_eq!(t.lookup(i * 3, (i & 7) as u8), Some(100 + i));
        }
        t.truncate(1);
        assert!(matches!(t, ShapeTransitions::One(_)));
        assert_eq!(t.lookup(0, 0), Some(100));
        t.truncate(0);
        assert!(matches!(t, ShapeTransitions::Empty));
        assert_eq!(t.lookup(0, 0), None);
    }

    #[test]
    fn randomized_push_truncate_retain_matches_vec() {
        let mut state: u64 = 0x517c_c1b7_2722_0a95;
        let mut next_u32 = || -> u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u32
        };

        let mut t = ShapeTransitions::Empty;
        let mut reference: Vec<(u32, u8, u32)> = Vec::new();
        let mut next_child = 10u32;

        // Warm past threshold, then mix pushes, O(delta) truncates, retains, and lookups.
        for _ in 0..1_500 {
            let op = next_u32() % 10;
            if op < 6 || reference.len() < 24 {
                let k = next_u32() % 200;
                let a = (next_u32() & 7) as u8;
                if !reference.iter().any(|&(ek, ea, _)| ek == k && ea == a) {
                    let e = (k, a, next_child);
                    next_child += 1;
                    t.push(e);
                    reference.push(e);
                }
            } else if op < 9 {
                let drop_n = (next_u32() as usize) % (reference.len().min(32) + 1);
                let new_len = reference.len() - drop_n;
                t.truncate(new_len);
                reference.truncate(new_len);
            } else {
                let mod_k = (next_u32() % 5) + 2;
                t.retain(|&(k, _, _)| k % mod_k != 0);
                reference.retain(|&(k, _, _)| k % mod_k != 0);
            }
            assert_eq!(t.as_slice(), reference.as_slice());
            for &(k, a, child) in &reference {
                assert_eq!(t.lookup(k, a), Some(child));
            }
            let probe_k = next_u32() % 220;
            let probe_a = (next_u32() & 7) as u8;
            let expected = reference
                .iter()
                .find_map(|&(k, a, c)| (k == probe_k && a == probe_a).then_some(c));
            assert_eq!(t.lookup(probe_k, probe_a), expected);
        }
    }
}
