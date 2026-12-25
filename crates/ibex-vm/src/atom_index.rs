//! Single-storage open-addressed index map for [`crate::string::AtomTable`].
//!
//! Stores only `u32` atom indices into `AtomTable::names: Vec<String>`, eliminating the
//! duplicate `String` heap allocation per interned atom while retaining randomized
//! `SeededAtomBuildHasher` protection against HashDoS.

use crate::shape::SeededAtomBuildHasher;
use core::hash::BuildHasher;

const EMPTY: u32 = u32::MAX;

#[derive(Clone)]
pub(crate) struct AtomIndexMap {
    buckets: Vec<u32>,
    len: usize,
    hasher: SeededAtomBuildHasher,
}

impl AtomIndexMap {
    pub(crate) fn with_capacity_and_hasher(cap: usize, hasher: SeededAtomBuildHasher) -> Self {
        let buckets_len = if cap == 0 {
            0
        } else {
            // Keep initial load factor <= 0.70.
            let needed = cap.saturating_mul(10).div_ceil(7).max(16);
            needed.next_power_of_two()
        };
        Self {
            buckets: vec![EMPTY; buckets_len],
            len: 0,
            hasher,
        }
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn hasher(&self) -> &SeededAtomBuildHasher {
        &self.hasher
    }

    #[inline]
    fn hash_str(&self, s: &str) -> usize {
        self.hasher.hash_one(s) as usize
    }

    #[inline]
    pub(crate) fn get(&self, names: &[String], key: &str) -> Option<u32> {
        if self.buckets.is_empty() {
            return None;
        }
        let mask = self.buckets.len() - 1;
        let mut idx = self.hash_str(key) & mask;
        loop {
            let entry = self.buckets[idx];
            if entry == EMPTY {
                return None;
            }
            if names[entry as usize] == key {
                return Some(entry);
            }
            idx = (idx + 1) & mask;
        }
    }

    #[inline]
    pub(crate) fn contains_key(&self, names: &[String], key: &str) -> bool {
        self.get(names, key).is_some()
    }

    pub(crate) fn insert(&mut self, names: &[String], id: u32) {
        debug_assert_ne!(id, EMPTY);
        if (self.len + 1) * 10 > self.buckets.len() * 7 {
            let new_cap = (self.buckets.len() * 2).max(16);
            self.rehash(names, new_cap);
        }
        let key = &names[id as usize];
        let mask = self.buckets.len() - 1;
        let mut idx = self.hash_str(key) & mask;
        loop {
            let entry = self.buckets[idx];
            if entry == EMPTY {
                self.buckets[idx] = id;
                self.len += 1;
                return;
            }
            if names[entry as usize] == *key {
                self.buckets[idx] = id;
                return;
            }
            idx = (idx + 1) & mask;
        }
    }

    /// Remove `id` (whose text must still reside at `names[id as usize]`) using backward-shift
    /// deletion so probe chains remain compact without tombstones.
    pub(crate) fn remove(&mut self, names: &[String], id: u32) -> bool {
        if self.buckets.is_empty() {
            return false;
        }
        let key = &names[id as usize];
        let mask = self.buckets.len() - 1;
        let mut idx = self.hash_str(key) & mask;
        loop {
            let entry = self.buckets[idx];
            if entry == EMPTY {
                return false;
            }
            if entry == id {
                break;
            }
            idx = (idx + 1) & mask;
        }
        self.len -= 1;
        let mut hole = idx;
        let mut cur = (hole + 1) & mask;
        loop {
            let entry = self.buckets[cur];
            if entry == EMPTY {
                self.buckets[hole] = EMPTY;
                return true;
            }
            let home = self.hash_str(&names[entry as usize]) & mask;
            let dist_hole = hole.wrapping_sub(home) & mask;
            let dist_cur = cur.wrapping_sub(home) & mask;
            if dist_hole < dist_cur {
                self.buckets[hole] = entry;
                hole = cur;
            }
            cur = (cur + 1) & mask;
        }
    }

    #[cold]
    #[inline(never)]
    fn rehash(&mut self, names: &[String], new_cap: usize) {
        let mut new_buckets = vec![EMPTY; new_cap];
        let mask = new_cap - 1;
        for &entry in &self.buckets {
            if entry == EMPTY {
                continue;
            }
            let mut idx = self.hash_str(&names[entry as usize]) & mask;
            while new_buckets[idx] != EMPTY {
                idx = (idx + 1) & mask;
            }
            new_buckets[idx] = entry;
        }
        self.buckets = new_buckets;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom_index_map_insert_rehash_and_backward_shift_remove() {
        let mut names: Vec<String> = Vec::new();
        let mut map = AtomIndexMap::with_capacity_and_hasher(4, SeededAtomBuildHasher::new());

        for i in 0..500u32 {
            names.push(format!("prop_{i}"));
            map.insert(&names, i);
        }
        assert_eq!(map.len, 500);
        for i in 0..500u32 {
            assert_eq!(map.get(&names, &format!("prop_{i}")), Some(i));
        }

        // Remove every even entry to stress backward-shift chains and table wrap-around.
        for i in (0..500u32).step_by(2) {
            assert!(map.remove(&names, i));
            assert!(!map.remove(&names, i));
        }
        assert_eq!(map.len, 250);
        for i in 0..500u32 {
            let expected = if i % 2 == 0 { None } else { Some(i) };
            assert_eq!(map.get(&names, &format!("prop_{i}")), expected);
        }

        // Reinsert removed keys and verify all 500 resolve cleanly.
        for i in (0..500u32).step_by(2) {
            map.insert(&names, i);
        }
        assert_eq!(map.len, 500);
        for i in 0..500u32 {
            assert_eq!(map.get(&names, &format!("prop_{i}")), Some(i));
        }
    }
}
