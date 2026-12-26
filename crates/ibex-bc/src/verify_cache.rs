//! Compact per-module `VerifyCache` and deterministic `u32` FxHash map for Stage 2 verification.

use crate::verify_core::{UpvalDemands, UpvalMask};
use std::collections::HashMap;

/// Fast deterministic bijective hasher for dense `u32` function indices (`0..num_functions`).
#[derive(Default, Clone)]
pub(super) struct FxU32Hasher(u64);

impl core::hash::Hasher for FxU32Hasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ (b as u64)).wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline(always)]
    fn write_u32(&mut self, v: u32) {
        let x = (v as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = x ^ (x >> 32);
    }
}

pub(super) type FxU32BuildHasher = core::hash::BuildHasherDefault<FxU32Hasher>;
pub(super) type FxU32Map<V> = HashMap<u32, V, FxU32BuildHasher>;

const COMPACT_VERIFIED: u32 = 1;
const COMPACT_WIDE: u32 = 2;
const COMPACT_PRESENT: u32 = 4;

/// Compact 12-byte cache value (`16 B` with `u32` key in `FxU32Map`, vs `80 B` for a full
/// 256-bit `UpvalDemands`): stores upvalue masks 0..32 inline and spills `>= 32` to `wide`.
#[derive(Debug, Default, Clone, Copy)]
struct CompactDemands {
    cell_lo: u32,
    value_lo: u32,
    flags: u32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CachedDemands {
    pub(super) demands: UpvalDemands,
    pub(super) verified_child: bool,
}

#[derive(Debug, Clone)]
enum DemandStore {
    Sparse(FxU32Map<CompactDemands>),
    Dense(Vec<CompactDemands>),
}

impl Default for DemandStore {
    fn default() -> Self {
        Self::Sparse(FxU32Map::default())
    }
}

/// Per-module memoization cache for converged child `UpvalDemands` across repeated
/// `verify_function_cached` calls on the same immutable `.ibc` module.
///
/// @ref LLP 0007.012#23-per-module-upvaldemands-cache--sparse-bitset-dataflow-verifyrs-modules_rtrs — per-module UpvalDemands cache & sparse RegState
#[derive(Debug, Default, Clone)]
pub struct VerifyCache {
    demands: DemandStore,
    pub(super) wide: Option<Box<FxU32Map<CachedDemands>>>,
}

impl VerifyCache {
    pub fn new(_num_functions: usize) -> Self {
        Self::default()
    }

    /// Allocate a flat `Vec`-indexed cache for eager whole-module verification, avoiding hash
    /// probes and table growth across dense `0..num_functions` traversals.
    pub(super) fn new_dense(num_functions: usize) -> Self {
        Self {
            demands: DemandStore::Dense(vec![CompactDemands::default(); num_functions]),
            wide: None,
        }
    }

    #[inline(always)]
    fn lookup_compact(&self, fn_id: u32) -> Option<CompactDemands> {
        match &self.demands {
            DemandStore::Sparse(m) => m.get(&fn_id).copied(),
            DemandStore::Dense(v) => v
                .get(fn_id as usize)
                .copied()
                .filter(|e| (e.flags & COMPACT_PRESENT) != 0),
        }
    }

    /// True for a child already checked in full during demand inference.
    /// Only valid for functions of the immutable module owning this cache.
    #[inline]
    pub fn verified_child(&self, fn_id: u32) -> bool {
        self.lookup_compact(fn_id)
            .is_some_and(|e| (e.flags & COMPACT_VERIFIED) != 0)
    }

    #[inline]
    pub(super) fn get(&self, fn_id: u32) -> Option<UpvalDemands> {
        let e = self.lookup_compact(fn_id)?;
        if (e.flags & COMPACT_WIDE) == 0 {
            Some(UpvalDemands {
                cell: UpvalMask {
                    w0: u64::from(e.cell_lo),
                    w1: 0,
                    w2: 0,
                    w3: 0,
                },
                value: UpvalMask {
                    w0: u64::from(e.value_lo),
                    w1: 0,
                    w2: 0,
                    w3: 0,
                },
            })
        } else {
            self.wide
                .as_deref()
                .and_then(|w| w.get(&fn_id).map(|c| c.demands))
        }
    }

    #[inline]
    pub(super) fn set(&mut self, fn_id: u32, demands: UpvalDemands, verified_child: bool) {
        let hi_bits = (demands.cell.w0 >> 32)
            | demands.cell.w1
            | demands.cell.w2
            | demands.cell.w3
            | (demands.value.w0 >> 32)
            | demands.value.w1
            | demands.value.w2
            | demands.value.w3;
        let mut flags = COMPACT_PRESENT | u32::from(verified_child);
        let entry = if hi_bits == 0 {
            CompactDemands {
                cell_lo: demands.cell.w0 as u32,
                value_lo: demands.value.w0 as u32,
                flags,
            }
        } else {
            flags |= COMPACT_WIDE;
            self.wide.get_or_insert_with(Default::default).insert(
                fn_id,
                CachedDemands {
                    demands,
                    verified_child,
                },
            );
            CompactDemands {
                cell_lo: 0,
                value_lo: 0,
                flags,
            }
        };
        match &mut self.demands {
            DemandStore::Sparse(m) => {
                m.insert(fn_id, entry);
            }
            DemandStore::Dense(v) => {
                if let Some(slot) = v.get_mut(fn_id as usize) {
                    *slot = entry;
                }
            }
        }
    }
}
