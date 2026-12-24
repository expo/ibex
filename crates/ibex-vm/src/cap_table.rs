//! Host-owned generational `CapTable` outside the GC heap and frozen unforgeable `HostCap`
//! callable cells with synchronous revocation and GC-driven slot reclamation.
//!
//! @ref LLP 0006.005#3-unforgeable-attenuated-revocable-hostcap--generational-captable — generational CapTable & HostCap

use crate::abi::CapFastEntry;
use crate::builtins::BuiltinId;
pub use crate::cap_table_core::{CapMeta, CapSlot, CapTableCore, DEFAULT_MAX_CAPS, RevocationEpoch};
use crate::fast_host::make_cap_fast_entry;
use crate::object::alloc_native_fn;
use crate::vm::{Vm, VmError};
use core::ffi::c_void;
use std::rc::Rc;
use ibex_heap::{CellHeader, CellKind, FLAG_FROZEN, FLAG_IMMUTABLE_PROTO, NativeFnCell};
use ibex_value::{HostCap, Value};

/// Rust capability invocation callback invoked when guest JS calls a minted `HostCap`.
pub type CapCallback = Box<dyn FnMut(&mut Vm, CapSlot, &[Value]) -> Result<Value, Value>>;

/// Rust capability invocation callback that also receives the JS `this` receiver (for prototype methods).
pub type MethodCapCallback =
    Box<dyn FnMut(&mut Vm, CapSlot, Value, &[Value]) -> Result<Value, Value>>;

/// Re-entrant capability callback. It is `Fn` behind an `Rc`, so guest JS that the callback
/// calls into may invoke the same capability again while the outer call is still running
/// (a DOM method dispatching a listener that calls that method). Keep mutable host state
/// behind `Cell`/`RefCell` and do not hold a borrow across a call back into the VM.
pub type ReentrantCapCallback = Rc<dyn Fn(&mut Vm, CapSlot, &[Value]) -> Result<Value, Value>>;

/// Receiver-aware form of [`ReentrantCapCallback`].
pub type ReentrantMethodCapCallback =
    Rc<dyn Fn(&mut Vm, CapSlot, Value, &[Value]) -> Result<Value, Value>>;

pub(crate) enum CapHandler {
    Fn(CapCallback),
    Method(MethodCapCallback),
    Data(Box<dyn std::any::Any>),
    SharedFn(ReentrantCapCallback),
    SharedMethod(ReentrantMethodCapCallback),
}

/// Outcome of authorizing one `HostCap` invocation.
pub(crate) enum CapInvoke {
    /// Stale generation, revoked, or swept: the capability no longer exists.
    Revoked,
    /// Live, but its exclusive `FnMut` callback is already running further up the stack.
    Busy,
    /// `restore` is true for an exclusive callback that was moved out of the table.
    Ready { handle: CapSlot, handler: CapHandler, restore: bool },
}

struct CapTableInner {
    core: CapTableCore,
    callbacks: Vec<Option<CapHandler>>,
    fast_entries: Vec<CapFastEntry>,
    gc_floor: usize,
    last_major_live: usize,
    gc_threshold: usize,
    young_slots: Vec<(u32, u16)>,
    young_flags: Vec<u8>,
    host_data_atom: core::cell::Cell<u32>,
    host_data_shape: core::cell::Cell<u32>,
    host_data_shape_gen: core::cell::Cell<u64>,
    host_data_slot: core::cell::Cell<u32>,
}

/// Shared handle to a [`CapTable`]'s inner storage so turn-scoped guards (`Vm::with_fast_host_ctx`)
/// always revoke slots on the originating table even if `Vm` is swapped or moved during `run`.
///
/// @ref LLP 0007.002#21-move-safety-fix-for-with_fast_host_ctx — move-safe CapTable revocation handle
#[derive(Clone)]
pub(crate) struct CapTableHandle(std::rc::Rc<core::cell::UnsafeCell<CapTableInner>>);

impl CapTableHandle {
    #[inline(always)]
    unsafe fn as_ref(&self) -> &CapTableInner {
        unsafe { &*self.0.get() }
    }

    #[inline(always)]
    #[allow(clippy::mut_from_ref)]
    unsafe fn as_mut(&self) -> &mut CapTableInner {
        unsafe { &mut *self.0.get() }
    }

    /// Synchronously revoke `handle` directly on the originating `CapTableInner`, zeroing
    /// `fast_entries[idx]` in place (invalidating C/AOT fast dispatch even on a moved `Vm`).
    ///
    /// # Safety
    /// Caller must ensure no `&CapTableInner` or `&mut CapTableInner` reference is live on the
    /// current call stack (upheld by `RevokeGuard::drop` after `run(vm)` exits/unwinds).
    pub(crate) unsafe fn revoke_scoped(&self, handle: CapSlot) {
        let inner = unsafe { self.as_mut() };
        if inner.core.revoke(handle) {
            let idx = handle.slot as usize;
            inner.callbacks[idx] = None;
            inner.fast_entries[idx] = CapFastEntry::EMPTY;
        }
    }
}

/// Host-owned generational capability table living strictly outside the GC heap.
///
/// Delegates all slot, generation, epoch, revocation, and GC mark-sweep transitions to the
/// Verus-verified [`CapTableCore`] state machine while storing `Option<CapHandler>` callbacks
/// in lockstep by slot index.
pub struct CapTable {
    inner: CapTableHandle,
}

impl Default for CapTable {
    fn default() -> Self {
        Self::new()
    }
}

impl CapTable {
    pub fn new() -> Self {
        Self {
            inner: CapTableHandle(std::rc::Rc::new(core::cell::UnsafeCell::new(
                CapTableInner {
                    core: CapTableCore::new(),
                    callbacks: Vec::new(),
                    fast_entries: Vec::new(),
                    gc_floor: DEFAULT_MAX_CAPS,
                    last_major_live: 0,
                    gc_threshold: DEFAULT_MAX_CAPS,
                    young_slots: Vec::new(),
                    young_flags: Vec::new(),
                    host_data_atom: core::cell::Cell::new(u32::MAX),
                    host_data_shape: core::cell::Cell::new(0),
                    host_data_shape_gen: core::cell::Cell::new(0),
                    host_data_slot: core::cell::Cell::new(0),
                },
            ))),
        }
    }

    #[inline(always)]
    pub(crate) fn clone_handle(&self) -> CapTableHandle {
        self.inner.clone()
    }

    #[inline(always)]
    fn inner(&self) -> &CapTableInner {
        unsafe { self.inner.as_ref() }
    }

    #[inline(always)]
    fn inner_mut(&mut self) -> &mut CapTableInner {
        unsafe { self.inner.as_mut() }
    }

    #[inline(always)]
    pub fn fast_raw_parts(&self) -> (*const CapFastEntry, u32) {
        let inner = self.inner();
        (inner.fast_entries.as_ptr(), inner.fast_entries.len() as u32)
    }

    #[inline]
    pub fn max_caps(&self) -> usize {
        self.inner().core.max_caps()
    }

    #[inline]
    pub fn set_max_caps(&mut self, max_caps: usize) {
        self.inner_mut().core.set_max_caps(max_caps);
    }

    /// Set the minimum geometric GC sweep threshold for `CapTable` (default `DEFAULT_MAX_CAPS`).
    /// Larger embedders (such as React Native with `max_caps = 1_048_576`) can raise this floor
    /// to avoid frequent stop-the-world major GCs on tenured native state churn while young
    /// capabilities are still swept on every minor GC.
    #[inline]
    pub fn set_gc_floor(&mut self, floor: usize) {
        let inner = self.inner_mut();
        let clamped = floor.max(DEFAULT_MAX_CAPS);
        inner.gc_floor = clamped;
        inner.gc_threshold = inner.last_major_live.saturating_mul(2).max(clamped);
    }

    /// Returns `true` when `CapTable` is at its hard cap or when tenured live slots reach
    /// the geometric major-GC sweep threshold.
    ///
    /// At the hard cap (`live >= max_caps`), minting always runs a major GC before returning
    /// `OutOfMemory` so unreachable slots never cause spurious failures (accepting the collection
    /// cost when a host stays right at its configured cap). Comparing only tenured slots against
    /// `gc_threshold` prevents young nursery capabilities from preempting cheap minor-GC sweeps
    /// when tenured slots sit below `gc_threshold`.
    ///
    /// @ref LLP 0013#5 -- collect unreachable CapTable slots before failing at max_caps
    #[inline]
    pub(crate) fn needs_gc_before_mint(&self) -> bool {
        let inner = self.inner();
        let live = inner.core.live_count();
        let tenured = live.saturating_sub(inner.young_slots.len());
        live >= inner.core.max_caps() || tenured >= inner.gc_threshold
    }

    /// Returns `true` when enough nursery-allocated capabilities have accumulated to justify
    /// a cheap minor-GC sweep, or when at the hard `max_caps` ceiling with young slots present.
    ///
    /// Deliberately does NOT fire on small `young_slots` counts just because `live >= gc_threshold`,
    /// which would otherwise thrash minor GC on every mint when tenured caps sit near `gc_threshold`.
    #[inline]
    pub(crate) fn needs_minor_gc_before_mint(&self) -> bool {
        let inner = self.inner();
        inner.young_slots.len() >= DEFAULT_MAX_CAPS
            || (!inner.young_slots.is_empty() && inner.core.live_count() >= inner.core.max_caps())
    }

    /// Map a 32-bit generation to a non-zero 16-bit tag (`1..=65535`) stored in `NativeFnCell.header.aux`.
    /// Tag `0` is reserved for legacy `make_host_cap_fn` wrappers.
    #[inline]
    pub const fn gen_tag(generation: u32) -> u16 {
        CapTableCore::gen_tag(generation)
    }

    #[inline]
    pub fn epoch(&self) -> RevocationEpoch {
        self.inner().core.epoch()
    }

    /// Number of GC-live `HostCap` slots currently allocated in this table (including revoked
    /// slots whose JS wrapper has not yet been collected).
    #[inline]
    pub fn live_count(&self) -> usize {
        self.inner().core.live_count()
    }

    /// Number of currently callable (live and unrevoked in the current epoch) capabilities.
    pub fn active_count(&self) -> usize {
        self.inner().core.active_count()
    }

    /// Mint a new generational capability slot holding `callback`, enforcing `max_caps`.
    pub fn try_mint(&mut self, callback: CapCallback) -> Option<(CapSlot, u16)> {
        self.try_mint_handler(CapHandler::Fn(callback))
    }

    /// Mint a generational capability slot backed by BOTH a C-ABI fast leaf entry and an ES2024 fallback callback.
    pub(crate) fn try_mint_with_fast(
        &mut self,
        callback: CapCallback,
        fn_ptr: *const c_void,
        ctx: *mut c_void,
        kind_arity: u32,
    ) -> Option<(CapSlot, u16)> {
        let (handle, tag, is_new) = self.inner_mut().core.try_alloc_slot()?;
        self.install_handler(
            handle.slot as usize,
            is_new,
            CapHandler::Fn(callback),
            make_cap_fast_entry(fn_ptr, ctx, kind_arity, tag),
        );
        Some((handle, tag))
    }

    /// Mint a new generational capability slot holding a receiver-aware `MethodCapCallback`,
    /// enforcing `max_caps`.
    pub fn try_mint_method(&mut self, callback: MethodCapCallback) -> Option<(CapSlot, u16)> {
        self.try_mint_handler(CapHandler::Method(callback))
    }

    fn try_mint_handler(&mut self, handler: CapHandler) -> Option<(CapSlot, u16)> {
        let (handle, tag, is_new) = self.inner_mut().core.try_alloc_slot()?;
        self.install_handler(handle.slot as usize, is_new, handler, CapFastEntry::EMPTY);
        Some((handle, tag))
    }

    /// Mint a new generational capability slot holding `callback`.
    pub fn mint(&mut self, callback: CapCallback) -> (CapSlot, u16) {
        let (handle, tag, is_new) = self.inner_mut().core.alloc_slot_unchecked();
        self.install_handler(
            handle.slot as usize,
            is_new,
            CapHandler::Fn(callback),
            CapFastEntry::EMPTY,
        );
        (handle, tag)
    }

    /// Mint a new generational capability slot holding a receiver-aware `MethodCapCallback`.
    pub fn mint_method(&mut self, callback: MethodCapCallback) -> (CapSlot, u16) {
        let (handle, tag, is_new) = self.inner_mut().core.alloc_slot_unchecked();
        self.install_handler(
            handle.slot as usize,
            is_new,
            CapHandler::Method(callback),
            CapFastEntry::EMPTY,
        );
        (handle, tag)
    }

    fn install_handler(&mut self, idx: usize, is_new: bool, handler: CapHandler, fast: CapFastEntry) {
        let inner = self.inner_mut();
        if is_new {
            inner.callbacks.push(Some(handler));
            inner.fast_entries.push(fast);
            inner.young_flags.push(0);
        } else {
            inner.callbacks[idx] = Some(handler);
            inner.fast_entries[idx] = fast;
        }
    }

    /// Synchronously revoke a single capability handle, immediately dropping its Rust callback
    /// and clearing its fast-leaf entry.
    pub fn revoke(&mut self, handle: CapSlot) -> bool {
        let inner = self.inner_mut();
        if !inner.core.revoke(handle) {
            return false;
        }
        let idx = handle.slot as usize;
        inner.callbacks[idx] = None;
        inner.fast_entries[idx] = CapFastEntry::EMPTY;
        true
    }

    /// Synchronously revoke all capabilities minted in previous epochs and bump [`RevocationEpoch`].
    pub fn revoke_all(&mut self) -> RevocationEpoch {
        let inner = self.inner_mut();
        let ep = inner.core.revoke_all();
        for cb in &mut inner.callbacks {
            *cb = None;
        }
        inner.fast_entries.fill(CapFastEntry::EMPTY);
        ep
    }

    /// Returns `true` iff `handle` is live, unrevoked, and belongs to the current epoch.
    #[inline]
    pub fn is_valid(&self, handle: CapSlot) -> bool {
        self.inner().core.is_valid(handle)
    }

    /// Authorize an invocation and hand out its callback. An exclusive `FnMut` callback is
    /// moved out for the duration of the call, because a second `&mut` to it would be unsound;
    /// a shared `Fn` callback is cloned and stays in the table, so it can be re-entered.
    ///
    /// @ref LLP 0006.005#3-unforgeable-attenuated-revocable-hostcap--generational-captable — callback exclusivity and re-entry
    pub(crate) fn begin_invoke(&mut self, slot: u32, gen_tag: u16) -> CapInvoke {
        let inner = self.inner_mut();
        let Some(handle) = inner.core.authorize_invoke(slot, gen_tag) else {
            return CapInvoke::Revoked;
        };
        let Some(entry) = inner.callbacks.get_mut(slot as usize) else {
            return CapInvoke::Revoked;
        };
        let (handler, restore) = match entry {
            Some(CapHandler::Data(_)) => return CapInvoke::Revoked,
            Some(CapHandler::SharedFn(f)) => (CapHandler::SharedFn(Rc::clone(f)), false),
            Some(CapHandler::SharedMethod(m)) => (CapHandler::SharedMethod(Rc::clone(m)), false),
            _ => match entry.take() {
                Some(exclusive) => (exclusive, true),
                None => return CapInvoke::Busy,
            },
        };
        CapInvoke::Ready { handle, handler, restore }
    }

    pub(crate) fn restore_callback(&mut self, handle: CapSlot, cb: CapHandler) {
        let inner = self.inner_mut();
        if inner.core.is_valid(handle)
            && let Some(slot) = inner.callbacks.get_mut(handle.slot as usize)
        {
            *slot = Some(cb);
        }
    }

    pub(crate) fn begin_gc_mark(&mut self) {
        self.inner_mut().core.begin_gc_mark();
    }

    #[inline]
    pub(crate) fn mark_live(&mut self, slot: u32, gen_tag: u16) {
        self.inner_mut().core.mark_live(slot, gen_tag);
    }

    /// Track a newly minted nursery-resident `HostCap` so minor GC can reclaim it if it dies
    /// in the nursery without waiting for a stop-the-world major GC.
    #[inline]
    pub(crate) fn mark_young(&mut self, slot: u32, gen_tag: u16) {
        let inner = self.inner_mut();
        let idx = slot as usize;
        if idx < inner.young_flags.len() {
            inner.young_flags[idx] = 1;
            inner.young_slots.push((slot, gen_tag));
        }
    }

    /// Record that a young `HostCap` survived minor GC and was promoted to old space.
    #[inline]
    pub(crate) fn mark_promoted_young(&mut self, slot: u32) {
        let inner = self.inner_mut();
        if let Some(flag) = inner.young_flags.get_mut(slot as usize)
            && *flag == 1
        {
            *flag = 2;
        }
    }

    /// Reclaim all young `HostCap` entries whose nursery `NativeFnCell` was not promoted.
    pub(crate) fn sweep_unpromoted_young(&mut self) -> usize {
        let inner = self.inner_mut();
        if inner.young_slots.is_empty() {
            return 0;
        }
        let mut reclaimed = 0usize;
        for (slot, gen_tag) in inner.young_slots.drain(..) {
            let idx = slot as usize;
            if idx >= inner.young_flags.len() {
                continue;
            }
            let flag = inner.young_flags[idx];
            inner.young_flags[idx] = 0;
            if flag == 1 && inner.core.reclaim_slot(slot, gen_tag) {
                inner.callbacks[idx] = None;
                inner.fast_entries[idx] = CapFastEntry::EMPTY;
                reclaimed += 1;
            }
        }
        reclaimed
    }

    /// Reclaim every `CapEntry` whose JS `HostCap` cell was unreachable during major GC.
    /// Permanently retires slots once `generation == 65_535` so 16-bit `gen_tag` never wraps.
    pub(crate) fn sweep_unmarked(&mut self) -> usize {
        let inner = self.inner_mut();
        inner.young_slots.clear();
        inner.young_flags.fill(0);
        let callbacks = &mut inner.callbacks;
        let fast_entries = &mut inner.fast_entries;
        let reclaimed = inner.core.sweep_unmarked_with(|idx| {
            callbacks[idx] = None;
            fast_entries[idx] = CapFastEntry::EMPTY;
        });
        inner.last_major_live = inner.core.live_count();
        inner.gc_threshold = inner
            .last_major_live
            .saturating_mul(2)
            .max(inner.gc_floor);
        reclaimed
    }

    /// Clear all active entries on `RealmTemplate` reset while monotonically bumping `epoch`
    /// and advancing previously active slot generations so stale `CapSlot` handles from prior
    /// turns can never alias newly minted dynamic slots.
    pub fn clear(&mut self) {
        let inner = self.inner_mut();
        inner.core.clear();
        for cb in &mut inner.callbacks {
            *cb = None;
        }
        inner.fast_entries.fill(CapFastEntry::EMPTY);
        inner.young_slots.clear();
        inner.young_flags.fill(0);
        inner.last_major_live = 0;
        inner.gc_threshold = inner.gc_floor;
        inner.host_data_atom.set(u32::MAX);
        inner.host_data_shape.set(0);
        inner.host_data_shape_gen.set(0);
        inner.host_data_slot.set(0);
    }

    /// Rebind a known prelude `CapSlot` at its exact `(slot, generation)` after a
    /// `RealmTemplate` reset so frozen `NativeFnCell` handles in the restored heap
    /// dispatch to `callback` with zero heap mutation.
    pub(crate) fn bind_prelude_slot(
        &mut self,
        handle: CapSlot,
        callback: CapCallback,
    ) -> Result<(), VmError> {
        let inner = self.inner_mut();
        let new_len = match inner.core.bind_prelude_meta(handle) {
            Ok(len) => len,
            Err("oom") => return Err(VmError::OutOfMemory),
            Err("bad_gen") => {
                return Err(VmError::Verify(format!(
                    "invalid prelude CapSlot generation {}",
                    handle.generation
                )));
            }
            Err("slot_oob") => {
                return Err(VmError::Verify(format!(
                    "prelude CapSlot {} exceeds max_caps {}",
                    handle.slot,
                    inner.core.max_caps()
                )));
            }
            Err(_) => {
                return Err(VmError::Verify(format!(
                    "duplicate prelude CapSlot binding for slot {}",
                    handle.slot
                )));
            }
        };
        if inner.callbacks.len() < new_len {
            inner.callbacks.resize_with(new_len, || None);
            inner.fast_entries.resize(new_len, CapFastEntry::EMPTY);
            inner.young_flags.resize(new_len, 0);
        }
        inner.callbacks[handle.slot as usize] = Some(CapHandler::Fn(callback));
        inner.fast_entries[handle.slot as usize] = CapFastEntry::EMPTY;
        Ok(())
    }
}

impl Vm {
    /// Mint an unforgeable, frozen (`FLAG_FROZEN | FLAG_IMMUTABLE_PROTO`) JS `HostCap` callable
    /// backed by the host-owned generational [`CapTable`].
    ///
    /// @ref LLP 0006.005#3-unforgeable-attenuated-revocable-hostcap--generational-captable — Vm::mint_host_cap
    /// @ref LLP 0013#5-concrete-ibex3-gaps-closed-under-this-rfc — CapTable max_caps enforcement
    pub fn mint_host_cap(
        &mut self,
        name: &str,
        callback: CapCallback,
    ) -> Result<(Value, CapSlot), VmError> {
        self.mint_host_cap_handler(name, CapHandler::Fn(callback))
    }

    /// Mint an unforgeable, frozen JS `HostCap` method callable that also receives `this_val`.
    pub fn mint_host_method_cap(
        &mut self,
        name: &str,
        callback: MethodCapCallback,
    ) -> Result<(Value, CapSlot), VmError> {
        self.mint_host_cap_handler(name, CapHandler::Method(callback))
    }

    /// Mint a `HostCap` whose callback may be re-entered: JS it calls into can invoke the same
    /// capability again. [`Vm::mint_host_cap`] instead fails the inner call with a `TypeError`.
    pub fn mint_reentrant_host_cap(
        &mut self,
        name: &str,
        callback: ReentrantCapCallback,
    ) -> Result<(Value, CapSlot), VmError> {
        self.mint_host_cap_handler(name, CapHandler::SharedFn(callback))
    }

    /// Receiver-aware form of [`Vm::mint_reentrant_host_cap`].
    pub fn mint_reentrant_host_method_cap(
        &mut self,
        name: &str,
        callback: ReentrantMethodCapCallback,
    ) -> Result<(Value, CapSlot), VmError> {
        self.mint_host_cap_handler(name, CapHandler::SharedMethod(callback))
    }

    /// Ensure at least one `CapTable` slot is free before minting, collecting at a rooted
    /// safepoint when at `max_caps` or the geometric sweep threshold.
    ///
    /// Uses `collect_for_aux()` rather than `collect_major()` so host callbacks invoked while JS
    /// frames or microtask drains are active can still reclaim dead capabilities.
    ///
    /// @ref LLP 0013#5 -- collect unreachable CapTable slots before failing at max_caps
    pub(crate) fn reserve_cap_slot(&mut self) -> Result<(), VmError> {
        if self.roots.cap_table.needs_minor_gc_before_mint() {
            self.collect_minor_for_aux().map_err(|_| VmError::OutOfMemory)?;
        }
        if self.roots.cap_table.needs_gc_before_mint() {
            self.collect_for_aux().map_err(|_| VmError::OutOfMemory)?;
        }
        if self.roots.cap_table.live_count() >= self.roots.cap_table.max_caps() {
            return Err(VmError::OutOfMemory);
        }
        Ok(())
    }

    fn mint_host_cap_handler(
        &mut self,
        name: &str,
        handler: CapHandler,
    ) -> Result<(Value, CapSlot), VmError> {
        self.reserve_cap_slot()?;
        // Allocate the JS cell first so OOM never leaks a CapTable slot.
        let ptr = alloc_native_fn(self, BuiltinId::InvokeHostCap as u32, name, 0)
            .map_err(|_| VmError::OutOfMemory)?;
        let (handle, gen_tag) = self
            .roots
            .cap_table
            .try_mint_handler(handler)
            .ok_or(VmError::OutOfMemory)?;
        unsafe {
            let nf = self.heap.ptr_to_raw(ptr) as *mut NativeFnCell;
            (*nf).header = CellHeader::new(
                CellKind::NativeFn,
                FLAG_FROZEN | FLAG_IMMUTABLE_PROTO,
                gen_tag,
                BuiltinId::InvokeHostCap as u32,
            );
            (*nf).bound_cap = handle.slot;
        }
        if self.heap.is_nursery(ptr) {
            self.roots.cap_table.mark_young(handle.slot, gen_tag);
        }
        self.sync_cap_fast_state();
        Ok((Value::from_object(ptr), handle))
    }

    /// Mint an unforgeable, frozen JS `HostCap` constructor with a frozen `.prototype` property.
    pub fn mint_host_ctor_cap(
        &mut self,
        name: &str,
        proto: Value,
        callback: CapCallback,
    ) -> Result<(Value, CapSlot), VmError> {
        let r_proto = self.push_root(proto);
        if let Err(e) = self.reserve_cap_slot() {
            self.pop_roots(r_proto);
            return Err(e);
        }
        let ptr = match alloc_native_fn(self, BuiltinId::InvokeHostCap as u32, name, 0) {
            Ok(p) => p,
            Err(_) => {
                self.pop_roots(r_proto);
                return Err(VmError::OutOfMemory);
            }
        };
        let r_fn = self.push_root(Value::from_object(ptr));
        let a_proto = self.wk.prototype;
        if crate::object::put_own_prop_unchecked(
            self,
            self.root_at(r_fn).as_ptr().unwrap(),
            a_proto,
            self.root_at(r_proto),
        )
        .is_err()
        {
            self.pop_roots(r_proto);
            return Err(VmError::OutOfMemory);
        }
        let fn_ptr = self.root_at(r_fn).as_ptr().unwrap();
        let aux_props = unsafe { (*(self.heap.ptr_to_raw(fn_ptr) as *const NativeFnCell)).props };
        if !aux_props.is_null() {
            crate::descriptor::freeze_object(self, aux_props);
        }
        let Some((handle, gen_tag)) = self.roots.cap_table.try_mint(callback) else {
            self.pop_roots(r_proto);
            return Err(VmError::OutOfMemory);
        };
        unsafe {
            let nf = self.heap.ptr_to_raw(fn_ptr) as *mut NativeFnCell;
            (*nf).header = CellHeader::new(
                CellKind::NativeFn,
                FLAG_FROZEN | FLAG_IMMUTABLE_PROTO,
                gen_tag,
                BuiltinId::InvokeHostCap as u32,
            );
            (*nf).bound_cap = handle.slot;
        }
        if self.heap.is_nursery(fn_ptr) {
            self.roots.cap_table.mark_young(handle.slot, gen_tag);
        }
        let out = self.root_at(r_fn);
        self.pop_roots(r_proto);
        self.sync_cap_fast_state();
        Ok((out, handle))
    }

    /// Synchronously revoke a single [`CapSlot`] capability.
    pub fn revoke_cap(&mut self, handle: CapSlot) -> bool {
        let ok = self.roots.cap_table.revoke(handle);
        self.sync_cap_fast_state();
        ok
    }

    /// Synchronously revoke all live capabilities in this VM and advance the revocation epoch.
    pub fn revoke_all_caps(&mut self) -> RevocationEpoch {
        let ep = self.roots.cap_table.revoke_all();
        self.sync_cap_fast_state();
        ep
    }

    /// Mirror `CapTable::fast_entries` raw pointer and length into `VmState`.
    #[inline(always)]
    pub(crate) fn sync_cap_fast_state(&mut self) {
        let (ptr, len) = self.roots.cap_table.fast_raw_parts();
        self.state.cap_fast_entries = ptr;
        self.state.num_cap_fast = len;
    }

    /// Check whether `handle` is still live and unrevoked.
    #[inline]
    pub fn is_cap_valid(&self, handle: CapSlot) -> bool {
        self.roots.cap_table.is_valid(handle)
    }

    /// Number of GC-live `HostCap` slots currently held by this VM's `CapTable`.
    #[inline]
    pub fn cap_live_count(&self) -> usize {
        self.roots.cap_table.live_count()
    }

    /// Configured maximum number of GC-live `HostCap` slots allowed in this VM.
    #[inline]
    pub fn max_caps(&self) -> usize {
        self.roots.cap_table.max_caps()
    }

    /// Set the maximum number of GC-live `HostCap` slots allowed in this VM.
    #[inline]
    pub fn set_max_caps(&mut self, max_caps: usize) {
        self.roots.cap_table.set_max_caps(max_caps);
    }

    /// Set the minimum geometric major-GC sweep floor for `CapTable` slots.
    #[inline]
    pub fn set_cap_gc_floor(&mut self, floor: usize) {
        self.roots.cap_table.set_gc_floor(floor);
    }

    /// Construct a frozen guest `TypeError` carrying non-writable, non-configurable own properties
    /// `code = "CAP_DENIED"`, `reason`, and `cap` (`LLP 0013 §3.6`).
    ///
    /// @ref LLP 0013.000#21-cratesibex-vm-gate-1-approval-hook-frozen-cap_denied--pooled-prelude-ctor-caps — frozen CAP_DENIED JS error helper
    pub fn make_cap_denied_error(&mut self, reason: &str, cap: &str, message: &str) -> Value {
        let err = self.make_type_error(message);
        let Some(err_ptr) = err.as_ptr().filter(|_| err.is_object()) else {
            return err;
        };
        let mut scope = self.root_scope();
        let h_err = scope.root(err);
        for (key, val_str) in [("code", "CAP_DENIED"), ("reason", reason), ("cap", cap)] {
            if let Ok(sp) = scope.vm().alloc_str(val_str) {
                let h_val = scope.root(Value::from_string(sp));
                let atom = scope.vm().roots.atoms.intern(key);
                let p = scope.get_ptr(h_err);
                let v = scope.get(h_val);
                let _ = crate::object::put_own_prop_unchecked(scope.vm(), p, atom, v);
            }
        }
        let final_ptr = scope.get(h_err).as_ptr().unwrap_or(err_ptr);
        unsafe {
            let cell = scope.vm().heap.ptr_to_raw(final_ptr) as *mut ibex_heap::ObjectCell;
            (*cell).header.meta |= ibex_heap::FLAG_CAP_DENIED;
        }
        crate::descriptor::freeze_object(scope.vm(), final_ptr);
        scope.get(h_err)
    }

    /// Current [`RevocationEpoch`] of this VM's `CapTable`.
    #[inline]
    pub fn cap_revocation_epoch(&self) -> RevocationEpoch {
        self.roots.cap_table.epoch()
    }

    /// Dispatch an invocation of a `NativeFnCell` with `BuiltinId::InvokeHostCap`.
    pub(crate) fn invoke_host_cap(
        &mut self,
        slot: u32,
        gen_tag: u16,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, Value> {
        if gen_tag == 0 {
            // Legacy `make_host_cap_fn` path.
            let Some(mut handler) = self.host_cap_handler.take() else {
                return Err(self.make_type_error("HostCap invoked without registered host handler"));
            };
            let res = handler(self, HostCap(slot), args);
            self.host_cap_handler = Some(handler);
            return res;
        }
        let (handle, mut cb, restore) = match self.roots.cap_table.begin_invoke(slot, gen_tag) {
            CapInvoke::Ready { handle, handler, restore } => (handle, handler, restore),
            CapInvoke::Revoked => {
                return Err(self.make_type_error("Capability has been revoked"));
            }
            CapInvoke::Busy => {
                return Err(self.make_type_error(
                    "Capability re-entered while its callback is still running; \
                     mint it with a re-entrant callback to allow this",
                ));
            }
        };
        let res = match &mut cb {
            CapHandler::Fn(f) => f(self, handle, args),
            CapHandler::Method(m) => m(self, handle, this_val, args),
            CapHandler::Data(_) => unreachable!("data slots cannot be invoked"),
            CapHandler::SharedFn(f) => f(self, handle, args),
            CapHandler::SharedMethod(m) => m(self, handle, this_val, args),
        };
        if restore {
            self.roots.cap_table.restore_callback(handle, cb);
        }
        res
    }
}

pub(crate) const HOST_DATA: &str = "HostObjectData";

impl Vm {
    /// Attach typed Rust data to an ordinary JS wrapper and return its relocated
    /// value. `traced` is a GC edge from the wrapper (use an array for several
    /// values). Never store raw GC values in `data`. Rust Drop runs on minor or
    /// major collection, revocation or realm teardown and must not re-enter the VM.
    ///
    /// @ref LLP 0005.001#tier-2--heap-reclaimable-native-callback-captures — share the generational cap lifetime and snapshot exclusion.
    pub fn attach_host_data<T: 'static>(
        &mut self,
        wrapper: Value,
        data: T,
        traced: Value,
    ) -> Result<Value, VmError> {
        use crate::object::{alloc_array, array_push, put_own_prop_with_attrs};
        let atom = self.roots.atoms.intern_internal(HOST_DATA);
        if self.roots.atoms.is_oom() {
            return Err(VmError::OutOfMemory);
        }
        self.roots.cap_table.inner().host_data_atom.set(atom);
        let Some(ptr) = wrapper.as_ptr().filter(|_| wrapper.is_object()) else {
            return Err(VmError::Internal(
                "host data requires an ordinary object".into(),
            ));
        };
        let hdr = unsafe { *self.heap.ptr_to_raw(ptr).cast::<CellHeader>() };
        if hdr.kind() != Some(CellKind::Object) || self.shapes.lookup(hdr.extra, atom).is_some() {
            return Err(VmError::Internal(
                "expected an ordinary object without host data".into(),
            ));
        }
        let mut scope = self.root_scope();
        let obj = scope.root(wrapper);
        let edge = scope.root(traced);
        let pair = alloc_array(scope.vm(), 2, ibex_heap::ElementsKind::PackedValues)
            .map_err(|_| VmError::OutOfMemory)?;
        let pair = scope.root(Value::from_object(pair));
        let (cap, slot) = scope
            .vm()
            .mint_host_cap_handler("", CapHandler::Data(Box::new(data)))?;
        let arr = scope.get_ptr(pair);
        let res = array_push(scope.vm(), arr, cap)
            .and_then(|_| {
                let arr = scope.get_ptr(pair);
                let value = scope.get(edge);
                array_push(scope.vm(), arr, value)
            })
            .and_then(|_| {
                let ptr = scope.get_ptr(obj);
                let value = scope.get(pair);
                put_own_prop_with_attrs(scope.vm(), ptr, atom, value, 0)
            });
        if res.is_err() {
            scope.vm().revoke_cap(slot);
            return Err(VmError::OutOfMemory);
        }
        // The small prototype-shape cache holds strong roots. A wrapper
        // may already have served as a prototype before being branded.
        let ptr = scope.get_ptr(obj);
        scope.vm().roots.proto_root_shapes.retain(|&(p, _)| p != ptr);
        Ok(scope.get(obj))
    }

    /// Read an own host payload and the current relocated JS edge. Prototype
    /// inheritance, type mismatches and revoked bindings all return None.
    pub fn host_data<T: 'static>(&self, wrapper: Value) -> Option<(&T, Value)> {
        let ptr = wrapper.as_ptr().filter(|_| wrapper.is_object())?;
        let hdr = unsafe { *self.heap.ptr_to_raw(ptr).cast::<CellHeader>() };
        if hdr.kind() != Some(CellKind::Object) {
            return None;
        }
        let table = self.roots.cap_table.inner();
        let shape = hdr.extra;
        let shape_gen = self.shapes.shape_generation;
        let slot_idx = if shape != 0
            && table.host_data_shape.get() == shape
            && table.host_data_shape_gen.get() == shape_gen
        {
            table.host_data_slot.get()
        } else {
            let mut atom = table.host_data_atom.get();
            if atom == u32::MAX {
                atom = self.roots.atoms.lookup_internal(HOST_DATA)?;
                table.host_data_atom.set(atom);
            }
            let desc = self.shapes.lookup(shape, atom)?;
            table.host_data_shape.set(shape);
            table.host_data_shape_gen.set(shape_gen);
            table.host_data_slot.set(desc.slot);
            desc.slot
        };
        let pair = crate::object::read_own_slot(self, ptr, slot_idx);
        let arr = pair.as_ptr().filter(|_| pair.is_object())?;
        let hdr = unsafe { *self.heap.ptr_to_raw(arr).cast::<CellHeader>() };
        if hdr.kind() != Some(CellKind::Array) {
            return None;
        }
        let cap = crate::array::array_get(self, arr, 0);
        let ptr = cap.as_ptr().filter(|_| cap.is_object())?;
        let raw = self.heap.ptr_to_raw(ptr);
        let hdr = unsafe { *raw.cast::<CellHeader>() };
        if hdr.kind() != Some(CellKind::NativeFn) || hdr.extra != BuiltinId::InvokeHostCap as u32 {
            return None;
        }
        let slot = unsafe { (*raw.cast::<NativeFnCell>()).bound_cap };
        table.core.authorize_invoke(slot, hdr.aux())?;
        let CapHandler::Data(data) = table.callbacks.get(slot as usize)?.as_ref()? else {
            return None;
        };
        Some((data.downcast_ref()?, crate::array::array_get(self, arr, 1)))
    }
}

#[cfg(test)]
mod host_data_gc_tests {
    use super::*;
    use crate::VmConfig;
    use ibex_compile::{CompileOptions, compile_source};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DropCounter(Arc<AtomicUsize>, u32);
    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn attach_host_data_drops_unrooted_nursery_wrappers_on_minor_gc() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let op = vm.roots.intrinsics.object_proto;
        let live_obj = crate::object::alloc_object_with_proto(&mut vm, op, 1).unwrap();
        let live_v = vm
            .attach_host_data(
                Value::from_object(live_obj),
                DropCounter(drops.clone(), 77),
                Value::UNDEFINED,
            )
            .unwrap();
        let r_live = vm.push_root(live_v);
        for i in 0..32u32 {
            let dead_obj = crate::object::alloc_object_with_proto(&mut vm, op, 1).unwrap();
            vm.attach_host_data(
                Value::from_object(dead_obj),
                DropCounter(drops.clone(), i),
                Value::UNDEFINED,
            )
            .unwrap();
        }
        let before_major = vm.heap.major_gcs;
        vm.collect_minor().unwrap();
        assert_eq!(vm.heap.major_gcs, before_major);
        assert_eq!(
            drops.load(Ordering::Relaxed),
            32,
            "dead nursery host_data should Drop on minor GC"
        );
        let live_now = vm.root_at(r_live);
        assert_eq!(vm.host_data::<DropCounter>(live_now).map(|(d, _)| d.1), Some(77));
        vm.pop_roots(r_live);
    }

    #[test]
    fn host_data_survives_recycled_dictionary_shape_after_major_gc() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let run_js = |vm: &mut Vm, src: &str| {
            let ibc = compile_source(src, &CompileOptions::default()).unwrap();
            vm.run_module(ibc).unwrap();
        };
        let obj_shape = |vm: &Vm, v: Value| -> u32 {
            unsafe { (*vm.heap.ptr_to_raw(v.as_ptr().unwrap()).cast::<CellHeader>()).extra }
        };
        run_js(&mut vm, "globalThis.a = {t:1,x:2}; delete a.t;");
        let a = vm.get_global("a");
        let a = vm.attach_host_data(a, 1u32, Value::UNDEFINED).unwrap();
        assert_eq!(vm.host_data::<u32>(a).map(|(d, _)| *d), Some(1));
        let old_shape = obj_shape(&vm, a);
        assert!(vm.shapes.is_dict(old_shape));
        run_js(
            &mut vm,
            "globalThis.a = undefined; globalThis.later = {someOtherName: 1};",
        );
        vm.collect_major().unwrap();
        let mut reused = 0;
        for i in 0..40u32 {
            run_js(
                &mut vm,
                "globalThis.b = {t:1,x:2,y:3,z:4,w:5}; delete b.t; (globalThis.keep ??= []).push(b);",
            );
            let b = vm.get_global("b");
            let b = vm.attach_host_data(b, 100 + i, Value::UNDEFINED).unwrap();
            if obj_shape(&vm, b) == old_shape {
                reused += 1;
                assert_eq!(
                    vm.host_data::<u32>(b).map(|(d, _)| *d),
                    Some(100 + i),
                    "recycled dictionary shape {old_shape} lost host_data at i={i}"
                );
            }
        }
        assert!(reused >= 1, "expected recycled dictionary shape ID to be exercised");
    }
}
