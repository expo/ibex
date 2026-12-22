//! Windows of the old space that stand in for the nursery while most new objects survive.
//!
//! The allocation cursor moves to `old_ptr`. Cells born there are old at once, so a full window
//! is kept as it is. Nothing is young then: no barrier fires and no cell holds a nursery pointer.
//!
//! @ref LLP 0004#direct-windows — copy a sample, then keep whole windows

use super::{DEFAULT_NURSERY_BYTES, Heap, OutOfMemory, RootVisitor};
use std::time::Instant;

/// A nursery that only tells whether most cells still survive. It holds the largest nursery cell.
const SAMPLE_BYTES: u32 = DEFAULT_NURSERY_BYTES / 4;

#[derive(Default)]
pub(super) struct Direct {
    /// The mutator allocates in `[old_ptr, nursery_end)`.
    pub(super) active: bool,
    /// Windows that may still follow without a sample.
    pub(super) left: u32,
    /// Length of the next run. It doubles while samples agree.
    run: u32,
}

impl Heap {
    /// Start of the cells allocated since the last collection.
    #[inline(always)]
    pub fn young_start(&self) -> u32 {
        if self.direct.active { self.old_ptr } else { self.nursery_start }
    }

    /// The minor collection of an open window.
    pub(super) fn collect_direct_window(&mut self, roots: &mut dyn RootVisitor, t0: Instant) -> Result<(), OutOfMemory> {
        if self.host_arena.is_some() {
            // See `end_host_arena`.
            return self.collect_major_inner(roots, false, t0).map(|_| ());
        }
        self.close_direct_window();
        self.open_direct_window();
        self.minor_gcs += 1;
        self.ept.clear_borrowed_arena();
        self.live_cells.get_mut().reset_nursery(self.nursery_start);
        self.minor_telemetry.record(t0.elapsed().as_nanos() as u64);
        Ok(())
    }

    /// Keep everything allocated in the open window and return the cursor to the empty nursery.
    pub(super) fn close_direct_window(&mut self) {
        if core::mem::take(&mut self.direct.active) {
            self.old_ptr = self.nursery_ptr;
            self.nursery_ptr = self.nursery_start;
            self.nursery_end = self.old_a_start.min(self.nursery_start + SAMPLE_BYTES);
            // Their owners are old now. Only a major collection can find them dead.
            for id in self.young_externals.drain(..) {
                if let Some(ext) = self.externals.get_mut(id as usize) {
                    ext.young = false;
                }
            }
        }
    }

    /// A minor collection copied `promoted` of `used` bytes. Skip the copy for a while if that
    /// was nearly all of them.
    pub(super) fn sample_survival(&mut self, used: u32, promoted: u32) {
        let room = (self.old_limit - self.old_ptr) / 4;
        // A wrong guess keeps at most this much garbage until the next major collection.
        let most = (self.old_space_size / 16).min(room) / DEFAULT_NURSERY_BYTES;
        if !self.adaptive_nursery || self.gc_stress || self.host_arena.is_some()
            || used < SAMPLE_BYTES / 2 || promoted < used / 4 * 3
        {
            self.direct.run = 0;
            self.nursery_end = self.nursery_end.max(self.old_a_start.min(self.nursery_start + DEFAULT_NURSERY_BYTES));
            return;
        }
        self.direct.run = (self.direct.run * 2).clamp(1, most.max(1));
        self.direct.left = self.direct.run.min(most);
        self.open_direct_window();
    }

    pub(super) fn open_direct_window(&mut self) {
        if self.direct.left > 0 && self.old_limit - self.old_ptr >= DEFAULT_NURSERY_BYTES {
            self.direct.left -= 1;
            self.direct.active = true;
            self.direct_windows += 1;
            self.nursery_ptr = self.old_ptr;
            self.nursery_end = self.old_ptr + DEFAULT_NURSERY_BYTES;
        }
    }

    /// A cell too large for the nursery goes behind the cells of the open window.
    pub(super) fn extend_direct_window(&mut self, size: u32) -> Option<u32> {
        let off = self.nursery_ptr;
        let next = off.checked_add(size).filter(|&n| n <= self.old_limit)?;
        self.nursery_ptr = next;
        self.nursery_end = self.old_limit.min(self.nursery_end + size);
        self.clear_fresh_header(off);
        Some(off)
    }
}
