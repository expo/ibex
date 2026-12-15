/// Nursery size while long-lived groups bypass it. Survival is still sampled at the default size.
pub(crate) const PRETENURING_NURSERY_BYTES: u32 = 16 * 1024 * 1024;
/// Minors that copy less than this cost next to nothing. Growing the nursery for them would only
/// raise RSS and push allocation out of the L2 cache.
pub(crate) const NURSERY_GROWTH_MIN_PROMOTED: u32 = 48 * 1024;
/// Majors closer together than this keep the retired old semi-space committed.
pub(crate) const RETAIN_OLD_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GcProfile {
    /// Conservative RSS for interpreter, embedding, multi-isolate hosts, and `--aot-size`:
    /// fixed 4 MiB nursery, immediate `madvise(DONTNEED)`, no pretenuring or parallel GC pool.
    #[default]
    Compact,
    /// High-throughput profile for standalone AOT speed binaries: adaptive nursery (up to 64 MiB),
    /// `RETAIN_OLD_WINDOW` semi-space retention, pretenure credit, and parallel STW major GC.
    Throughput,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct HeapLayout {
    pub max_heap_bytes: usize,
    pub nursery_start: u32,
    pub nursery_end: u32,
    pub old_a_start: u32,
    pub old_b_start: u32,
    pub old_space_size: u32,
    pub cage_len: usize,
}

impl HeapLayout {
    #[inline]
    pub const fn old_start_for(self, old_in_b: bool) -> u32 {
        if old_in_b {
            self.old_b_start
        } else {
            self.old_a_start
        }
    }
}

impl super::Heap {
    /// Pure single-source cage geometry calculation shared by `Heap::new_with_hardened_va` and
    /// pre-validation `IBS0` snapshot checks (`LLP 0028.003` §2.1).
    ///
    /// @ref LLP 0028.003#21-pre-validation-geometryalignment-check-quadratic-amplification-cap--fallible-snapshotcells-gcrs-gc_snapshotrs-snapshot_validate_restorers — shared Heap::compute_layout
    pub fn compute_layout(max_heap_bytes: usize) -> Result<HeapLayout, &'static str> {
        let max_heap_bytes = max_heap_bytes.max(4 * 1024 * 1024);
        if max_heap_bytes > (u32::MAX as usize) {
            return Err("max_heap_bytes exceeds 32-bit offset space");
        }
        let nursery_size = super::DEFAULT_NURSERY_BYTES.min((max_heap_bytes / 8) as u32) & !4095;
        let nursery_start = super::TEMPLATE_END;
        let nursery_end = nursery_start
            .checked_add(nursery_size)
            .ok_or("nursery layout overflow")?;
        let old_space_size = ((max_heap_bytes as u32) & !4095).max(2 * 1024 * 1024);
        let old_a_start = nursery_end;
        let old_b_start = old_a_start
            .checked_add(old_space_size)
            .ok_or("old semi-space layout overflow")?;
        let cage_len = (old_b_start as usize)
            .checked_add(old_space_size as usize)
            .ok_or("cage layout overflow")?;
        if cage_len > (u32::MAX as usize) {
            return Err("cage exceeds 32-bit offset space");
        }
        Ok(HeapLayout {
            max_heap_bytes,
            nursery_start,
            nursery_end,
            old_a_start,
            old_b_start,
            old_space_size,
            cage_len,
        })
    }

    /// [`Self::compute_layout`] plus the reserve that `GcProfile::Throughput` grows the nursery into.
    pub fn throughput_layout(max_heap_bytes: usize) -> Result<HeapLayout, &'static str> {
        let mut layout = Self::compute_layout(max_heap_bytes)?;
        let extra = (((max_heap_bytes / 8).min(64 * 1024 * 1024) as u32) & !4095)
            .saturating_sub(super::DEFAULT_NURSERY_BYTES);
        if layout.cage_len <= (u32::MAX - extra) as usize {
            // Both starts are below cage_len. No page is touched by the reservation.
            layout.old_a_start += extra;
            layout.old_b_start += extra;
            layout.cage_len += extra as usize;
        }
        Ok(layout)
    }

    pub fn new_with_profile(
        max_heap_bytes: usize,
        hardened_va: bool,
        profile: GcProfile,
    ) -> Result<Self, &'static str> {
        let layout = match profile {
            GcProfile::Compact => Self::compute_layout(max_heap_bytes)?,
            GcProfile::Throughput => Self::throughput_layout(max_heap_bytes)?,
        };
        let mut heap = Self::new_from_layout(layout, hardened_va)?;
        heap.gc_profile = profile;
        Ok(heap)
    }

    /// A major starts a new survival sample at the default nursery size.
    pub(super) fn reset_survival(&mut self) {
        self.charged_after_major = self.charged_bytes();
        self.pretenure_credit = 0;
        self.pretenure_renew = (0, 0);
        self.pretenured_since_minor = false;
        self.low_survival_streak = 0;
        self.nursery_end = self.old_a_start.min(self.nursery_start + super::DEFAULT_NURSERY_BYTES);
    }

    /// Adapt the nursery and the pretenuring credit to what a finished minor promoted.
    pub(super) fn resample_survival(&mut self, scan_start: u32) {
        // Resample survival only when the nursery actually saw the workload (not while
        // `try_pretenure_group` bypassed the nursery with long-lived groups).
        if self.gc_profile == GcProfile::Throughput && !self.pretenured_since_minor {
            let promoted = self.old_ptr - scan_start;
            let capacity = self.nursery_end - self.nursery_start;
            let max_cap = self.old_a_start - self.nursery_start;
            let base_cap = super::DEFAULT_NURSERY_BYTES.min(max_cap);
            if promoted < capacity / 8 && capacity < max_cap {
                if promoted >= NURSERY_GROWTH_MIN_PROMOTED {
                    self.low_survival_streak = self.low_survival_streak.saturating_add(1);
                }
                if self.low_survival_streak >= 3 {
                    self.nursery_end = self.nursery_start + capacity.saturating_mul(2).min(max_cap);
                    self.low_survival_streak = 0;
                }
            } else {
                self.low_survival_streak = 0;
                if promoted >= capacity / 2 {
                    self.nursery_end = self.nursery_start + base_cap;
                }
            }
            self.pretenure_credit = if promoted >= capacity / 2 {
                let volumes = if promoted >= capacity - capacity / 8 { 32 } else { 8 };
                capacity.saturating_mul(volumes).min(self.old_space_size / 4)
            } else {
                0
            };
            self.pretenure_renew = (self.pretenure_credit, 3);
        } else {
            self.low_survival_streak = 0;
        }
        self.pretenured_since_minor = false;
    }
}

#[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
impl super::Heap {
    /// @ref LLP 0029#3.5 — leave the initial nursery and both semispace sizes intact.
    /// The caller must use the same layout for snapshot validation and construction.
    pub fn growable_layout(max_heap_bytes: usize) -> Result<HeapLayout, &'static str> {
        let mut layout = Self::compute_layout(max_heap_bytes)?;
        // Keep the widened nursery within one eighth of the heap cap.
        // The separate old-generation collection target need not be active.
        const WIDE: u32 = 8 * super::DEFAULT_NURSERY_BYTES;
        const EXTRA: u32 = WIDE - super::DEFAULT_NURSERY_BYTES;
        if WIDE <= layout.old_space_size / 8 && layout.cage_len <= (u32::MAX - EXTRA) as usize {
            // Both starts are below cage_len. No page is touched by the reservation.
            layout.old_a_start += EXTRA;
            layout.old_b_start += EXTRA;
            layout.cage_len += EXTRA as usize;
        }
        Ok(layout)
    }

    /// Reserve space for nursery growth on large, non-hardened JIT heaps.
    pub fn new_with_nursery_growth(max_heap_bytes: usize) -> Result<Self, &'static str> {
        Self::new_from_layout(Self::growable_layout(max_heap_bytes)?, false)
    }

    /// @ref LLP 0029#3.5 — sample only completed, almost full minor collections.
    pub(super) fn consider_nursery_growth(&mut self, previous_top: u32, scan_start: u32) {
        if self.gc_profile == GcProfile::Throughput || self.nursery_end == self.old_a_start {
            return;
        }
        let used = previous_top - self.nursery_start;
        let promoted = self.old_ptr - scan_start;
        // Empty nurseries are already cheap. Near-total survival and old
        // reservations instead favor small pauses and early pretenuring.
        let moderate = !self.gc_stress
            && self.old_reserved == 0
            && used >= 3 * super::DEFAULT_NURSERY_BYTES / 4
            && promoted > used / 4
            && promoted < 3 * used / 4;
        if moderate && self.moderate_survival {
            self.nursery_end = self.old_a_start;
        }
        self.moderate_survival = moderate;
    }

    pub(super) fn reset_growth_after_compaction(&mut self) {
        self.nursery_end = self.old_a_start.min(self.nursery_start + super::DEFAULT_NURSERY_BYTES);
        self.moderate_survival = false;
        self.old_reserved = 0;
        if self.old_gc_target != 0 {
            self.enable_old_growth_gc();
        }
    }
}
