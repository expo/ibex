//! Demand-zeroed module table allocation and bump-chunked `Pic4` inline-cache arena.
//!
//! Large modules (such as React Native bundles with tens of thousands of functions) touch only
//! a fraction of their functions during startup. Allocating `LoadedModule` tables via
//! `alloc_zeroed` keeps untouched pages demand-zeroed in the OS, and bump-allocating `Pic4`
//! slices eliminates per-function heap allocations and `HashMap` overhead while sharing a
//! single read-only `EMPTY_PIC4` sentinel for functions with `num_ics == 0`.

use crate::abi::{Pic4, PicEntry};
use std::alloc::{Layout, alloc_zeroed, dealloc, handle_alloc_error};
use std::cell::UnsafeCell;
use std::ptr::NonNull;

/// Fallibly allocate a zero-initialized `Box<[T]>` directly through `std::alloc::alloc_zeroed`.
///
/// Unlike `vec![T::default(); len]` on custom structs, this calls `calloc` directly so OS
/// allocators back large tables (`>= 128 KiB` on Darwin) with demand-zeroed pages instead of
/// dirtying every page up front. Returns `None` on layout overflow or allocator failure.
///
/// # Safety
/// An all-zero bit pattern must be a valid initialized value of `T`.
pub(crate) unsafe fn try_alloc_zeroed_boxed_slice<T>(len: usize) -> Option<Box<[T]>> {
    debug_assert!(size_of::<T>() > 0);
    if len == 0 {
        return Some(Vec::new().into_boxed_slice());
    }
    let layout = Layout::array::<T>(len).ok()?;
    // SAFETY: `size_of::<T>() > 0` and `len > 0`, so `layout.size() > 0`.
    let raw = unsafe { alloc_zeroed(layout) };
    if raw.is_null() {
        return None;
    }
    let slice = core::ptr::slice_from_raw_parts_mut(raw.cast::<T>(), len);
    // SAFETY: `raw` was allocated with the global allocator using `Layout::array::<T>(len)`
    // and caller guarantees all-zero bytes are valid for `T`.
    Some(unsafe { Box::from_raw(slice) })
}

/// Allocate a zero-initialized `Box<[T]>` directly through `std::alloc::alloc_zeroed`.
///
/// # Safety
/// An all-zero bit pattern must be a valid initialized value of `T`.
pub(crate) unsafe fn alloc_zeroed_boxed_slice<T>(len: usize) -> Box<[T]> {
    debug_assert!(size_of::<T>() > 0);
    let layout = Layout::array::<T>(len).expect("module table layout overflow");
    // SAFETY: caller guarantees all-zero bytes are valid for `T`.
    unsafe { try_alloc_zeroed_boxed_slice(len) }.unwrap_or_else(|| handle_alloc_error(layout))
}

/// Shared zeroed `Pic4` sentinel for verified functions with `num_ics == 0`.
///
/// Stage 2 bytecode verification rejects any `IcU8` operand when `num_ics == 0`, so neither
/// the interpreter nor compiled code writes through this pointer. Wrapping it in `UnsafeCell`
/// preserves raw-pointer provenance for `*mut Pic4` storage in `FuncExecMeta::ics`.
#[repr(transparent)]
struct EmptyPicCell(UnsafeCell<Pic4>);

// SAFETY: `EMPTY_PIC4` is never mutated after static initialization.
unsafe impl Sync for EmptyPicCell {}

static EMPTY_PIC4: EmptyPicCell = EmptyPicCell(UnsafeCell::new(Pic4 {
    entries: [PicEntry {
        shape_id: 0,
        slot: 0,
        kind_epoch: 0,
        aux_u32: 0,
    }; 4],
}));

#[inline]
pub(crate) fn empty_pic4_ptr() -> *mut Pic4 {
    EMPTY_PIC4.0.get()
}

/// Default `Pic4` bump chunk size: 256 slots * 64 B = 16 KiB (one Darwin VM page).
const DEFAULT_CHUNK_SLOTS: usize = 256;

struct IcChunk {
    ptr: NonNull<Pic4>,
    cap: usize,
    used: usize,
}

impl IcChunk {
    fn alloc_zeroed(cap: usize) -> Self {
        debug_assert!(cap > 0);
        let layout = Layout::array::<Pic4>(cap).expect("IcArena chunk layout overflow");
        // SAFETY: `size_of::<Pic4>() == 64 > 0` and `cap > 0`.
        let raw = unsafe { alloc_zeroed(layout) };
        let Some(ptr) = NonNull::new(raw.cast::<Pic4>()) else {
            handle_alloc_error(layout);
        };
        Self { ptr, cap, used: 0 }
    }
}

impl Drop for IcChunk {
    fn drop(&mut self) {
        let layout = Layout::array::<Pic4>(self.cap).expect("IcArena chunk layout");
        // SAFETY: `self.ptr` was allocated via `alloc_zeroed` with the identical `layout`.
        unsafe { dealloc(self.ptr.as_ptr().cast::<u8>(), layout) };
    }
}

/// Pointer-stable bump arena of `Pic4` inline-cache slices owned by one [`super::LoadedModule`].
///
/// Raw `*mut Pic4` pointers stored in `FuncExecMeta::ics` remain valid and unaliased even when
/// additional chunks are pushed to `self.chunks`, because each chunk owns a stable raw heap
/// allocation rather than a moved `Box`.
#[derive(Default)]
pub(crate) struct IcArena {
    chunks: Vec<IcChunk>,
    active_chunk: Option<usize>,
}

// SAFETY: `IcArena` owns its chunk allocations exclusively; raw pointers into chunks are only
// accessed by the owning `Vm` (matching `FuncExecMeta` and `LoadedModule`).
unsafe impl Send for IcArena {}

impl IcArena {
    /// Allocate `count` zeroed `Pic4` slots, returning a stable raw pointer valid for the
    /// lifetime of this arena. Returns [`empty_pic4_ptr`] when `count == 0`.
    pub(crate) fn alloc(&mut self, count: usize) -> *mut Pic4 {
        if count == 0 {
            return empty_pic4_ptr();
        }
        if let Some(ci) = self.active_chunk {
            let chunk = &mut self.chunks[ci];
            if chunk.cap - chunk.used >= count {
                let ptr = unsafe { chunk.ptr.as_ptr().add(chunk.used) };
                chunk.used += count;
                return ptr;
            }
        }
        if count > DEFAULT_CHUNK_SLOTS {
            // Dedicated chunk for unusually large IC tables without abandoning the active chunk.
            let mut chunk = IcChunk::alloc_zeroed(count);
            chunk.used = count;
            let ptr = chunk.ptr.as_ptr();
            self.chunks.push(chunk);
            return ptr;
        }
        let mut chunk = IcChunk::alloc_zeroed(DEFAULT_CHUNK_SLOTS);
        chunk.used = count;
        let ptr = chunk.ptr.as_ptr();
        let ci = self.chunks.len();
        self.chunks.push(chunk);
        self.active_chunk = Some(ci);
        ptr
    }

    /// Zero every allocated `Pic4` slot across all chunks.
    ///
    /// Caller must ensure no live dispatch frame or borrow holds a reference into the arena.
    pub(crate) fn clear_all(&mut self) {
        for chunk in &mut self.chunks {
            if chunk.used > 0 {
                // SAFETY: `chunk.ptr` holds `chunk.used <= chunk.cap` valid `Pic4` entries, and
                // `&mut self` guarantees exclusive access while no dispatch frame is running.
                let slice = unsafe { core::slice::from_raw_parts_mut(chunk.ptr.as_ptr(), chunk.used) };
                slice.fill(Pic4::default());
            }
        }
    }

    /// Visit every allocated `Pic4` slot across all chunks mutably (e.g. selective PIC pruning).
    pub(crate) fn for_each_pic_mut(&mut self, mut f: impl FnMut(&mut Pic4)) {
        for chunk in &mut self.chunks {
            if chunk.used > 0 {
                // SAFETY: `chunk.ptr` holds `chunk.used <= chunk.cap` valid `Pic4` entries.
                let slice = unsafe { core::slice::from_raw_parts_mut(chunk.ptr.as_ptr(), chunk.used) };
                for pic in slice {
                    f(pic);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ic_arena_zero_oversized_stability_and_clear() {
        let mut arena = IcArena::default();
        assert_eq!(arena.alloc(0), empty_pic4_ptr());
        assert!(arena.chunks.is_empty());

        let first = arena.alloc(3);
        assert_ne!(first, empty_pic4_ptr());
        unsafe { (*first).entries[0].shape_id = 42 };

        // Oversized allocation gets a dedicated chunk without losing remaining active-chunk room.
        let big = arena.alloc(DEFAULT_CHUNK_SLOTS + 17);
        unsafe { (*big.add(DEFAULT_CHUNK_SLOTS + 16)).entries[3].shape_id = 99 };

        // Allocate across multiple chunks and confirm earlier pointers remain intact.
        let mut ptrs = Vec::new();
        for i in 0..400u32 {
            let p = arena.alloc(2);
            unsafe { (*p).entries[0].shape_id = i + 100 };
            ptrs.push(p);
        }
        assert_eq!(unsafe { (*first).entries[0].shape_id }, 42);
        assert_eq!(
            unsafe { (*big.add(DEFAULT_CHUNK_SLOTS + 16)).entries[3].shape_id },
            99
        );
        for (i, &p) in ptrs.iter().enumerate() {
            assert_eq!(unsafe { (*p).entries[0].shape_id }, i as u32 + 100);
        }

        let mut visited = 0usize;
        arena.for_each_pic_mut(|_| visited += 1);
        assert_eq!(visited, 3 + (DEFAULT_CHUNK_SLOTS + 17) + 400 * 2);

        arena.clear_all();
        assert_eq!(unsafe { (*first).entries[0].shape_id }, 0);
        assert_eq!(
            unsafe { (*big.add(DEFAULT_CHUNK_SLOTS + 16)).entries[3].shape_id },
            0
        );
        assert_eq!(unsafe { (*ptrs[399]).entries[0].shape_id }, 0);
    }

    #[test]
    fn alloc_zeroed_boxed_slice_handles_empty_and_non_empty() {
        let empty = unsafe { alloc_zeroed_boxed_slice::<u32>(0) };
        assert!(empty.is_empty());
        let filled = unsafe { alloc_zeroed_boxed_slice::<u64>(512) };
        assert_eq!(filled.len(), 512);
        assert!(filled.iter().all(|&x| x == 0));
    }
}
