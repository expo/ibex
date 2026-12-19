//! Parallel stop-the-world copying major GC scanner/evacuator.
//!
//! Uses lock-free 64-bit atomic CAS forwarding on `CellHeader` and per-worker
//! split local allocation buffers (`scan_lab` for pointer-bearing cells,
//! `leaf_lab` for pointer-free cells). Unused LAB tails (`>= 16` bytes) are
//! filled with valid zero-length `DoubleArrayCell` fillers so `to_space` stays
//! 100% linearly walkable for `verify_post_major_heap` and snapshot export.
//!
//! Special cells (`WeakMap`, `WeakSet`, `WeakRef`, `NativeFn`) are deferred to
//! the main thread after workers join so ephemeron fixpoints and `RootVisitor`
//! callbacks stay single-threaded and identical to serial major GC.

use super::*;
use crate::cell::{
    ArrayBufferCell, ArrayCell, BigIntCell, BoxedDoubleCell, CellHeader, CellKind,
    CollectionCell, DoubleArrayCell, FLAG_COLL_HAS_ITER, FLAG_EXTERNAL, FLAG_FORWARDED, FLAG_HOST_ARENA,
    FLAG_REMEMBERED, FLAG_WEAK_ENTRIES, NativeFnCell, ObjectCell, PromiseCell, ProxyCell,
    RegExpCell, SmallValueArrayCell, StringExternalCell, StringInlineCell, StringSliceCell,
    TypedArrayCell, UpvalCell, WeakRefCell, align8, closure_size, double_array_size, object_size,
    string_inline_size, sv_array_size,
};
use crate::gc_telemetry::scan_cell_pointers_with;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

const PARALLEL_MIN_BYTES: u32 = 8 * 1024 * 1024;
const LAB_BYTES: u32 = 128 * 1024;
const SMALL_LAB_BYTES: u32 = 4 * 1024;
const MAX_THREADS: usize = 4;

fn configured_thread_count() -> usize {
    if let Ok(val) = std::env::var("IBEX_GC_THREADS")
        && let Ok(n) = val.trim().parse::<usize>()
    {
        return n.clamp(1, 8);
    }
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_THREADS)
}

#[derive(Default)]
struct WorkerOutput {
    seen_shapes: [u64; 16],
    large_shapes: Vec<u32>,
    marked_exts: Vec<u32>,
    special_cells: Vec<u32>,
    flagged_colls: Vec<u32>,
}

struct WorkQueue {
    chunks: Vec<(u32, u32)>,
    active: usize,
    done: bool,
}

struct ParallelJob {
    base: *mut u8,
    cage_len: usize,
    to_start: u32,
    to_end: u32,
    next_lab: AtomicU32,
    error_status: AtomicU8,
    idle_workers: AtomicUsize,
    queue: Mutex<WorkQueue>,
    queue_cv: Condvar,
    outputs: Vec<UnsafeCell<WorkerOutput>>,
}

// Safety: `ParallelJob` lives on the main thread's stack for the exact duration
// of one STW major GC pause; workers only touch disjoint `outputs[worker_id]`,
// atomic forwarding headers in from-space/nursery, read-only payloads in
// from-space/nursery, and exclusively-owned chunks/LABs in to-space.
unsafe impl Sync for ParallelJob {}

struct DispatchState {
    generation: u64,
    job: Option<*const ParallelJob>,
    remaining: usize,
}

// Safety: raw pointer points to a `ParallelJob` kept alive on the main thread's
// stack until `remaining == 0` is signaled on `done_cv`.
unsafe impl Send for DispatchState {}

struct ParallelGcPool {
    run_lock: Mutex<()>,
    total_threads: usize,
    dispatch: Mutex<DispatchState>,
    start_cv: Condvar,
    done_cv: Condvar,
}

struct PoolDoneGuard<'a> {
    pool: &'a ParallelGcPool,
}

impl Drop for PoolDoneGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.pool.dispatch.lock().unwrap();
        st.remaining -= 1;
        if st.remaining == 0 {
            self.pool.done_cv.notify_one();
        }
    }
}

fn global_pool() -> &'static ParallelGcPool {
    static POOL: OnceLock<ParallelGcPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let total_threads = configured_thread_count();
        let pool = ParallelGcPool {
            run_lock: Mutex::new(()),
            total_threads,
            dispatch: Mutex::new(DispatchState {
                generation: 0,
                job: None,
                remaining: 0,
            }),
            start_cv: Condvar::new(),
            done_cv: Condvar::new(),
        };
        // Safety: OnceLock initializes the pool in place before returning a `'static`
        // reference; we spawn threads after initialization via a second OnceLock below.
        pool
    })
}

fn ensure_pool_started() -> &'static ParallelGcPool {
    let pool = global_pool();
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        for worker_id in 1..pool.total_threads {
            let _ = std::thread::Builder::new()
                .name(format!("ibex-gc-{worker_id}"))
                .spawn(move || {
                    let mut last_gen = 0u64;
                    loop {
                        let job_ptr = {
                            let mut st = pool.dispatch.lock().unwrap();
                            while st.generation == last_gen || st.job.is_none() {
                                st = pool.start_cv.wait(st).unwrap();
                            }
                            last_gen = st.generation;
                            st.job.unwrap()
                        };
                        {
                            let _done = PoolDoneGuard { pool };
                            let job = unsafe { &*job_ptr };
                            worker_run(worker_id, job);
                        }
                    }
                });
        }
    });
    pool
}

#[inline(always)]
fn is_leaf_kind(kind: CellKind) -> bool {
    matches!(
        kind,
        CellKind::BoxedDouble
            | CellKind::StringInline
            | CellKind::StringExternal
            | CellKind::DoubleArray
            | CellKind::BigInt
    )
}

#[inline(always)]
fn is_special_kind(kind: CellKind) -> bool {
    matches!(
        kind,
        CellKind::WeakMap | CellKind::WeakSet | CellKind::WeakRef | CellKind::NativeFn
    )
}

#[inline(always)]
unsafe fn cell_byte_size_from_hdr(cell_ptr: *const u8, hdr: CellHeader) -> Option<usize> {
    Some(match hdr.kind()? {
        CellKind::BoxedDouble => core::mem::size_of::<BoxedDoubleCell>(),
        CellKind::Object => object_size(hdr.aux()),
        CellKind::SmallValueArray | CellKind::DictStorage => sv_array_size(hdr.extra),
        CellKind::DoubleArray => double_array_size(hdr.extra),
        CellKind::Array => core::mem::size_of::<ArrayCell>(),
        CellKind::StringInline => {
            let s = unsafe { &*(cell_ptr as *const StringInlineCell) };
            string_inline_size(s.byte_len as usize)
        }
        CellKind::StringExternal => core::mem::size_of::<StringExternalCell>(),
        CellKind::StringSlice => core::mem::size_of::<StringSliceCell>(),
        CellKind::Closure => closure_size(hdr.aux()),
        CellKind::UpvalCell => core::mem::size_of::<UpvalCell>(),
        CellKind::NativeFn => core::mem::size_of::<NativeFnCell>(),
        CellKind::ArrayBuffer => core::mem::size_of::<ArrayBufferCell>(),
        CellKind::TypedArray => core::mem::size_of::<TypedArrayCell>(),
        CellKind::BigInt => core::mem::size_of::<BigIntCell>(),
        CellKind::Promise => core::mem::size_of::<PromiseCell>(),
        CellKind::Map | CellKind::Set | CellKind::WeakMap | CellKind::WeakSet => {
            core::mem::size_of::<CollectionCell>()
        }
        CellKind::RegExp => core::mem::size_of::<RegExpCell>(),
        CellKind::Proxy => core::mem::size_of::<ProxyCell>(),
        CellKind::WeakRef => core::mem::size_of::<WeakRefCell>(),
    })
}

#[inline(always)]
unsafe fn write_filler(base: *mut u8, start: u32, end: u32) {
    let rem = end - start;
    if rem == 0 {
        return;
    }
    debug_assert!(rem >= 16 && (rem & 7) == 0);
    let p = unsafe { base.add(start as usize) as *mut DoubleArrayCell };
    unsafe {
        p.write(DoubleArrayCell {
            header: CellHeader::new(CellKind::DoubleArray, 0, 0, (rem - 16) / 8),
            len: 0,
            pad: 0,
        });
    }
}

fn carve_lab(job: &ParallelJob, sz: u32) -> Option<(u32, u32)> {
    let mut cur = job.next_lab.load(Ordering::Relaxed);
    loop {
        let avail = job.to_end.saturating_sub(cur);
        if avail < sz {
            return None;
        }
        let target = if avail < 1024 * 1024 {
            SMALL_LAB_BYTES
        } else {
            LAB_BYTES
        };
        let want = target.max(sz);
        let mut take = avail.min(want);
        if take - sz == 8 {
            take = sz;
        }
        match job.next_lab.compare_exchange_weak(
            cur,
            cur + take,
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Some((cur, cur + take)),
            Err(actual) => cur = actual,
        }
    }
}

struct WorkerState<'a> {
    job: &'a ParallelJob,
    scan_start: u32,
    scan_ptr: u32,
    scan_end: u32,
    leaf_ptr: u32,
    leaf_end: u32,
    local_chunks: Vec<(u32, u32)>,
    out: WorkerOutput,
    status: u8,
}

impl<'a> WorkerState<'a> {
    fn new(job: &'a ParallelJob) -> Self {
        Self {
            job,
            scan_start: 0,
            scan_ptr: 0,
            scan_end: 0,
            leaf_ptr: 0,
            leaf_end: 0,
            local_chunks: Vec::new(),
            out: WorkerOutput::default(),
            status: GC_STATUS_OK,
        }
    }

    #[inline(always)]
    fn record_error(&mut self, code: u8) {
        if code > self.status {
            self.status = code;
        }
        let mut cur = self.job.error_status.load(Ordering::Relaxed);
        while code > cur {
            match self.job.error_status.compare_exchange_weak(
                cur,
                code,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }

    #[inline(always)]
    fn alloc_leaf(&mut self, sz: u32) -> Option<u32> {
        let rem = self.leaf_end - self.leaf_ptr;
        if rem < sz || rem - sz == 8 {
            unsafe { write_filler(self.job.base, self.leaf_ptr, self.leaf_end) };
            let (s, e) = carve_lab(self.job, sz)?;
            self.leaf_ptr = s;
            self.leaf_end = e;
        }
        let dst = self.leaf_ptr;
        self.leaf_ptr += sz;
        Some(dst)
    }

    #[inline(always)]
    fn alloc_scan(&mut self, sz: u32) -> Option<u32> {
        let rem = self.scan_end - self.scan_ptr;
        if rem < sz || rem - sz == 8 {
            if self.scan_start < self.scan_ptr {
                self.local_chunks.push((self.scan_start, self.scan_ptr));
            }
            unsafe { write_filler(self.job.base, self.scan_ptr, self.scan_end) };
            let (s, e) = carve_lab(self.job, sz)?;
            self.scan_start = s;
            self.scan_ptr = s;
            self.scan_end = e;
        }
        let dst = self.scan_ptr;
        self.scan_ptr += sz;
        Some(dst)
    }

    fn flush_labs(&mut self) {
        unsafe {
            write_filler(self.job.base, self.scan_ptr, self.scan_end);
            write_filler(self.job.base, self.leaf_ptr, self.leaf_end);
        }
        self.scan_start = 0;
        self.scan_ptr = 0;
        self.scan_end = 0;
        self.leaf_ptr = 0;
        self.leaf_end = 0;
    }

    #[inline(always)]
    fn record_shape(&mut self, shape_id: u32) {
        let w = (shape_id >> 6) as usize;
        if w < 16 {
            self.out.seen_shapes[w] |= 1u64 << (shape_id & 63);
        } else {
            self.out.large_shapes.push(shape_id);
        }
    }

    #[inline(always)]
    fn checked_fwd(&self, raw: u32) -> Option<u32> {
        if raw != 0 && (raw & 7) == 0 && (raw as usize) < self.job.cage_len {
            Some(raw)
        } else {
            None
        }
    }

    #[inline(always)]
    fn evacuate(&mut self, raw: u32) -> u32 {
        let job = self.job;
        if self.status != GC_STATUS_OK
            || raw < TEMPLATE_END
            || (raw >= job.to_start && raw < job.to_end)
        {
            return raw;
        }
        let src = unsafe { job.base.add(raw as usize) };
        let hdr_atom = unsafe { &*(src as *const AtomicU64) };
        // Safety of Relaxed ordering: from-space payloads (`src[8..sz]`) are read-only
        // during STW GC (synchronized by worker wakeup Mutex), and consumers never
        // dereference a forwarded `to_space` pointer obtained here — scanning only happens
        // on chunks owned locally or handed off through `job.queue`'s Mutex, and mutator
        // access happens after the join Mutex.
        let h64 = hdr_atom.load(Ordering::Relaxed);
        let meta = h64 as u32;
        let extra = (h64 >> 32) as u32;

        if (meta & FLAG_FORWARDED) != 0 {
            let Some(fwd) = self.checked_fwd(extra) else {
                self.record_error(GC_STATUS_INTEGRITY);
                return raw;
            };
            if fwd >= job.to_start && fwd < job.to_end {
                return fwd;
            }
            if fwd == raw {
                self.record_error(GC_STATUS_INTEGRITY);
                return raw;
            }
            let final_dst = self.evacuate(fwd);
            if self.status == GC_STATUS_OK {
                let updated = (meta as u64) | ((final_dst as u64) << 32);
                hdr_atom.store(updated, Ordering::Relaxed);
            }
            return final_dst;
        }

        let hdr = CellHeader { meta, extra };
        if (hdr.flags() & FLAG_HOST_ARENA) != 0 {
            self.record_error(GC_STATUS_INTEGRITY);
            return raw;
        }
        let Some(kind) = hdr.kind() else {
            self.record_error(GC_STATUS_INTEGRITY);
            return raw;
        };
        let Some(raw_sz) = (unsafe { cell_byte_size_from_hdr(src, hdr) }) else {
            self.record_error(GC_STATUS_INTEGRITY);
            return raw;
        };
        let sz = align8(raw_sz) as u32;
        let leaf = is_leaf_kind(kind);

        let dst_opt = if leaf {
            self.alloc_leaf(sz)
        } else {
            self.alloc_scan(sz)
        };
        let Some(dst) = dst_opt else {
            self.record_error(GC_STATUS_OOM);
            return raw;
        };

        // Write clean header (FLAG_REMEMBERED cleared) and copy immutable payload bytes `src[8..sz]`.
        let clean_hdr = CellHeader {
            meta: meta & !FLAG_REMEMBERED,
            extra,
        };
        unsafe {
            let to = job.base.add(dst as usize);
            (to as *mut CellHeader).write(clean_hdr);
            let tail = (sz as usize) - 8;
            if tail <= 120 && tail.is_multiple_of(8) {
                let words = tail / 8;
                let s64 = (src as *const u64).add(1);
                let d64 = (to as *mut u64).add(1);
                for w in 0..words {
                    d64.add(w).write_unaligned(s64.add(w).read_unaligned());
                }
            } else if tail > 0 {
                core::ptr::copy_nonoverlapping(src.add(8), to.add(8), tail);
            }
        }

        let new_fwd_u64 = ((meta | FLAG_FORWARDED) as u64) | ((dst as u64) << 32);
        match hdr_atom.compare_exchange(h64, new_fwd_u64, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => {
                if (hdr.flags() & FLAG_EXTERNAL) != 0 {
                    match kind {
                        CellKind::StringExternal => {
                            let ext = unsafe { &*(src as *const StringExternalCell) };
                            self.out.marked_exts.push(ext.ext_id);
                        }
                        CellKind::ArrayBuffer => {
                            let ab = unsafe { &*(src as *const ArrayBufferCell) };
                            self.out.marked_exts.push(ab.ext_id);
                        }
                        CellKind::BigInt => {
                            let bi = unsafe { &*(src as *const BigIntCell) };
                            self.out.marked_exts.push(bi.inline_i64 as u32);
                        }
                        _ => {}
                    }
                }
                dst
            }
            Err(actual) => {
                // Lost race: roll back speculative LAB allocation cleanly.
                if leaf {
                    self.leaf_ptr = dst;
                } else {
                    self.scan_ptr = dst;
                }
                let ameta = actual as u32;
                let aextra = (actual >> 32) as u32;
                if (ameta & FLAG_FORWARDED) == 0 {
                    self.record_error(GC_STATUS_INTEGRITY);
                    return raw;
                }
                let Some(fwd) = self.checked_fwd(aextra) else {
                    self.record_error(GC_STATUS_INTEGRITY);
                    return raw;
                };
                if fwd >= job.to_start && fwd < job.to_end {
                    fwd
                } else {
                    self.record_error(GC_STATUS_INTEGRITY);
                    raw
                }
            }
        }
    }

    #[inline(always)]
    fn visit_slot_ptr(&mut self, slot: &mut HeapPtr32) {
        let raw = slot.raw();
        let new_raw = self.evacuate(raw);
        if new_raw != raw {
            *slot = unsafe { HeapPtr32::new_unchecked(new_raw) };
        }
    }

    #[inline(always)]
    fn visit_slot_sv(&mut self, slot: &mut SmallValue) {
        if let Some(p) = slot.as_ptr() {
            let raw = p.raw();
            let new_raw = self.evacuate(raw);
            if new_raw != raw {
                *slot = SmallValue(new_raw | slot.tag());
            }
        }
    }

    #[inline(always)]
    fn scan_one_cell(&mut self, off: u32) -> u32 {
        let base = self.job.base;
        let p = unsafe { base.add(off as usize) };
        let mut hdr = unsafe { *(p as *const CellHeader) };
        if (hdr.meta & FLAG_REMEMBERED) != 0 {
            hdr.meta &= !FLAG_REMEMBERED;
            unsafe {
                (*(p as *mut CellHeader)).meta = hdr.meta;
            }
        }
        let Some(kind) = hdr.kind() else {
            self.record_error(GC_STATUS_INTEGRITY);
            return 8;
        };
        match kind {
            CellKind::Object => {
                let cap = hdr.aux() as usize;
                let sz = align8(object_size(cap as u16)) as u32;
                self.record_shape(hdr.extra);
                // Collapsing a Map/Set iterator rewrites retired arrays that other iterators share.
                if unsafe { crate::gc_tombstone::is_iter_layout(p, hdr) } {
                    self.out.special_cells.push(off);
                    return sz;
                }
                unsafe {
                    let obj = &mut *(p as *mut ObjectCell);
                    self.visit_slot_ptr(&mut obj.overflow);
                    self.visit_slot_ptr(&mut obj.proto);
                    let slots = core::slice::from_raw_parts_mut(
                        p.add(core::mem::size_of::<ObjectCell>()) as *mut SmallValue,
                        cap,
                    );
                    for s in slots {
                        self.visit_slot_sv(s);
                    }
                }
                sz
            }
            CellKind::Array => {
                let sz = align8(core::mem::size_of::<ArrayCell>()) as u32;
                unsafe {
                    let arr = &mut *(p as *mut ArrayCell);
                    self.visit_slot_ptr(&mut arr.proto);
                    self.visit_slot_ptr(&mut arr.storage);
                    self.visit_slot_ptr(&mut arr.props);
                }
                sz
            }
            CellKind::SmallValueArray => {
                let sz = align8(sv_array_size(hdr.extra)) as u32;
                if (hdr.flags() & FLAG_WEAK_ENTRIES) == 0 {
                    let len = unsafe { (*(p as *const SmallValueArrayCell)).len as usize };
                    unsafe {
                        let elems = core::slice::from_raw_parts_mut(
                            p.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
                            len,
                        );
                        for s in elems {
                            self.visit_slot_sv(s);
                        }
                    }
                }
                sz
            }
            CellKind::StringInline => {
                let byte_len = unsafe { (*(p as *const StringInlineCell)).byte_len as usize };
                align8(string_inline_size(byte_len)) as u32
            }
            CellKind::DoubleArray => align8(double_array_size(hdr.extra)) as u32,
            CellKind::BoxedDouble => align8(core::mem::size_of::<BoxedDoubleCell>()) as u32,
            CellKind::StringExternal => align8(core::mem::size_of::<StringExternalCell>()) as u32,
            CellKind::BigInt => align8(core::mem::size_of::<BigIntCell>()) as u32,
            _ if is_special_kind(kind) => {
                self.out.special_cells.push(off);
                let sz = unsafe { cell_byte_size_from_hdr(p, hdr) }.unwrap_or(16);
                align8(sz) as u32
            }
            _ => {
                if matches!(kind, CellKind::Map | CellKind::Set) && (hdr.flags() & FLAG_COLL_HAS_ITER) != 0 {
                    self.out.flagged_colls.push(off);
                }
                let sz = unsafe { cell_byte_size_from_hdr(p, hdr) }.unwrap_or(16);
                let mut visitor = ParSlotVisitor { worker: self };
                unsafe { scan_cell_pointers_with(base, HeapPtr32::new(off), &mut visitor) };
                align8(sz) as u32
            }
        }
    }

    fn publish_to_idle(&mut self, cur_has_more: bool) {
        let idle = self.job.idle_workers.load(Ordering::Relaxed);
        if idle == 0 {
            return;
        }
        let has_local = !self.local_chunks.is_empty();
        let has_scan = cur_has_more && self.scan_start < self.scan_ptr;
        if !has_local && !has_scan {
            return;
        }
        let mut q = self.job.queue.lock().unwrap();
        let mut pushed = 0usize;
        if has_local {
            // Share up to half of local chunks (at least 1) to feed idle peers without starving self.
            let share = (self.local_chunks.len() / 2).max(1).min(idle);
            for _ in 0..share {
                if let Some(chunk) = self.local_chunks.pop() {
                    q.chunks.push(chunk);
                    pushed += 1;
                }
            }
        }
        if pushed < idle && has_scan && self.scan_start < self.scan_ptr {
            q.chunks.push((self.scan_start, self.scan_ptr));
            self.scan_start = self.scan_ptr;
            pushed += 1;
        }
        if pushed == 1 {
            self.job.queue_cv.notify_one();
        } else if pushed > 1 {
            self.job.queue_cv.notify_all();
        }
    }
}

struct ParSlotVisitor<'w, 'a> {
    worker: &'w mut WorkerState<'a>,
}

impl SlotVisitor for ParSlotVisitor<'_, '_> {
    #[inline(always)]
    fn visit_ptr(&mut self, slot: &mut HeapPtr32) {
        self.worker.visit_slot_ptr(slot);
    }

    #[inline(always)]
    fn visit_small_value(&mut self, slot: &mut SmallValue) {
        self.worker.visit_slot_sv(slot);
    }
}

fn worker_run(worker_id: usize, job: &ParallelJob) {
    let mut st = WorkerState::new(job);
    let mut active = false;

    loop {
        if job.error_status.load(Ordering::Relaxed) != GC_STATUS_OK {
            if active {
                let mut q = job.queue.lock().unwrap();
                q.active -= 1;
                if q.active == 0 {
                    q.done = true;
                }
            }
            job.queue_cv.notify_all();
            break;
        }

        // Acquire next chunk to scan: local scan_lab -> local_chunks -> shared queue.
        let cur = if st.scan_start < st.scan_ptr {
            let chunk = (st.scan_start, st.scan_ptr);
            st.scan_start = st.scan_ptr;
            Some(chunk)
        } else if let Some(chunk) = st.local_chunks.pop() {
            Some(chunk)
        } else {
            let mut q = job.queue.lock().unwrap();
            if active {
                q.active -= 1;
                active = false;
            }
            if let Some(chunk) = q.chunks.pop() {
                q.active += 1;
                active = true;
                Some(chunk)
            } else if q.active == 0 {
                q.done = true;
                job.queue_cv.notify_all();
                None
            } else {
                job.idle_workers.fetch_add(1, Ordering::Relaxed);
                while q.chunks.is_empty()
                    && !q.done
                    && job.error_status.load(Ordering::Relaxed) == GC_STATUS_OK
                {
                    q = job.queue_cv.wait(q).unwrap();
                }
                job.idle_workers.fetch_sub(1, Ordering::Relaxed);
                if job.error_status.load(Ordering::Relaxed) != GC_STATUS_OK || q.done {
                    None
                } else if let Some(chunk) = q.chunks.pop() {
                    q.active += 1;
                    active = true;
                    Some(chunk)
                } else {
                    continue;
                }
            }
        };

        let Some((mut off, end)) = cur else {
            break;
        };

        while off < end && st.status == GC_STATUS_OK {
            let sz = st.scan_one_cell(off);
            off += sz;
            // Only touch the shared queue when peers are actually idle (zero mutex traffic otherwise!).
            if job.idle_workers.load(Ordering::Relaxed) > 0 {
                st.publish_to_idle(off < end);
            }
        }
    }

    st.flush_labs();
    // Safety: each worker exclusively writes its own `outputs[worker_id]` slot.
    unsafe {
        *job.outputs[worker_id].get() = st.out;
    }
}

impl Heap {
    /// Run the Cheney scan/evacuation phase of major GC across multiple worker threads
    /// when the heap is large enough to amortize synchronization. Returns `true` if the
    /// parallel phase ran (caller then skips the serial initial `scan_major_cheney`), or
    /// `false` to fall back to the serial scanner.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_scan_major_parallel(
        &mut self,
        scan: &mut u32,
        to_start: u32,
        to_end: u32,
        from_bytes: u32,
        seen_shapes: &mut [u64; 16],
        roots: &mut dyn RootVisitor,
        weak_cells: &mut Vec<u32>,
        mut weak_refs: Option<&mut Vec<u32>>,
        iters: &mut super::gc_snapshot::IterTrack,
        status: &mut u8,
    ) -> bool {
        #[cfg(not(target_endian = "little"))]
        {
            let _ = (scan, to_start, to_end, from_bytes, seen_shapes, roots, weak_cells, weak_refs, iters, status);
            return false;
        }
        #[cfg(target_endian = "little")]
        {
            if *status != GC_STATUS_OK
                || self.gc_stress
                || self.host_arena.is_some()
                || from_bytes < PARALLEL_MIN_BYTES
                || self.old_ptr <= to_start
            {
                return false;
            }
            #[cfg(test)]
            if self.evac_fault.is_some() {
                return false;
            }

            let pool = ensure_pool_started();
            if pool.total_threads < 2 {
                return false;
            }
            let Ok(_pool_guard) = pool.run_lock.try_lock() else {
                return false;
            };

            let init_end = self.old_ptr;
            let mut outputs = Vec::with_capacity(pool.total_threads);
            for _ in 0..pool.total_threads {
                outputs.push(UnsafeCell::new(WorkerOutput::default()));
            }
            let job = ParallelJob {
                base: self.cage.base_ptr(),
                cage_len: self.cage.len(),
                to_start,
                to_end,
                next_lab: AtomicU32::new(init_end),
                error_status: AtomicU8::new(GC_STATUS_OK),
                idle_workers: AtomicUsize::new(0),
                queue: Mutex::new(WorkQueue {
                    chunks: vec![(to_start, init_end)],
                    active: 0,
                    done: false,
                }),
                queue_cv: Condvar::new(),
                outputs,
            };

            let bg_workers = pool.total_threads - 1;
            {
                let mut st = pool.dispatch.lock().unwrap();
                st.job = Some(&job as *const ParallelJob);
                st.remaining = bg_workers;
                st.generation += 1;
                pool.start_cv.notify_all();
            }

            // Main thread participates as worker 0.
            worker_run(0, &job);

            // Wait for all background workers to complete before `job` goes out of scope.
            {
                let mut st = pool.dispatch.lock().unwrap();
                while st.remaining > 0 {
                    st = pool.done_cv.wait(st).unwrap();
                }
                st.job = None;
            }

            self.old_ptr = job.next_lab.load(Ordering::Acquire).min(to_end);
            let par_err = job.error_status.load(Ordering::Acquire);
            if par_err != GC_STATUS_OK {
                *status = par_err;
                return true;
            }

            // Merge per-worker outputs on main thread.
            let mut special_cells: Vec<u32> = Vec::new();
            for cell in &job.outputs {
                let out = unsafe { &mut *cell.get() };
                for &ext_id in &out.marked_exts {
                    if let Some(slot) = self.externals.get_mut(ext_id as usize) {
                        slot.marked = true;
                    }
                }
                for (w, &bits) in out.seen_shapes.iter().enumerate() {
                    let mut new_bits = bits & !seen_shapes[w];
                    if new_bits != 0 {
                        seen_shapes[w] |= new_bits;
                        while new_bits != 0 {
                            let tz = new_bits.trailing_zeros();
                            let shape_id = ((w as u32) << 6) | tz;
                            roots.on_live_object_shape(shape_id);
                            new_bits &= new_bits - 1;
                        }
                    }
                }
                for &shape_id in &out.large_shapes {
                    record_live_shape(seen_shapes, shape_id, roots);
                }
                special_cells.append(&mut out.special_cells);
                for &off in &out.flagged_colls {
                    iters.push_flagged(off);
                }
            }

            // Process deferred WeakMap/WeakSet/WeakRef/NativeFn cells serially on main thread,
            // then Cheney-scan any newly evacuated tail cells.
            let mut tail_scan = self.old_ptr;
            for off in special_cells {
                if *status != GC_STATUS_OK {
                    break;
                }
                let p = unsafe { self.cage.base_ptr().add(off as usize) };
                let hdr = unsafe { *(p as *const CellHeader) };
                if hdr.kind() == Some(CellKind::Object) {
                    unsafe {
                        crate::gc_tombstone::collapse_iter_obj_before_scan(self.cage.base_ptr(), HeapPtr32::new(off));
                        let mut evac = super::gc_snapshot::MajorEvac::new(self, status);
                        crate::gc_telemetry::scan_object_slots(p, hdr.aux(), &mut evac);
                        iters.push_target(p);
                    }
                    continue;
                }
                self.scan_major_cell(
                    off,
                    hdr,
                    roots,
                    weak_cells,
                    weak_refs.as_deref_mut(),
                    status,
                );
            }
            self.scan_cheney::<true>(
                &mut tail_scan,
                weak_cells,
                Some(super::gc_snapshot::MajorScanCtx {
                    seen_shapes,
                    roots,
                    weak_refs,
                    iters,
                }),
                None,
                status,
            );
            *scan = tail_scan;
            true
        }
    }
}
