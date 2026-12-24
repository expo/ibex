use std::time::{Duration, Instant};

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

    /// Move both old spaces up by `extra` bytes of untouched nursery space, if the cage has room.
    const fn reserve_nursery(mut self, extra: u32) -> Self {
        if self.cage_len <= (u32::MAX - extra) as usize {
            self.old_a_start += extra;
            self.old_b_start += extra;
            self.cage_len += extra as usize;
        }
        self
    }
}

/// Pages that a major collection may keep stay committed for at most this long after it.
const RETAIN_OLD: Duration = Duration::from_secs(1);

/// Committed pages of the old spaces without live data.
#[derive(Default)]
pub(super) struct RetiredOld {
    /// The space that the last major collection left.
    range: Option<(u32, u32)>,
    /// End of the pages above the live data of the active space, from its time as `range`.
    active_end: u32,
    last_major: Option<Instant>,
}

/// Largest size an adaptive nursery can reach. It bounds the longest minor pause.
const ADAPTIVE_NURSERY_BYTES: u32 = 32 << 20;

impl super::Heap {
    /// Reserve up to one eighth of the heap cap for the nursery without touching its pages.
    /// @ref LLP 0004#adaptive-nursery — start at the default size and keep both semispace sizes
    pub fn adaptive_layout(max_heap_bytes: usize) -> Result<HeapLayout, &'static str> {
        let layout = Self::compute_layout(max_heap_bytes)?;
        let extra = ((layout.old_space_size / 8) & !4095)
            .min(ADAPTIVE_NURSERY_BYTES)
            .saturating_sub(super::DEFAULT_NURSERY_BYTES);
        Ok(layout.reserve_nursery(extra))
    }

    pub fn new_with_adaptive_nursery(max_heap_bytes: usize) -> Result<Self, &'static str> {
        let mut heap = Self::new_from_layout(Self::adaptive_layout(max_heap_bytes)?, false)?;
        heap.adaptive_nursery = true;
        Ok(heap)
    }

    /// Double the nursery after three minors of a half-full nursery or more that each copied
    /// little, but not nearly nothing.
    /// Return to the default size as soon as half of it survives.
    pub(super) fn adapt_nursery(&mut self, previous_top: u32, scan_start: u32) {
        // Copying less than this is already cheap.
        const MIN_PROMOTED: u32 = 48 << 10;
        if !self.adaptive_nursery {
            return;
        }
        let promoted = self.old_ptr - scan_start;
        let size = self.nursery_end - self.nursery_start;
        if promoted < size / 8 {
            let used = previous_top - self.nursery_start;
            self.low_survival += u8::from(promoted >= MIN_PROMOTED && used >= size / 2);
            if self.low_survival == 3 {
                self.nursery_end = self.old_a_start.min(self.nursery_end + size);
                self.low_survival = 0;
            }
            return;
        }
        self.low_survival = 0;
        let end = self.nursery_start + super::DEFAULT_NURSERY_BYTES;
        if promoted >= size / 2 && self.nursery_end > end {
            self.nursery_end = end;
            if self.nursery_hwm > end {
                self.cage.advise_dontneed(end as usize, (self.nursery_hwm - end) as usize);
                self.nursery_hwm = end;
            }
        }
    }

    /// Keep the large-cell cutoff independent of growth and collection history.
    #[inline]
    pub fn nursery_cell_limit(&self) -> usize {
        (self.old_a_start - self.nursery_start).min(super::DEFAULT_NURSERY_BYTES) as usize / 4
    }

    /// Optional old-generation allocation. Never collects or latches OOM.
    pub fn try_alloc_old(&mut self, size: usize) -> Option<super::HeapPtr32> {
        let size = u32::try_from(size.checked_add(7)?).ok()? & !7;
        if self.is_poisoned() || self.gc_stress || self.remembered_overflow || size == 0 || self.direct.active { return None; }
        if self.charged_bytes().checked_add(size as usize)? > self.max_heap_bytes { return None; }
        let ptr = self.alloc_old_raw(size as usize)?;
        #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
        if self.old_gc_target != 0 || self.old_a_start > self.nursery_start + super::DEFAULT_NURSERY_BYTES {
            self.old_reserved += size;
        }
        Some(ptr)
    }

    /// Return the pages of the space a major collection left, unless collections follow each other
    /// closely. The next one then copies into exactly these pages.
    /// @ref LLP 0004#retired-old-space — no page faults on every page between busy majors
    pub(super) fn retire_old_space(&mut self, start: u32, end: u32) {
        let now = Instant::now();
        let last = self.retired.last_major.replace(now);
        // Pages of the space being left that this cycle did not reach again are stale, so what is
        // kept follows the last cycle down and never stays at an earlier peak.
        let stale = core::mem::take(&mut self.retired.active_end);
        self.drop_pages(end, stale);
        self.retired.active_end = self.retired.range.replace((start, end)).map_or(0, |r| r.1);
        if !self.adaptive_nursery || last.is_none_or(|t| now - t >= RETAIN_OLD) {
            self.release_old_pages();
        }
    }

    pub fn release_old_pages(&mut self) {
        let top = if self.direct.active { self.nursery_end } else { self.old_ptr };
        let active = (top, core::mem::take(&mut self.retired.active_end));
        for (start, end) in [self.retired.range.take().unwrap_or_default(), active] {
            self.drop_pages(start, end);
        }
    }

    /// Debug builds and GC stress poison what they would return, so a stale read still finds 0xDE.
    fn drop_pages(&self, start: u32, end: u32) {
        if cfg!(debug_assertions) || self.gc_stress {
            self.poison_range(start, end);
        } else if end > start {
            self.cage.advise_dontneed(start as usize, (end - start) as usize);
        }
    }

    /// Called at every fuel refill, so a program that stopped collecting returns the pages too.
    #[inline]
    pub fn release_stale_old_pages(&mut self) {
        if self.retained_old_bytes() > 0
            && self.retired.last_major.is_none_or(|t| t.elapsed() >= RETAIN_OLD)
        {
            self.release_old_pages();
        }
    }

    pub fn retained_old_bytes(&self) -> usize {
        self.retired.range.map_or(0, |(start, end)| (end - start) as usize)
            + self.retired.active_end.saturating_sub(self.old_ptr) as usize
    }

    /// @ref LLP 0029#3.5 — bound physical growth between compactions on large JIT heaps.
    /// Use the actual live set on both fresh and restored heaps. A zero target opts out.
    #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
    pub fn enable_old_growth_gc(&mut self) {
        if self.old_space_size > super::GROWTH_FLOOR && !self.cage.is_hardened_va() {
            let live = self.old_ptr - self.active_old_start();
            self.old_gc_target = super::GROWTH_FLOOR.max(live.saturating_mul(2));
            self.old_reserved = 0;
        }
    }

    /// Active old-space bytes currently occupied, including any open adaptive-nursery direct window.
    #[inline]
    pub(super) fn active_old_used(&self) -> u32 {
        let top = if self.direct.active {
            self.nursery_ptr
        } else {
            self.old_ptr
        };
        top.saturating_sub(self.active_old_start())
    }

    /// Configure a proactive old-generation compaction floor for long-lived mobile/embedder heaps.
    ///
    /// At allocation safepoints (both small-cell nursery overflow and large-cell old-space
    /// allocations), once active old-gen occupancy reaches
    /// `max(floor_bytes, 2 * last_compacted_live_bytes)`, `alloc_gc` triggers a major collection
    /// and releases retired semi-space pages instead of letting old space grow all the way to
    /// `max_heap_bytes`. Non-zero values are rounded up to 4 KiB pages (clamped to `old_space_size`);
    /// passing `0` disables proactive compaction (default).
    ///
    /// @ref LLP 0001#32-ios-safe-heap-cage-and-stop-the-world-generational-gc -- proactive old-gen compaction floor
    pub fn set_old_compact_floor(&mut self, floor_bytes: usize) {
        let floor = if floor_bytes == 0 {
            0
        } else {
            (floor_bytes
                .saturating_add(4095)
                .min(self.old_space_size as usize) as u32)
                & !4095
        };
        self.old_compact_floor = floor;
        if floor == 0 {
            self.old_compact_target = 0;
        } else {
            let live = self.active_old_used();
            self.old_compact_target = floor
                .max(live.saturating_mul(2))
                .min(self.old_space_size);
        }
    }

    pub(super) fn reset_growth_after_compaction(&mut self) {
        self.nursery_end = self.old_a_start.min(self.nursery_start + super::DEFAULT_NURSERY_BYTES);
        self.low_survival = 0;
        if self.old_compact_floor != 0 {
            let live = self.active_old_used();
            self.old_compact_target = self
                .old_compact_floor
                .max(live.saturating_mul(2))
                .min(self.old_space_size);
        }
        #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
        {
            self.moderate_survival = false;
            self.old_reserved = 0;
            if self.old_gc_target != 0 {
                self.enable_old_growth_gc();
            }
        }
    }
}

#[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
impl super::Heap {
    /// @ref LLP 0029#3.5 — batch ordinary faults on a fragmented host.
    pub fn prefault_base_pages(&self) {
        if self.prefault_range().is_none() {
            return;
        }
        self.cage.suppress_hints();
        self.prefault_old.set(true);
        if !self.gc_stress
            && self.max_heap_bytes >= 16 << 20
            && std::env::var_os("IBEX_GC_NO_NURSERY_PREFAULT").is_none()
        {
            self.next_nursery_batch.set(self.nursery_start + super::Cage::BATCH);
        }
    }

    /// Called with the synchronized allocation cursor. Once the first
    /// nursery has been covered, subsequent collections need no more hints.
    #[inline(always)]
    pub fn prefault_nursery(&mut self) {
        if self.nursery_ptr >= self.next_nursery_batch.get() {
            self.populate_nursery_batch();
        }
    }

    #[cold]
    fn populate_nursery_batch(&mut self) {
        let limit = super::TEMPLATE_END + super::DEFAULT_NURSERY_BYTES;
        self.next_nursery_batch.set(u32::MAX);
        if self.nursery_ptr >= limit || self.prefault_range().is_none() || self.is_poisoned() {
            return;
        }
        let start = self.nursery_ptr.next_multiple_of(4096);
        let end = limit.min(start + 512 * 1024);
        let bytes = (end - start) as usize;
        let advance = (end - self.nursery_ptr) as usize;
        if bytes == 0 || advance > self.max_heap_bytes.saturating_sub(self.charged_bytes()) {
            return;
        }
        // SAFETY: prefault_range checked the full initial nursery in the
        // ordinary mapping. Both ends are page aligned. Advice preserves
        // contents and ordinary stores still work if the kernel declines.
        let rc = unsafe {
            libc::madvise(
                self.cage_base().add(start as usize).cast(),
                bytes,
                libc::MADV_POPULATE_WRITE,
            )
        };
        // @ref LLP 0026.001#2.3 — include even a partially populated batch
        // when releasing retired pages. Never advance the allocation cursor.
        self.nursery_hwm = self.nursery_hwm.max(end);
        if rc == 0 && end < limit {
            self.next_nursery_batch.set(end);
        }
    }

    /// @ref LLP 0029#3.5 — leave the initial nursery and both semispace sizes intact.
    /// The caller must use the same layout for snapshot validation and construction.
    pub fn growable_layout(max_heap_bytes: usize) -> Result<HeapLayout, &'static str> {
        let mut layout = Self::compute_layout(max_heap_bytes)?;
        // Keep the widened nursery within one eighth of the heap cap.
        // The separate old-generation collection target need not be active.
        const WIDE: u32 = 8 * super::DEFAULT_NURSERY_BYTES;
        const EXTRA: u32 = WIDE - super::DEFAULT_NURSERY_BYTES;
        if WIDE <= layout.old_space_size / 8 {
            layout = layout.reserve_nursery(EXTRA);
        }
        Ok(layout)
    }

    /// Reserve space for nursery growth on large, non-hardened JIT heaps.
    pub fn new_with_nursery_growth(max_heap_bytes: usize) -> Result<Self, &'static str> {
        Self::new_from_layout(Self::growable_layout(max_heap_bytes)?, false)
    }

    /// @ref LLP 0029#3.5 — sample only completed, almost full minor collections.
    pub(super) fn consider_nursery_growth(&mut self, previous_top: u32, scan_start: u32) {
        if self.adaptive_nursery || self.nursery_end == self.old_a_start {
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
}

#[cfg(all(test, feature = "jit", target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::super::{Cage, Heap};

    #[test]
    fn nursery_batches_follow_the_cursor_without_allocating() {
        let mut heap = Heap::new_with_nursery_growth(512 << 20).unwrap();
        heap.gc_stress = false;
        let first = heap.nursery_start + Cage::BATCH;
        heap.prefault_base_pages();
        if std::env::var_os("IBEX_GC_NO_NURSERY_PREFAULT").is_some() {
            assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
            return;
        }
        assert_eq!(heap.next_nursery_batch.get(), first);
        heap.try_alloc_nursery(Cage::BATCH as usize - 8).unwrap();
        heap.prefault_nursery();
        assert_eq!(heap.nursery_hwm, heap.nursery_start);
        heap.try_alloc_nursery(24).unwrap();
        let charged = heap.charged_bytes();
        heap.prefault_nursery();
        let end = first + 4096 + 512 * 1024;
        assert_eq!(heap.nursery_hwm, end);
        assert_eq!(heap.nursery_ptr, first + 16);
        assert_eq!(heap.charged_bytes(), charged);
        // Unsupported advice disables further requests. Exercise the
        // final partial batch on either kind of kernel.
        assert!([end, u32::MAX].contains(&heap.next_nursery_batch.get()));
        heap.next_nursery_batch.set(end);
        heap.prefault_nursery();
        assert_eq!(heap.nursery_hwm, end);
        heap.nursery_ptr = heap.nursery_end - 8192;
        heap.prefault_nursery();
        assert_eq!(heap.nursery_hwm, heap.nursery_end);
        assert!(heap.nursery_end < heap.old_a_start);
        assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
    }

    #[test]
    fn nursery_hints_require_opt_in_and_room_for_the_entire_batch() {
        let heap = Heap::new(8 << 20).unwrap();
        heap.prefault_base_pages();
        assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
        let mut heap = Heap::new(64 << 20).unwrap();
        assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
        heap.gc_stress = true;
        heap.prefault_base_pages();
        assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
        heap.gc_stress = false;
        heap.prefault_base_pages();
        heap.nursery_ptr += Cage::BATCH + 8;
        // The batch alone fits, but the gap to the next page also counts.
        heap.max_heap_bytes = heap.charged_bytes() + 512 * 1024;
        heap.prefault_nursery();
        assert_eq!(heap.nursery_hwm, heap.nursery_start);
        assert_eq!(heap.next_nursery_batch.get(), u32::MAX);
    }
}

#[cfg(test)]
mod compact_floor_tests {
    use super::super::{Heap, RootVisitor, SlotVisitor};
    use crate::cell::{CellHeader, CellKind, DoubleArrayCell};
    use ibex_value::HeapPtr32;

    struct EmptyRoots;
    impl RootVisitor for EmptyRoots {
        fn visit_roots(&mut self, _visitor: &mut dyn SlotVisitor) {}
        fn visit_native_cursors(&mut self, _f: &mut dyn FnMut(&mut HeapPtr32, &mut u32)) {}
        fn for_each_active_cursor_col(&self, _f: &mut dyn FnMut(HeapPtr32)) {}
    }

    struct VecRoots(Vec<HeapPtr32>);
    impl RootVisitor for VecRoots {
        fn visit_roots(&mut self, visitor: &mut dyn SlotVisitor) {
            for p in &mut self.0 {
                visitor.visit_ptr(p);
            }
        }
        fn visit_native_cursors(&mut self, _f: &mut dyn FnMut(&mut HeapPtr32, &mut u32)) {}
        fn for_each_active_cursor_col(&self, _f: &mut dyn FnMut(HeapPtr32)) {}
    }

    fn init_double_array(heap: &mut Heap, p: HeapPtr32, cap: u32) {
        unsafe {
            let cell = heap.ptr_to_raw(p).cast::<DoubleArrayCell>();
            (*cell).header = CellHeader::new(CellKind::DoubleArray, 0, 0, cap);
            (*cell).len = 0;
            (*cell).pad = 0;
        }
    }

    #[test]
    fn old_compact_floor_triggers_proactive_major_gc() {
        let mut heap = Heap::new(32 << 20).unwrap();
        heap.gc_stress = false;
        // Sub-page non-zero floors round up to 4 KiB rather than disabling compaction.
        heap.set_old_compact_floor(1);
        assert_eq!(heap.old_compact_floor, 4096);
        assert!(heap.old_compact_target >= 4096);

        // Passing 0 disables proactive compaction even when large allocations exceed 2 MiB.
        heap.set_old_compact_floor(0);
        assert_eq!(heap.old_compact_floor, 0);
        assert_eq!(heap.old_compact_target, 0);
        let mut roots = EmptyRoots;
        let large_cap = (heap.nursery_cell_limit() / 8 + 64) as u32;
        let large_bytes = core::mem::size_of::<DoubleArrayCell>() + (large_cap as usize) * 8;
        assert!(large_bytes > heap.nursery_cell_limit());
        for _ in 0..3 {
            let p = heap.alloc_gc(large_bytes, &mut roots).unwrap();
            init_double_array(&mut heap, p, large_cap);
        }
        assert_eq!(heap.major_gcs, 0, "floor=0 must not trigger proactive major GC");
        assert!(
            (heap.old_ptr - heap.active_old_start()) >= (2 << 20),
            "large cells must land directly in old space"
        );

        // Re-enable at 2 MiB with target = 2 MiB: next large-cell alloc triggers major GC directly.
        heap.set_old_compact_floor(2 << 20);
        heap.old_compact_target = 2 << 20;
        let p = heap.alloc_gc(large_bytes, &mut roots).unwrap();
        init_double_array(&mut heap, p, large_cap);
        assert_eq!(heap.major_gcs, 1, "large-cell alloc past floor should trigger major GC");
        let old_used_after_large = heap.old_ptr.saturating_sub(heap.active_old_start());
        assert!(
            old_used_after_large < (2 << 20),
            "old space should compact down after dead large cells are collected (got {old_used_after_large})"
        );

        // Also confirm the small-cell nursery-overflow safepoint triggers proactive major GC.
        for _ in 0..2 {
            let p = heap.alloc_old_raw(large_bytes).unwrap();
            init_double_array(&mut heap, p, large_cap);
        }
        assert!((heap.old_ptr - heap.active_old_start()) >= heap.old_compact_target);
        let small_cap: u32 = 64;
        let small_bytes = core::mem::size_of::<DoubleArrayCell>() + (small_cap as usize) * 8;
        for _ in 0..9000 {
            let p = heap.alloc_gc(small_bytes, &mut roots).unwrap();
            init_double_array(&mut heap, p, small_cap);
            if heap.major_gcs >= 2 {
                break;
            }
        }
        assert_eq!(heap.major_gcs, 2, "nursery overflow past floor should trigger major GC");
    }

    #[test]
    fn old_compact_floor_backs_off_to_2x_live_and_avoids_thrashing() {
        let mut heap = Heap::new(32 << 20).unwrap();
        heap.gc_stress = false;
        heap.set_old_compact_floor(1 << 20);
        let mut roots = VecRoots(Vec::new());
        let large_cap = (heap.nursery_cell_limit() / 8 + 64) as u32;
        let large_bytes = core::mem::size_of::<DoubleArrayCell>() + (large_cap as usize) * 8;
        // Root 2 large cells (~2 MiB live > 1 MiB floor); then allocate a 3rd large cell
        // which triggers major GC with both rooted cells live, backing off target to >= 2 * 2 MiB.
        for _ in 0..2 {
            let p = heap.alloc_gc(large_bytes, &mut roots).unwrap();
            init_double_array(&mut heap, p, large_cap);
            roots.0.push(p);
        }
        let live_rooted = heap.old_ptr.saturating_sub(heap.active_old_start());
        let p = heap.alloc_gc(large_bytes, &mut roots).unwrap();
        init_double_array(&mut heap, p, large_cap);
        let gcs_after_compact = heap.major_gcs;
        assert!(gcs_after_compact >= 1, "crossing target should have compacted");
        assert!(
            heap.old_compact_target >= live_rooted.saturating_mul(2).min(heap.old_space_size),
            "target {} must back off to at least 2x compacted live ({live_rooted})",
            heap.old_compact_target
        );
        // Allocating one more ~1 MiB dead cell stays below 2x live (~4 MiB) without another major GC.
        let p = heap.alloc_gc(large_bytes, &mut roots).unwrap();
        init_double_array(&mut heap, p, large_cap);
        assert_eq!(
            heap.major_gcs, gcs_after_compact,
            "2x live backoff must prevent major-GC thrashing"
        );
    }
}
