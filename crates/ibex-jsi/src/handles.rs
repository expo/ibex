use crate::error::{
    IBEX_JSI_BIGINT, IBEX_JSI_BOOL, IBEX_JSI_BORROWED_FLAG, IBEX_JSI_GLOBAL, IBEX_JSI_NULL,
    IBEX_JSI_NUMBER, IBEX_JSI_OBJECT, IBEX_JSI_RAW_VALUE, IBEX_JSI_STRING, IBEX_JSI_SYMBOL,
    IBEX_JSI_UNDEFINED, IbexJsiValue,
};
use crate::host_bridge::{HostFnSlot, HostObjectSlot, IbexJsiDestroyFn};
use ibex_value::Value;
use ibex_vm::host::HostRootSlot;
use ibex_vm::{HostRoot, Vm};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// C-ABI-visible slot entry mirroring live `NativeStateBox` pointers for zero-FFI
/// `hasNativeState` / `getNativeState` lookups in C++. `gen_tag == 0` marks an empty or swept slot.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FastNativeStateEntry {
    pub ptr: *mut c_void,
    pub gen_tag: u16,
    pub _pad: [u8; 6],
}

impl FastNativeStateEntry {
    pub const EMPTY: Self = Self {
        ptr: ptr::null_mut(),
        gen_tag: 0,
        _pad: [0; 6],
    };
}

pub type IbexJsiHandle = u64;

/// High bit marking a handle backed by a C++ external root slab `(slab_id << 32 | idx)`.
pub const SLAB_HANDLE_BIT: u64 = 1u64 << 63;

pub const CB_MAX_DEPTH: usize = 16;
pub const CB_SLOTS_PER_FRAME: usize = 9;

/// Direct read/write view into pinned VM tables for zero-FFI C++ fast paths on the runtime thread.
#[repr(C)]
pub struct IbexJsiFastView {
    pub host_roots_ptr: *mut u8,
    pub host_roots_len: usize,
    pub host_root_stride: usize,
    pub host_root_val_offset: usize,
    pub cage_base_ptr: *const *mut u8,
    pub nursery_start_ptr: *const u32,
    pub nursery_end_ptr: *const u32,
    pub nursery_ptr_ptr: *mut u32,
    pub heap_nursery_ptr_ptr: *mut u32,
    pub state_nursery_end_ptr: *const u32,
    pub gc_stress_ptr: *const bool,
    pub object_proto_ptr: *const u32,
    pub array_proto_ptr: *const u32,
    pub promise_proto_ptr: *const u32,
    pub proto_epoch_ptr: *const u32,
    pub cached_proto_ptr_ptr: *const u32,
    pub cached_proto_shape_ptr: *const u32,
    pub cached_proto_gc_ptr: *const u64,
    pub minor_gcs_ptr: *const u64,
    pub major_gcs_ptr: *const u64,
    pub ept_entries_ptr: *const *mut u8,
    pub ept_len_ptr: *const u32,
    pub c_microtasks_len_ptr: *const u32,
    pub rust_microtasks_len_ptr: *const u32,
    pub global_obj_ptr: *const u32,
    pub active_vm_ptr: *mut *mut c_void,
    pub cb_depth_ptr: *mut usize,
    pub heap_oom_ptr: *const bool,
    pub heap_corrupt_ptr: *const bool,
    pub atoms_oom_ptr: *const bool,
    pub remembered_overflow_ptr: *const bool,
    pub uint8_array_proto_ptr: *const u32,
    pub native_state_slots_ptr: *const *const c_void,
    pub native_state_slots_len_ptr: *const usize,
    pub fallback_native_state_count_ptr: *const usize,
    pub default_obj_shape: u32,
    pub then_encoded_atom: u32,
    pub global_slot_idx: u32,
    pub _pad: u32,
}

impl IbexJsiFastView {
    pub const EMPTY: Self = Self {
        host_roots_ptr: ptr::null_mut(),
        host_roots_len: 0,
        host_root_stride: size_of::<HostRootSlot>(),
        host_root_val_offset: offset_of!(HostRootSlot, value),
        cage_base_ptr: ptr::null(),
        nursery_start_ptr: ptr::null(),
        nursery_end_ptr: ptr::null(),
        nursery_ptr_ptr: ptr::null_mut(),
        heap_nursery_ptr_ptr: ptr::null_mut(),
        state_nursery_end_ptr: ptr::null(),
        gc_stress_ptr: ptr::null(),
        object_proto_ptr: ptr::null(),
        array_proto_ptr: ptr::null(),
        promise_proto_ptr: ptr::null(),
        proto_epoch_ptr: ptr::null(),
        cached_proto_ptr_ptr: ptr::null(),
        cached_proto_shape_ptr: ptr::null(),
        cached_proto_gc_ptr: ptr::null(),
        minor_gcs_ptr: ptr::null(),
        major_gcs_ptr: ptr::null(),
        ept_entries_ptr: ptr::null(),
        ept_len_ptr: ptr::null(),
        c_microtasks_len_ptr: ptr::null(),
        rust_microtasks_len_ptr: ptr::null(),
        global_obj_ptr: ptr::null(),
        active_vm_ptr: ptr::null_mut(),
        cb_depth_ptr: ptr::null_mut(),
        heap_oom_ptr: ptr::null(),
        heap_corrupt_ptr: ptr::null(),
        atoms_oom_ptr: ptr::null(),
        remembered_overflow_ptr: ptr::null(),
        uint8_array_proto_ptr: ptr::null(),
        native_state_slots_ptr: ptr::null(),
        native_state_slots_len_ptr: ptr::null(),
        fallback_native_state_count_ptr: ptr::null(),
        default_obj_shape: 0,
        then_encoded_atom: 0,
        global_slot_idx: u32::MAX,
        _pad: 0,
    };
}

/// Thread-safe, runtime-outliving sink for releasing JSI handles from any thread,
/// during GC finalization, or during runtime teardown without touching `&mut Vm`.
pub struct IbexJsiHandleSink {
    pending_len: AtomicUsize,
    inner: Mutex<SinkInner>,
}

struct SinkInner {
    closed: bool,
    pending: Vec<IbexJsiHandle>,
}

impl IbexJsiHandleSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            pending_len: AtomicUsize::new(0),
            inner: Mutex::new(SinkInner {
                closed: false,
                pending: Vec::with_capacity(64),
            }),
        })
    }

    #[inline]
    pub fn has_pending(&self) -> bool {
        self.pending_len.load(Ordering::Relaxed) != 0
    }

    pub fn enqueue(&self, handle: IbexJsiHandle) {
        if handle == 0 {
            return;
        }
        if let Ok(mut guard) = self.inner.lock()
            && !guard.closed
        {
            guard.pending.push(handle);
            self.pending_len
                .store(guard.pending.len(), Ordering::Release);
        }
    }

    pub fn close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.closed = true;
            guard.pending.clear();
            self.pending_len.store(0, Ordering::Release);
        }
    }

    pub fn drain_into(&self, dst: &mut Vec<IbexJsiHandle>) {
        dst.clear();
        if !self.has_pending() {
            return;
        }
        if let Ok(mut guard) = self.inner.lock() {
            if guard.pending.is_empty() {
                self.pending_len.store(0, Ordering::Relaxed);
                return;
            }
            dst.extend_from_slice(&guard.pending);
            guard.pending.clear();
            self.pending_len.store(0, Ordering::Release);
        }
    }
}

/// Mask for the 31-bit generation packed into non-slab handles (bit 63 is `SLAB_HANDLE_BIT`).
pub const HANDLE_GEN_MASK: u32 = 0x7FFF_FFFF;

#[inline]
pub fn pack_root(root: HostRoot) -> IbexJsiHandle {
    (((root.generation & HANDLE_GEN_MASK) as u64) << 32) | (root.index as u64 + 1)
}

#[inline]
pub fn unpack_root_parts(handle: IbexJsiHandle) -> Option<(u32, u32)> {
    let idx = ((handle & 0xFFFF_FFFF) as u32).checked_sub(1)?;
    let gen31 = ((handle >> 32) as u32) & HANDLE_GEN_MASK;
    Some((idx, gen31))
}

#[inline]
fn unpin_handle_in_vm(vm: &mut Vm, handle: IbexJsiHandle) {
    if (handle & SLAB_HANDLE_BIT) != 0 {
        return;
    }
    if let Some((idx, gen31)) = unpack_root_parts(handle)
        && let Some(full_gen) = vm
            .roots
            .host_roots
            .get(idx as usize)
            .filter(|s| s.live && (s.generation & HANDLE_GEN_MASK) == gen31)
            .map(|s| s.generation)
    {
        vm.unpin_host_root(HostRoot {
            index: idx,
            generation: full_gen,
            turn_id: 0,
        });
    }
}

pub const WEAK_SWEEP_MIN_THRESHOLD: usize = 4096;

pub struct CppOwnerGuard {
    pub ptr: *mut c_void,
    pub destroy: Option<IbexJsiDestroyFn>,
}

impl CppOwnerGuard {
    pub fn new(ptr: *mut c_void, destroy: Option<IbexJsiDestroyFn>) -> Self {
        Self { ptr, destroy }
    }

    pub fn disarm(&mut self) {
        self.ptr = ptr::null_mut();
        self.destroy = None;
    }
}

impl Drop for CppOwnerGuard {
    fn drop(&mut self) {
        if let Some(d) = self.destroy.take()
            && !self.ptr.is_null()
        {
            unsafe { d(self.ptr) };
        }
    }
}

pub struct FallbackNativeState {
    pub weak: HostRoot,
    pub guard: CppOwnerGuard,
    pub external_bytes: usize,
}

pub struct ExternalPressureRecord {
    pub weak: HostRoot,
    pub bytes: usize,
}

/// Per-object cap for advisory `setExternalMemoryPressure` amounts so totals cannot overflow.
#[cfg(target_pointer_width = "64")]
pub const MAX_OBJECT_EXTERNAL_BYTES: usize = 1usize << 38;
#[cfg(not(target_pointer_width = "64"))]
pub const MAX_OBJECT_EXTERNAL_BYTES: usize = 1usize << 28;

pub fn compute_external_pressure_min_threshold(max_heap_bytes: usize) -> usize {
    (max_heap_bytes / 4).clamp(512 * 1024, 16 * 1024 * 1024)
}

pub struct NativeBufferRecord {
    pub ext_id: u32,
    pub weak_ab: Option<HostRoot>,
    pub token: Weak<usize>,
    pub guard: CppOwnerGuard,
}

pub struct HostFnBucket {
    pub mod_id: u16,
    pub slots: Vec<Option<HostFnSlot>>,
    pub free_ops: Vec<u16>,
}

/// Core runtime wrapper owned by the C++ `IbexRuntime` via opaque pointer.
pub struct IbexJsiRuntime {
    pub vm: UnsafeCell<Vm>,
    /// Non-null while executing inside a re-entrant VM callback (HostFunction / HostObject trap).
    pub active_vm: Cell<*mut Vm>,
    pub fast_view: UnsafeCell<IbexJsiFastView>,
    pub cached_proto_ptr: Cell<u32>,
    pub cached_proto_shape: Cell<u32>,
    pub cached_proto_gc: Cell<u64>,
    pub cb_root_handles: UnsafeCell<Vec<IbexJsiHandle>>,
    pub cb_slab_base: Cell<*mut u8>,
    pub cb_slab_count: Cell<usize>,
    pub cb_slab_stride: Cell<usize>,
    pub cb_depth: Cell<usize>,
    pub native_entry_depth: Cell<u32>,
    pub sink: Arc<IbexJsiHandleSink>,
    pub drain_buf: RefCell<Vec<IbexJsiHandle>>,
    pub host_fn_buckets: UnsafeCell<Vec<HostFnBucket>>,
    pub host_obj_slots: UnsafeCell<Vec<Option<HostObjectSlot>>>,
    pub host_obj_free: RefCell<Vec<u32>>,
    pub host_obj_atom: Cell<u32>,
    pub error_brand_atom: Cell<u32>,
    pub error_name_atom: Cell<u32>,
    pub error_obj_shape: Cell<u32>,
    pub host_obj_handler: RefCell<Option<HostRoot>>,
    pub fallback_native_states: RefCell<Vec<FallbackNativeState>>,
    pub fallback_native_state_count: Cell<usize>,
    pub fallback_native_index: RefCell<HashMap<u32, usize>>,
    pub fallback_native_index_gc: Cell<u64>,
    pub external_pressure_records: RefCell<Vec<ExternalPressureRecord>>,
    pub external_pressure_index: RefCell<HashMap<u32, usize>>,
    pub external_pressure_index_gc: Cell<u64>,
    pub fast_native_states: Rc<UnsafeCell<Vec<FastNativeStateEntry>>>,
    pub fast_native_states_ptr: Cell<*const FastNativeStateEntry>,
    pub fast_native_states_len: Cell<usize>,
    pub native_buffers_by_ext: RefCell<HashMap<u32, NativeBufferRecord>>,
    pub native_buffers_empty: RefCell<Vec<NativeBufferRecord>>,
    pub last_major_gc: Cell<u64>,
    pub last_native_buf_gc: Cell<u64>,
    pub live_weak_resources: Cell<usize>,
    pub weak_sweep_threshold: Cell<usize>,
    pub live_weak_external_bytes: Cell<usize>,
    pub live_plain_external_bytes: Rc<Cell<usize>>,
    pub external_pressure_min_threshold: usize,
    pub external_pressure_threshold: Cell<usize>,
    pub plain_midturn_threshold: Cell<usize>,
    pub in_weak_sweep: Cell<bool>,
    pub in_gc: Rc<Cell<bool>>,
    /// Cancellation tokens for live async prewarm jobs handed off to loaded modules in this runtime.
    pub active_prewarm_cancels: RefCell<Vec<Arc<std::sync::atomic::AtomicBool>>>,
}

pub(crate) struct SweepGuard<'a>(&'a Cell<bool>, bool);

impl<'a> SweepGuard<'a> {
    #[inline]
    pub(crate) fn enter(flag: &'a Cell<bool>) -> Self {
        let prev = flag.replace(true);
        Self(flag, prev)
    }
}

impl Drop for SweepGuard<'_> {
    fn drop(&mut self) {
        self.0.set(self.1);
    }
}

impl IbexJsiRuntime {
    pub fn new(vm: Vm, error_brand_atom: u32, error_name_atom: u32) -> Self {
        let ext_min = compute_external_pressure_min_threshold(vm.heap.max_heap_bytes);
        Self {
            vm: UnsafeCell::new(vm),
            active_vm: Cell::new(ptr::null_mut()),
            fast_view: UnsafeCell::new(IbexJsiFastView::EMPTY),
            cached_proto_ptr: Cell::new(0),
            cached_proto_shape: Cell::new(0),
            cached_proto_gc: Cell::new(u64::MAX),
            cb_root_handles: UnsafeCell::new(Vec::new()),
            cb_slab_base: Cell::new(ptr::null_mut()),
            cb_slab_count: Cell::new(0),
            cb_slab_stride: Cell::new(0),
            cb_depth: Cell::new(0),
            native_entry_depth: Cell::new(0),
            sink: IbexJsiHandleSink::new(),
            drain_buf: RefCell::new(Vec::with_capacity(64)),
            host_fn_buckets: UnsafeCell::new(Vec::new()),
            host_obj_slots: UnsafeCell::new(Vec::new()),
            host_obj_free: RefCell::new(Vec::new()),
            host_obj_atom: Cell::new(0),
            error_brand_atom: Cell::new(error_brand_atom),
            error_name_atom: Cell::new(error_name_atom),
            error_obj_shape: Cell::new(0),
            host_obj_handler: RefCell::new(None),
            fallback_native_states: RefCell::new(Vec::new()),
            fallback_native_state_count: Cell::new(0),
            fallback_native_index: RefCell::new(HashMap::new()),
            fallback_native_index_gc: Cell::new(u64::MAX),
            external_pressure_records: RefCell::new(Vec::new()),
            external_pressure_index: RefCell::new(HashMap::new()),
            external_pressure_index_gc: Cell::new(u64::MAX),
            fast_native_states: Rc::new(UnsafeCell::new(Vec::new())),
            fast_native_states_ptr: Cell::new(ptr::null()),
            fast_native_states_len: Cell::new(0),
            native_buffers_by_ext: RefCell::new(HashMap::new()),
            native_buffers_empty: RefCell::new(Vec::new()),
            last_major_gc: Cell::new(0),
            last_native_buf_gc: Cell::new(0),
            live_weak_resources: Cell::new(0),
            weak_sweep_threshold: Cell::new(WEAK_SWEEP_MIN_THRESHOLD),
            live_weak_external_bytes: Cell::new(0),
            live_plain_external_bytes: Rc::new(Cell::new(0)),
            external_pressure_min_threshold: ext_min,
            external_pressure_threshold: Cell::new(ext_min),
            plain_midturn_threshold: Cell::new(ext_min),
            in_weak_sweep: Cell::new(false),
            in_gc: Rc::new(Cell::new(false)),
            active_prewarm_cancels: RefCell::new(Vec::new()),
        }
    }

    #[inline(always)]
    pub fn from_vm_fast(vm: &Vm) -> Option<&'static IbexJsiRuntime> {
        let ptr = vm.host_ext.fast_ctx.cast::<IbexJsiRuntime>();
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &*ptr })
        }
    }
    pub fn vm_ref(&self) -> &Vm {
        let active = self.active_vm.get();
        if !active.is_null() {
            unsafe { &*active }
        } else {
            unsafe { &*self.vm.get() }
        }
    }

    #[allow(clippy::mut_from_ref)]
    pub fn vm_mut(&self) -> &mut Vm {
        let active = self.active_vm.get();
        if !active.is_null() {
            unsafe { &mut *active }
        } else {
            unsafe { &mut *self.vm.get() }
        }
    }

    /// Re-entrantly enter a C++ callback from inside a VM callback without violating Rust aliasing.
    pub fn with_active_vm<R>(&self, vm: &mut Vm, f: impl FnOnce() -> R) -> R {
        struct ActiveGuard<'a> {
            rt: &'a IbexJsiRuntime,
            prev: *mut Vm,
            prev_depth: u32,
        }
        impl Drop for ActiveGuard<'_> {
            fn drop(&mut self) {
                self.rt.native_entry_depth.set(self.prev_depth);
                self.rt.active_vm.set(self.prev);
            }
        }
        let prev = self.active_vm.replace(vm as *mut Vm);
        let prev_depth = self.native_entry_depth.get();
        self.native_entry_depth.set(prev_depth.saturating_add(1));
        let _guard = ActiveGuard {
            rt: self,
            prev,
            prev_depth,
        };
        f()
    }

    #[inline(always)]
    pub fn drain_released_handles(&self) {
        if self.sink.has_pending() {
            self.drain_sink_cold();
        }
        if self.vm_ref().heap.major_gcs != self.last_major_gc.get() || self.weak_sweep_due() {
            self.maybe_sweep_weak_resources(false);
        }
        self.sweep_dead_native_buffers_if_gc();
    }

    /// Reclaim native MutableBuffer guards whose backing `ExternalBuffer` was collected by
    /// either a minor or major GC (detected via `token.strong_count() == 0`), returning large
    /// C++ buffers to the OS/allocator immediately without forcing a major GC.
    #[inline]
    pub fn sweep_dead_native_buffers_if_gc(&self) {
        let vm = self.vm_ref();
        let gc_gen = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        if gc_gen == self.last_native_buf_gc.get() {
            return;
        }
        self.last_native_buf_gc.set(gc_gen);
        if self.native_buffers_by_ext.borrow().is_empty()
            && self.native_buffers_empty.borrow().is_empty()
        {
            return;
        }
        self.sweep_dead_native_buffers_by_token_cold();
    }

    #[cold]
    #[inline(never)]
    fn sweep_dead_native_buffers_by_token_cold(&self) {
        let mut dead_roots = Vec::new();
        let mut dead_guards = Vec::new();
        {
            let mut by_ext = self.native_buffers_by_ext.borrow_mut();
            let dead_keys: Vec<u32> = by_ext
                .iter()
                .filter_map(|(&k, rec)| (rec.token.strong_count() == 0).then_some(k))
                .collect();
            for k in dead_keys {
                if let Some(item) = by_ext.remove(&k) {
                    dead_guards.push(item.guard);
                }
            }
        }
        let removed_empty = {
            let mut list = self.native_buffers_empty.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let is_dead = match &list[i].weak_ab {
                    None => list[i].token.strong_count() == 0,
                    Some(weak_root) => {
                        list[i].token.strong_count() == 0
                            && self
                                .vm_ref()
                                .read_host_root(weak_root)
                                .and_then(|w| self.vm_ref().deref_weak_ref(w))
                                .is_none()
                    }
                };
                if is_dead {
                    let item = list.swap_remove(i);
                    if let Some(r) = item.weak_ab {
                        dead_roots.push(r);
                    }
                    dead_guards.push(item.guard);
                } else {
                    i += 1;
                }
            }
            dead_roots.len()
        };
        if !dead_roots.is_empty() {
            let vm = self.vm_mut();
            for r in dead_roots {
                vm.unpin_host_root(r);
            }
            self.live_weak_resources
                .set(self.live_weak_resources.get().saturating_sub(removed_empty));
        }
        drop(dead_guards);
    }

    /// O(1) amortized lookup into `fallback_native_states` using a GC-generation-tagged pointer index.
    pub fn find_fallback_native_state(&self, val: Value) -> Option<usize> {
        let ptr = val.as_ptr()?;
        let list = self.fallback_native_states.borrow();
        if list.is_empty() {
            return None;
        }
        let vm = self.vm_ref();
        let gc_gen = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        let mut idx_map = self.fallback_native_index.borrow_mut();
        if self.fallback_native_index_gc.get() != gc_gen {
            idx_map.clear();
            for (i, entry) in list.iter().enumerate() {
                if let Some(target) = vm
                    .read_host_root(&entry.weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    && let Some(tp) = target.as_ptr()
                {
                    idx_map.insert(tp.raw(), i);
                }
            }
            self.fallback_native_index_gc.set(gc_gen);
        }
        idx_map.get(&ptr.raw()).copied()
    }

    #[cold]
    #[inline(never)]
    fn drain_sink_cold(&self) {
        let mut pending = self.drain_buf.borrow_mut();
        self.sink.drain_into(&mut pending);
        if !pending.is_empty() {
            let vm = self.vm_mut();
            for &handle in pending.iter() {
                unpin_handle_in_vm(vm, handle);
            }
            pending.clear();
        }
    }

    #[inline]
    pub fn release_handles_batch(&self, handles: &[IbexJsiHandle]) {
        let vm = self.vm_mut();
        for &handle in handles {
            unpin_handle_in_vm(vm, handle);
        }
        if vm.heap.major_gcs != self.last_major_gc.get() || self.weak_sweep_due() {
            self.maybe_sweep_weak_resources(false);
        }
    }

    #[inline]
    pub fn can_clear_weak_refs(&self) -> bool {
        if self.in_gc.get() || self.in_weak_sweep.get() {
            return false;
        }
        let vm = self.vm_ref();
        vm.roots.active_frames == 0
            && self.active_vm.get().is_null()
            && vm.state.pad0 == 0
            && !vm.has_pending_microtasks()
    }

    #[inline]
    pub fn total_external_bytes(&self) -> usize {
        self.live_weak_external_bytes
            .get()
            .saturating_add(self.live_plain_external_bytes.get())
    }

    #[inline]
    pub fn external_pressure_due(&self) -> bool {
        let ext_thresh = self.external_pressure_threshold.get();
        ext_thresh < usize::MAX && self.total_external_bytes() >= ext_thresh
    }

    #[inline]
    pub fn weak_sweep_due(&self) -> bool {
        self.live_weak_resources.get() >= self.weak_sweep_threshold.get()
            || self.external_pressure_due()
    }

    #[inline]
    pub fn adjust_weak_external_bytes(&self, old: usize, new: usize) {
        let cur = self.live_weak_external_bytes.get();
        self.live_weak_external_bytes
            .set(cur.saturating_sub(old).saturating_add(new));
    }

    #[inline]
    pub fn adjust_plain_external_bytes(&self, old: usize, new: usize) {
        let cur = self.live_plain_external_bytes.get();
        self.live_plain_external_bytes
            .set(cur.saturating_sub(old).saturating_add(new));
    }

    /// O(1) amortized lookup into `external_pressure_records` using a GC-generation-tagged index.
    pub fn find_external_pressure_record(&self, val: Value) -> Option<usize> {
        let ptr = val.as_ptr()?;
        let list = self.external_pressure_records.borrow();
        if list.is_empty() {
            return None;
        }
        let vm = self.vm_ref();
        let gc_gen = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        let mut idx_map = self.external_pressure_index.borrow_mut();
        if self.external_pressure_index_gc.get() != gc_gen {
            idx_map.clear();
            for (i, entry) in list.iter().enumerate() {
                if let Some(target) = vm
                    .read_host_root(&entry.weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    && let Some(tp) = target.as_ptr()
                {
                    idx_map.insert(tp.raw(), i);
                }
            }
            self.external_pressure_index_gc.set(gc_gen);
        }
        idx_map.get(&ptr.raw()).copied()
    }

    /// Remove and return any standalone external-pressure byte count tracked for `val` (used when
    /// attaching `NativeState` or resetting pressure to zero). Does not allocate or trigger GC.
    pub fn take_external_pressure_record(&self, val: Value) -> usize {
        let Some(idx) = self.find_external_pressure_record(val) else {
            return 0;
        };
        let removed_raw = val.as_ptr().map(|p| p.raw());
        let (item, moved_raw) = {
            let mut list = self.external_pressure_records.borrow_mut();
            let item = list.swap_remove(idx);
            let moved = if idx < list.len() {
                let vm = self.vm_ref();
                vm.read_host_root(&list[idx].weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    .and_then(|t| t.as_ptr())
                    .map(|p| p.raw())
            } else {
                None
            };
            (item, moved)
        };
        let gc_gen = {
            let vm = self.vm_ref();
            vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs)
        };
        if self.external_pressure_index_gc.get() == gc_gen {
            let mut idx_map = self.external_pressure_index.borrow_mut();
            if let Some(raw) = removed_raw {
                idx_map.remove(&raw);
            }
            if let Some(mraw) = moved_raw {
                idx_map.insert(mraw, idx);
            }
        } else {
            self.external_pressure_index_gc.set(u64::MAX);
            self.external_pressure_index.borrow_mut().clear();
        }
        self.vm_mut().unpin_host_root(item.weak);
        self.live_weak_resources
            .set(self.live_weak_resources.get().saturating_sub(1));
        self.adjust_weak_external_bytes(item.bytes, 0);
        item.bytes
    }

    /// Lower elevated external-pressure thresholds after normal major GCs so a transient peak
    /// does not delay future sweeps.
    #[inline]
    pub fn relax_external_pressure_thresholds(&self) {
        let total_cap = self
            .total_external_bytes()
            .saturating_mul(2)
            .max(self.external_pressure_min_threshold);
        if total_cap < self.external_pressure_threshold.get() {
            self.external_pressure_threshold.set(total_cap);
        }
        let plain_cap = self
            .live_plain_external_bytes
            .get()
            .saturating_mul(2)
            .max(self.external_pressure_min_threshold);
        if plain_cap < self.plain_midturn_threshold.get() {
            self.plain_midturn_threshold.set(plain_cap);
        }
    }

    /// Trigger a full weak-resource sweep between turns when count or external byte pressure hits
    /// its geometric threshold, or a mid-turn safepoint major GC when plain `NativeState` external
    /// pressure exceeds `plain_midturn_threshold`.
    ///
    /// @ref LLP 0038#4-gc-reclamation-and-finalization -- external memory pressure reclamation
    #[inline]
    pub fn maybe_trigger_external_pressure_gc(&self) {
        if self.in_weak_sweep.get() {
            return;
        }
        if self.weak_sweep_due() && self.can_clear_weak_refs() {
            self.sweep_at_threshold_cold();
            return;
        }
        if !self.can_clear_weak_refs() {
            let plain = self.live_plain_external_bytes.get();
            let plain_thresh = self.plain_midturn_threshold.get();
            if plain_thresh < usize::MAX && plain >= plain_thresh {
                self.collect_plain_pressure_midturn_cold();
            }
        }
    }

    /// Run a safepoint compacting major GC under `in_weak_sweep` protection so plain
    /// `NativeStateBox` destructors running during `CapTable::sweep_unmarked` cannot re-enter GC.
    /// Returns `true` only when the collection actually ran.
    #[cold]
    #[inline(never)]
    pub fn collect_major_safepoint_guarded(&self) -> bool {
        if self.in_gc.get() || self.in_weak_sweep.get() {
            return false;
        }
        let _sweep_guard = SweepGuard::enter(&self.in_weak_sweep);
        let collected = {
            let _gc_guard = SweepGuard::enter(&self.in_gc);
            self.vm_mut().collect_major_at_safepoint().is_ok()
        };
        if collected {
            self.last_major_gc.set(self.vm_ref().heap.major_gcs);
            self.sweep_dead_native_buffers_if_gc();
            self.update_plain_pressure_threshold_after_major();
            return true;
        }
        false
    }

    #[cold]
    #[inline(never)]
    fn collect_plain_pressure_midturn_cold(&self) {
        if self.sink.has_pending() {
            self.drain_sink_cold();
        }
        let _ = self.collect_major_safepoint_guarded();
    }

    pub fn update_plain_pressure_threshold_after_major(&self) {
        let surviving_plain = self.live_plain_external_bytes.get();
        let next_plain = surviving_plain
            .saturating_mul(2)
            .max(self.external_pressure_min_threshold);
        self.plain_midturn_threshold.set(next_plain);
        if self.live_weak_external_bytes.get() == 0 {
            self.external_pressure_threshold.set(next_plain);
        } else {
            self.relax_external_pressure_thresholds();
        }
    }

    /// Run `clear_weak_refs()` + `sweep_weak_resources_after_gc()` with `in_weak_sweep` held
    /// across both the GC (where plain `NativeStateBox` destructors run) and the weak-table sweeps.
    /// Returns `true` only when `clear_weak_refs()` actually ran.
    pub fn run_weak_sweep_gc(&self) -> bool {
        if !self.can_clear_weak_refs() {
            return false;
        }
        let _sweep_guard = SweepGuard::enter(&self.in_weak_sweep);
        let collected = {
            let _gc_guard = SweepGuard::enter(&self.in_gc);
            self.vm_mut().clear_weak_refs().is_ok()
        };
        if collected {
            self.sweep_weak_resources_after_gc();
            return true;
        }
        false
    }

    /// Return raw `Value` bits at the end of a top-level raw JS call, rooting `v` across any
    /// deferred turn-boundary weak-resource sweep.
    #[inline]
    pub fn finish_raw_turn_value(&self, v: Value) -> u64 {
        if self.weak_sweep_due() && self.can_clear_weak_refs() {
            let saved = self.vm_mut().push_root(v);
            self.maybe_sweep_weak_resources(false);
            let live = self.vm_ref().root_at(saved);
            self.vm_mut().pop_roots(saved);
            live.raw()
        } else {
            v.raw()
        }
    }

    /// Record a newly created WeakRef-tracked host resource (HostFunction, HostObject,
    /// non-plain NativeState, or MutableBuffer) and sweep geometrically between turns so
    /// tight creation/release loops stay bounded in memory and reuse slot indices.
    ///
    /// @ref LLP 0038#4-gc-reclamation-and-finalization -- geometric weak-resource sweep
    #[inline]
    pub fn on_weak_resource_added(&self) {
        let next = self.live_weak_resources.get().saturating_add(1);
        self.live_weak_resources.set(next);
        if self.weak_sweep_due() {
            self.sweep_at_threshold_cold();
        }
    }

    #[cold]
    #[inline(never)]
    fn sweep_at_threshold_cold(&self) {
        if self.in_weak_sweep.get() {
            return;
        }
        if self.sink.has_pending() {
            self.drain_sink_cold();
        }
        let _ = self.run_weak_sweep_gc();
    }

    /// Attempt to reclaim dead host handles and WeakRef-tracked host resources before failing
    /// an allocation with OOM or a full slot table. Returns `true` if reclamation ran.
    #[cold]
    #[inline(never)]
    pub fn try_reclaim_before_oom(&self) -> bool {
        if self.in_weak_sweep.get() {
            return false;
        }
        let had_pending = self.sink.has_pending();
        if had_pending {
            self.drain_sink_cold();
        }
        if self.can_clear_weak_refs()
            && (had_pending
                || self.live_weak_resources.get() > 0
                || self.total_external_bytes() > 0)
            && self.run_weak_sweep_gc()
        {
            return true;
        }
        if had_pending || self.live_plain_external_bytes.get() > 0 {
            return self.collect_major_safepoint_guarded();
        }
        false
    }

    pub fn sweep_weak_resources_after_gc(&self) {
        let _guard = SweepGuard::enter(&self.in_weak_sweep);

        let live_fns = self.sweep_dead_host_functions();
        let live_objs = self.sweep_dead_host_objects();
        let live_fb = self.sweep_dead_fallback_native_states();
        let live_bufs = self.sweep_dead_native_buffers();
        let live_ext = self.sweep_dead_external_pressure();
        let surviving = live_fns + live_objs + live_fb + live_bufs + live_ext;
        self.live_weak_resources.set(surviving);
        self.weak_sweep_threshold
            .set(surviving.saturating_mul(2).max(WEAK_SWEEP_MIN_THRESHOLD));
        let next_ext = self
            .total_external_bytes()
            .saturating_mul(2)
            .max(self.external_pressure_min_threshold);
        let next_plain = self
            .live_plain_external_bytes
            .get()
            .saturating_mul(2)
            .max(self.external_pressure_min_threshold);
        self.external_pressure_threshold.set(next_ext);
        self.plain_midturn_threshold.set(next_plain);
        self.last_major_gc.set(self.vm_ref().heap.major_gcs);
    }

    pub fn maybe_sweep_weak_resources(&self, force: bool) {
        if self.in_weak_sweep.get() {
            return;
        }
        let major_count = self.vm_ref().heap.major_gcs;
        let due = self.weak_sweep_due();
        if !force && !due && major_count == self.last_major_gc.get() {
            return;
        }
        // Never call clear_weak_refs while inside a nested JS frame or with pending microtasks.
        if !self.can_clear_weak_refs() {
            return;
        }
        if force || due {
            let _ = self.run_weak_sweep_gc();
        } else {
            // Normal collect_major() traces WeakRef targets strongly (LLP 0005.005); do not
            // recount un-cleared weak entries or ratchet weak_sweep_threshold upward here.
            self.last_major_gc.set(major_count);
            self.sweep_dead_native_buffers_if_gc();
            self.relax_external_pressure_thresholds();
        }
    }

    /// Check native stack headroom before entering a C++ `HostFunction` or `HostObject` hook.
    ///
    /// On outermost native entry (`active_frames == 0 && active_vm.is_null()`), refreshes
    /// `(vm.state.native_low, vm.state.native_reserve)` for the calling thread via
    /// [`ibex_vm::native_stack::reserve`] so direct C++ host calls before any JS closure runs
    /// (or after serialized thread switches) compare against the current thread's stack bounds.
    /// Falls back to a conservative depth limit when platform stack bounds are unavailable
    /// (`native_reserve == 0`).
    #[inline(never)]
    pub(crate) fn check_native_stack(&self, vm: &mut Vm) -> bool {
        const MAX_NATIVE_REENTRIES: u32 = 2_047;
        const FALLBACK_NATIVE_REENTRIES: u32 = if cfg!(debug_assertions) { 32 } else { 64 };
        if vm.roots.active_frames == 0 && self.active_vm.get().is_null() {
            (vm.state.native_low, vm.state.native_reserve) = ibex_vm::native_stack::reserve();
        }
        let depth = self.native_entry_depth.get();
        if vm.state.native_reserve == 0 {
            return depth >= FALLBACK_NATIVE_REENTRIES;
        }
        if depth >= MAX_NATIVE_REENTRIES {
            return true;
        }
        let marker = 0u8;
        let here = (&raw const marker).addr();
        here.wrapping_sub(vm.state.native_low) < vm.state.native_reserve
    }

    fn sweep_dead_host_functions(&self) -> usize {
        let mut dead_roots = Vec::new();
        let mut dead_guards = Vec::new();
        let mut freed_ext_bytes = 0usize;
        let mut surviving = 0usize;
        {
            let vm = self.vm_ref();
            let buckets = unsafe { &mut *self.host_fn_buckets.get() };
            for bucket in buckets.iter_mut() {
                for (op_idx, slot) in bucket.slots.iter_mut().enumerate() {
                    let Some(s_ref) = slot.as_ref() else {
                        continue;
                    };
                    let is_dead = vm
                        .read_host_root(&s_ref.weak)
                        .and_then(|w| vm.deref_weak_ref(w))
                        .is_none();
                    if is_dead {
                        if let Some(s) = slot.take() {
                            freed_ext_bytes = freed_ext_bytes.saturating_add(s.external_bytes);
                            dead_roots.push(s.weak);
                            dead_guards.push(s.guard);
                            bucket.free_ops.push(op_idx as u16);
                        }
                    } else {
                        surviving += 1;
                    }
                }
            }
        }
        if freed_ext_bytes > 0 {
            self.adjust_weak_external_bytes(freed_ext_bytes, 0);
        }
        let vm = self.vm_mut();
        for r in dead_roots {
            vm.unpin_host_root(r);
        }
        drop(dead_guards);
        surviving
    }

    fn sweep_dead_host_objects(&self) -> usize {
        let mut dead_roots = Vec::new();
        let mut dead_guards = Vec::new();
        let mut freed_ext_bytes = 0usize;
        let mut surviving = 0usize;
        {
            let vm = self.vm_ref();
            let slots = unsafe { &mut *self.host_obj_slots.get() };
            let mut free_list = self.host_obj_free.borrow_mut();
            for (idx, slot) in slots.iter_mut().enumerate() {
                let Some(s_ref) = slot.as_ref() else {
                    continue;
                };
                let is_dead = vm
                    .read_host_root(&s_ref.weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    .is_none();
                if is_dead {
                    if let Some(s) = slot.take() {
                        freed_ext_bytes = freed_ext_bytes.saturating_add(s.external_bytes);
                        dead_roots.push(s.weak);
                        dead_guards.push(s.guard);
                        free_list.push(idx as u32);
                    }
                } else {
                    surviving += 1;
                }
            }
        }
        if freed_ext_bytes > 0 {
            self.adjust_weak_external_bytes(freed_ext_bytes, 0);
        }
        let vm = self.vm_mut();
        for r in dead_roots {
            vm.unpin_host_root(r);
        }
        drop(dead_guards);
        surviving
    }

    fn sweep_dead_fallback_native_states(&self) -> usize {
        let mut dead_roots = Vec::new();
        let mut dead_guards = Vec::new();
        let mut freed_ext_bytes = 0usize;
        let surviving = {
            let vm = self.vm_ref();
            let mut list = self.fallback_native_states.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let alive = vm
                    .read_host_root(&list[i].weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    .is_some();
                if !alive {
                    let item = list.swap_remove(i);
                    freed_ext_bytes = freed_ext_bytes.saturating_add(item.external_bytes);
                    dead_roots.push(item.weak);
                    dead_guards.push(item.guard);
                } else {
                    i += 1;
                }
            }
            list.len()
        };
        self.fallback_native_state_count.set(surviving);
        if freed_ext_bytes > 0 {
            self.adjust_weak_external_bytes(freed_ext_bytes, 0);
        }
        if !dead_roots.is_empty() {
            self.fallback_native_index_gc.set(u64::MAX);
            self.fallback_native_index.borrow_mut().clear();
        }
        let vm = self.vm_mut();
        for r in dead_roots {
            vm.unpin_host_root(r);
        }
        drop(dead_guards);
        self.fallback_native_state_count.get()
    }

    fn sweep_dead_external_pressure(&self) -> usize {
        let mut dead_roots = Vec::new();
        let mut freed_ext_bytes = 0usize;
        let surviving = {
            let vm = self.vm_ref();
            let mut list = self.external_pressure_records.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let alive = vm
                    .read_host_root(&list[i].weak)
                    .and_then(|w| vm.deref_weak_ref(w))
                    .is_some();
                if !alive {
                    let item = list.swap_remove(i);
                    freed_ext_bytes = freed_ext_bytes.saturating_add(item.bytes);
                    dead_roots.push(item.weak);
                } else {
                    i += 1;
                }
            }
            list.len()
        };
        if freed_ext_bytes > 0 {
            self.adjust_weak_external_bytes(freed_ext_bytes, 0);
        }
        if !dead_roots.is_empty() {
            self.external_pressure_index_gc.set(u64::MAX);
            self.external_pressure_index.borrow_mut().clear();
            let vm = self.vm_mut();
            for r in dead_roots {
                vm.unpin_host_root(r);
            }
        }
        surviving
    }

    fn sweep_dead_native_buffers(&self) -> usize {
        let mut dead_roots = Vec::new();
        let mut dead_guards = Vec::new();
        {
            let mut by_ext = self.native_buffers_by_ext.borrow_mut();
            let dead_keys: Vec<u32> = by_ext
                .iter()
                .filter_map(|(&k, rec)| (rec.token.strong_count() == 0).then_some(k))
                .collect();
            for k in dead_keys {
                if let Some(item) = by_ext.remove(&k) {
                    dead_guards.push(item.guard);
                }
            }
        }
        let mut surviving_weak = 0usize;
        {
            let vm = self.vm_ref();
            let mut list = self.native_buffers_empty.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let alive = match &list[i].weak_ab {
                    None => list[i].token.strong_count() > 0,
                    Some(weak_root) => {
                        list[i].token.strong_count() > 0
                            || vm
                                .read_host_root(weak_root)
                                .and_then(|w| vm.deref_weak_ref(w))
                                .is_some()
                    }
                };
                if !alive {
                    let item = list.swap_remove(i);
                    if let Some(r) = item.weak_ab {
                        dead_roots.push(r);
                    }
                    dead_guards.push(item.guard);
                } else {
                    if list[i].weak_ab.is_some() {
                        surviving_weak += 1;
                    }
                    i += 1;
                }
            }
        }
        let vm = self.vm_mut();
        for r in dead_roots {
            vm.unpin_host_root(r);
        }
        drop(dead_guards);
        self.last_native_buf_gc
            .set(self.vm_ref().heap.minor_gcs.wrapping_add(self.vm_ref().heap.major_gcs));
        surviving_weak
    }

    #[inline]
    pub fn set_fast_native_state_slot(&self, cap_slot: u32, cap_gen: u16, ptr: *mut c_void) {
        let idx = cap_slot as usize;
        let vec = unsafe { &mut *self.fast_native_states.get() };
        if idx >= vec.len() {
            vec.resize(idx + 1, FastNativeStateEntry::EMPTY);
        }
        vec[idx] = FastNativeStateEntry {
            ptr,
            gen_tag: cap_gen,
            _pad: [0; 6],
        };
        self.fast_native_states_ptr.set(vec.as_ptr());
        self.fast_native_states_len.set(vec.len());
    }

    #[inline]
    pub fn update_fast_native_state_ptr(&self, cap_slot: u32, cap_gen: u16, ptr: *mut c_void) {
        let idx = cap_slot as usize;
        let vec = unsafe { &mut *self.fast_native_states.get() };
        if let Some(entry) = vec.get_mut(idx)
            && entry.gen_tag == cap_gen
        {
            entry.ptr = ptr;
        }
    }

    #[inline(always)]
    pub fn sync_fast_view_roots(&self) {
        let vm = self.vm_mut();
        let fv = unsafe { &mut *self.fast_view.get() };
        fv.host_roots_ptr = vm.roots.host_roots.as_mut_ptr().cast::<u8>();
        fv.host_roots_len = vm.roots.host_roots.len();
    }

    #[inline]
    pub fn pin_root_sync(&self, val: Value) -> HostRoot {
        let root = self.vm_mut().pin_host_root(val, 0);
        self.sync_fast_view_roots();
        root
    }

    #[inline]
    pub fn pin_value(&self, val: Value) -> IbexJsiHandle {
        pack_root(self.pin_root_sync(val))
    }

    pub fn alloc_root_slots(&self, out: &mut [IbexJsiHandle]) -> usize {
        let vm = self.vm_mut();
        for slot in out.iter_mut() {
            *slot = pack_root(vm.pin_host_root(Value::UNDEFINED, 0));
        }
        self.sync_fast_view_roots();
        out.len()
    }

    #[inline(always)]
    pub fn write_borrowed_slot(&self, handle: IbexJsiHandle, val: Value) {
        let idx = ((handle & 0xFFFF_FFFF) as u32 - 1) as usize;
        self.vm_mut().roots.host_roots[idx].value = val;
    }

    #[inline(always)]
    pub fn box_borrowed_value(
        &self,
        val: Value,
        slot_handle: IbexJsiHandle,
        wrote: &mut bool,
    ) -> IbexJsiValue {
        if val.is_undefined() {
            IbexJsiValue::UNDEFINED
        } else if val.is_null() {
            IbexJsiValue::NULL
        } else if let Some(b) = val.as_bool() {
            IbexJsiValue::from_bool(b)
        } else if let Some(n) = val.as_f64() {
            IbexJsiValue::from_number(n)
        } else {
            let kind = if val.is_object() {
                IBEX_JSI_OBJECT
            } else if val.is_string() {
                IBEX_JSI_STRING
            } else if val.is_bigint() {
                IBEX_JSI_BIGINT
            } else if val.is_symbol() {
                IBEX_JSI_SYMBOL
            } else {
                return IbexJsiValue::UNDEFINED;
            };
            self.write_borrowed_slot(slot_handle, val);
            *wrote = true;
            IbexJsiValue::from_handle(kind | IBEX_JSI_BORROWED_FLAG, slot_handle)
        }
    }

    #[inline(always)]
    pub fn write_cb_slab_slot(&self, idx: usize, val: Value) {
        debug_assert!(idx < self.cb_slab_count.get());
        let p = unsafe { self.cb_slab_base.get().add(idx * self.cb_slab_stride.get()) };
        unsafe { *p.cast::<Value>() = val };
    }

    #[inline(always)]
    pub fn box_borrowed_slab_value(
        &self,
        val: Value,
        slot_idx: usize,
        wrote: &mut bool,
    ) -> IbexJsiValue {
        if val.is_undefined() {
            IbexJsiValue::UNDEFINED
        } else if val.is_null() {
            IbexJsiValue::NULL
        } else if let Some(b) = val.as_bool() {
            IbexJsiValue::from_bool(b)
        } else if let Some(n) = val.as_f64() {
            IbexJsiValue::from_number(n)
        } else {
            let kind = if val.is_object() {
                IBEX_JSI_OBJECT
            } else if val.is_string() {
                IBEX_JSI_STRING
            } else if val.is_bigint() {
                IBEX_JSI_BIGINT
            } else if val.is_symbol() {
                IBEX_JSI_SYMBOL
            } else {
                return IbexJsiValue::UNDEFINED;
            };
            self.write_cb_slab_slot(slot_idx, val);
            *wrote = true;
            IbexJsiValue::from_handle(kind | IBEX_JSI_BORROWED_FLAG, slot_idx as u64)
        }
    }

    #[inline]
    pub fn read_handle(&self, handle: IbexJsiHandle) -> Option<Value> {
        if (handle & SLAB_HANDLE_BIT) != 0 {
            let slab_id = (handle >> 32) & 0x7FFF_FFFF;
            let idx = (handle & 0xFFFF_FFFF) as usize;
            let slabs = &self.vm_ref().roots.ext_root_slabs;
            let &(_, base, count, stride) = slabs
                .get((slab_id as usize).wrapping_sub(1))
                .filter(|&&(id, _, _, _)| id == slab_id)
                .or_else(|| slabs.iter().find(|&&(id, _, _, _)| id == slab_id))?;
            if idx < count {
                return Some(unsafe { *(base.cast::<u8>().add(idx * stride).cast::<Value>()) });
            }
            return None;
        }
        let (idx, gen31) = unpack_root_parts(handle)?;
        let slot = self.vm_ref().roots.host_roots.get(idx as usize)?;
        if slot.live && (slot.generation & HANDLE_GEN_MASK) == gen31 {
            Some(slot.value)
        } else {
            None
        }
    }

    #[inline]
    pub fn release_handle_immediate(&self, handle: IbexJsiHandle) {
        unpin_handle_in_vm(self.vm_mut(), handle);
    }

    #[inline]
    pub fn box_this_value(&self, val: Value) -> IbexJsiValue {
        if val == Value::from_object(self.vm_ref().roots.intrinsics.global_obj) {
            IbexJsiValue::from_handle(IBEX_JSI_GLOBAL, 0)
        } else {
            self.box_value(val)
        }
    }

    pub fn box_value(&self, val: Value) -> IbexJsiValue {
        if val.is_undefined() {
            IbexJsiValue::UNDEFINED
        } else if val.is_null() {
            IbexJsiValue::NULL
        } else if let Some(b) = val.as_bool() {
            IbexJsiValue::from_bool(b)
        } else if let Some(n) = val.as_f64() {
            IbexJsiValue::from_number(n)
        } else if val.is_symbol() {
            IbexJsiValue::from_handle(IBEX_JSI_SYMBOL, self.pin_value(val))
        } else if val.is_bigint() {
            IbexJsiValue::from_handle(IBEX_JSI_BIGINT, self.pin_value(val))
        } else if val.is_string() {
            IbexJsiValue::from_handle(IBEX_JSI_STRING, self.pin_value(val))
        } else if val.is_object() {
            IbexJsiValue::from_handle(IBEX_JSI_OBJECT, self.pin_value(val))
        } else {
            IbexJsiValue::UNDEFINED
        }
    }

    pub fn unbox_value(&self, val: IbexJsiValue) -> Value {
        match val.kind {
            IBEX_JSI_UNDEFINED => Value::UNDEFINED,
            IBEX_JSI_NULL => Value::NULL,
            IBEX_JSI_BOOL => Value::from_bool(unsafe { val.data.boolean }),
            IBEX_JSI_NUMBER => Value::from_f64(unsafe { val.data.number }),
            IBEX_JSI_SYMBOL | IBEX_JSI_BIGINT | IBEX_JSI_STRING | IBEX_JSI_OBJECT => {
                let h = unsafe { val.data.handle };
                self.read_handle(h).unwrap_or(Value::UNDEFINED)
            }
            IBEX_JSI_GLOBAL => Value::from_object(self.vm_ref().roots.intrinsics.global_obj),
            IBEX_JSI_RAW_VALUE => Value(unsafe { val.data.handle }),
            _ => Value::UNDEFINED,
        }
    }
}

/// Registered in `vm.host_native_state` so `ExternalNativeFn` and `Proxy` traps
/// can locate the owning `IbexJsiRuntime` pointer safely.
pub struct RuntimeBackref(pub *const IbexJsiRuntime);

impl RuntimeBackref {
    pub fn from_vm(vm: &Vm) -> Option<&'static IbexJsiRuntime> {
        let backref = vm.host_native_state.as_deref()?.downcast_ref::<Self>()?;
        if backref.0.is_null() {
            None
        } else {
            Some(unsafe { &*backref.0 })
        }
    }
}

pub fn detach_runtime_backref(vm: &mut Vm) {
    vm.host_ext.fast_ctx = ptr::null_mut();
    vm.host_ext.native_proxy_hooks = None;
    vm.host_native_state = None;
}

/// Tear down in strict order: close sink, detach VM backrefs, drop VM (dropping CapTable
/// NativeStates), then drop remaining Rust-held C++ guards (`host_fn_buckets`, `host_obj_slots`,
/// `fallback_native_states`, `native_buffers_by_ext`, `native_buffers_empty`).
///
/// @ref LLP 0038#3-threading-and-re-entrancy -- ordered runtime teardown and handle sink closure
pub fn destroy_runtime(mut boxed: Box<IbexJsiRuntime>) {
    for cancel in boxed.active_prewarm_cancels.get_mut().drain(..) {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    boxed.sink.close();
    boxed.active_vm.set(ptr::null_mut());
    boxed.cb_slab_base.set(ptr::null_mut());
    boxed.cb_slab_count.set(0);
    boxed.fast_native_states_ptr.set(ptr::null());
    boxed.fast_native_states_len.set(0);
    boxed.fallback_native_state_count.set(0);
    boxed.vm.get_mut().clear_ext_root_slabs();
    // Detach host_native_state before dropping VM so no callbacks can touch backref.
    detach_runtime_backref(boxed.vm.get_mut());
    drop(boxed);
}
