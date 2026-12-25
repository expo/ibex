//! `jsi::NativeState` attachment, lookup, and C++ fast-table mirroring.
//!
//! Plain `CellKind::Object` receivers attach a `NativeStateBox` via `Vm::attach_host_data` and
//! mirror `(ptr, gen_tag)` into `IbexJsiRuntime::fast_native_states` so `hasNativeState` /
//! `getNativeState` can resolve non-dictionary shapes in C++ without crossing FFI. Non-plain
//! objects (`Function`, `Array`, `TypedArray`, `ArrayBuffer`, etc.) fall back to a `WeakRef`
//! table (`fallback_native_states`) tracked by `fallback_native_state_count`.

use crate::error::{IBEX_JSI_OK, IbexJsiError, set_js_error, set_native_error};
use crate::handles::{
    CppOwnerGuard, ExternalPressureRecord, FallbackNativeState, FastNativeStateEntry,
    IbexJsiHandle, IbexJsiRuntime, MAX_OBJECT_EXTERNAL_BYTES, SweepGuard,
};
use crate::host_bridge::{IbexJsiDestroyFn, find_host_fn_slot};
use crate::host_object::read_host_obj_slot_id;
use ibex_heap::{CellHeader, CellKind, NativeFnCell};
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::array::array_get;
use ibex_vm::builtins::BuiltinId;
use ibex_vm::object::read_own_slot;
use ibex_vm::proxy::is_proxy;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

/// Wrapped inside `Vm::attach_host_data` for plain `CellKind::Object` native states.
pub struct NativeStateBox {
    pub guard: RefCell<CppOwnerGuard>,
    pub cap_slot: Cell<u32>,
    pub cap_gen: Cell<u16>,
    pub external_bytes: Cell<usize>,
    pub plain_ext_bytes: Rc<Cell<usize>>,
    pub in_gc: Rc<Cell<bool>>,
    pub fast_table: Rc<UnsafeCell<Vec<FastNativeStateEntry>>>,
}

impl Drop for NativeStateBox {
    fn drop(&mut self) {
        let ext = self.external_bytes.replace(0);
        if ext > 0 {
            self.plain_ext_bytes
                .set(self.plain_ext_bytes.get().saturating_sub(ext));
        }
        let gen_tag = self.cap_gen.get();
        if gen_tag != 0 {
            let idx = self.cap_slot.get() as usize;
            let vec = unsafe { &mut *self.fast_table.get() };
            if let Some(entry) = vec.get_mut(idx)
                && entry.gen_tag == gen_tag
            {
                entry.ptr = ptr::null_mut();
                entry.gen_tag = 0;
            }
        }
        // Keep `in_gc` set while invoking the C++ destructor so any accidental re-entrant
        // `setExternalMemoryPressure` or `collectGarbage` during VM allocation-driven minor/major
        // GC returns before touching `&Vm` or starting a nested collection.
        let _gc_guard = SweepGuard::enter(&self.in_gc);
        let guard = std::mem::replace(
            &mut *self.guard.borrow_mut(),
            CppOwnerGuard::new(ptr::null_mut(), None),
        );
        drop(guard);
    }
}

fn cell_kind(vm: &Vm, val: Value) -> Option<CellKind> {
    let p = val.as_ptr().filter(|_| val.is_object())?;
    unsafe { (*vm.heap.ptr_to_raw(p).cast::<CellHeader>()).kind() }
}

fn extract_host_data_cap(vm: &Vm, val: Value) -> Option<(u32, u16)> {
    let ptr = val.as_ptr().filter(|_| val.is_object())?;
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return None;
    }
    let atom = vm.roots.atoms.lookup_internal("HostObjectData")?;
    let desc = vm.shapes.lookup(hdr.extra, atom)?;
    let pair = read_own_slot(vm, ptr, desc.slot);
    let arr = pair.as_ptr().filter(|_| pair.is_object())?;
    let arr_hdr = unsafe { *(vm.heap.ptr_to_raw(arr) as *const CellHeader) };
    if arr_hdr.kind() != Some(CellKind::Array) {
        return None;
    }
    let cap = array_get(vm, arr, 0);
    let fn_ptr = cap.as_ptr().filter(|_| cap.is_object())?;
    let fn_raw = vm.heap.ptr_to_raw(fn_ptr);
    let fn_hdr = unsafe { *(fn_raw as *const CellHeader) };
    if fn_hdr.kind() != Some(CellKind::NativeFn)
        || fn_hdr.extra != BuiltinId::InvokeHostCap as u32
        || fn_hdr.aux() == 0
    {
        return None;
    }
    let cap_slot = unsafe { (*(fn_raw as *const NativeFnCell)).bound_cap };
    Some((cap_slot, fn_hdr.aux()))
}

#[inline]
pub(crate) fn native_state_lookup_val(rt: &IbexJsiRuntime, val: Value) -> (bool, *mut c_void) {
    let vm = rt.vm_ref();
    if let Some((slot, _)) = vm.host_data::<NativeStateBox>(val) {
        return (true, slot.guard.borrow().ptr);
    }
    if cell_kind(vm, val) == Some(CellKind::Object) || is_proxy(vm, val) {
        return (false, ptr::null_mut());
    }
    if let Some(idx) = rt.find_fallback_native_state(val) {
        return (true, rt.fallback_native_states.borrow()[idx].guard.ptr);
    }
    (false, ptr::null_mut())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_native_state_has_raw(
    rt: *const IbexJsiRuntime,
    obj_raw: u64,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    native_state_lookup_val(rt, Value(obj_raw)).0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_native_state_get_raw(
    rt: *const IbexJsiRuntime,
    obj_raw: u64,
) -> *mut c_void {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    native_state_lookup_val(rt, Value(obj_raw)).1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_native_state_lookup_raw(
    rt: *const IbexJsiRuntime,
    obj_raw: u64,
    out_ptr: *mut *mut c_void,
    out_cache_shape: *mut u32,
    out_cache_slot: *mut u32,
) -> bool {
    if rt.is_null() {
        if !out_ptr.is_null() {
            unsafe { *out_ptr = ptr::null_mut() };
        }
        return false;
    }
    let rt = unsafe { &*rt };
    let val = Value(obj_raw);
    let (has, ptr) = native_state_lookup_val(rt, val);
    if !out_ptr.is_null() {
        unsafe { *out_ptr = ptr };
    }
    if !out_cache_shape.is_null()
        && !out_cache_slot.is_null()
        && let Some(obj_ptr) = val.as_ptr().filter(|_| val.is_object())
    {
        let vm = rt.vm_ref();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(obj_ptr) as *const CellHeader) };
        if hdr.kind() == Some(CellKind::Object) {
            let shape_id = hdr.extra;
            if shape_id != 0 && !vm.shapes.is_dict(shape_id) {
                let slot = vm
                    .roots
                    .atoms
                    .lookup_internal("HostObjectData")
                    .and_then(|atom| vm.shapes.lookup(shape_id, atom))
                    .map(|desc| desc.slot);
                match slot {
                    Some(s) if s <= 0xFFFE => unsafe {
                        *out_cache_shape = shape_id;
                        *out_cache_slot = s;
                    },
                    None => unsafe {
                        *out_cache_shape = shape_id;
                        *out_cache_slot = u32::MAX;
                    },
                    _ => {}
                }
            }
        }
    }
    has
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_has(
    rt: *const IbexJsiRuntime,
    obj: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(obj) else {
        return false;
    };
    native_state_lookup_val(rt, val).0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_get(
    rt: *const IbexJsiRuntime,
    obj: IbexJsiHandle,
) -> *mut c_void {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(obj) else {
        return ptr::null_mut();
    };
    native_state_lookup_val(rt, val).1
}

/// @ref LLP 0038#2-c-abi-ownership-rules -- caller retains `state_ptr` ownership on any error
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_native_state_set(
    rt: *mut IbexJsiRuntime,
    obj: IbexJsiHandle,
    state_ptr: *mut c_void,
    destroy_fn: Option<IbexJsiDestroyFn>,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() {
        return unsafe { set_native_error(err, "Invalid runtime") };
    }
    let rt = unsafe { &*rt };
    rt.drain_released_handles();
    let Some(val) = rt.read_handle(obj) else {
        return unsafe { set_native_error(err, "Invalid object handle") };
    };
    let (is_proxy_val, is_frozen_val, is_plain_obj) = {
        let vm = rt.vm_ref();
        let frozen = val
            .as_ptr()
            .filter(|_| val.is_object())
            .is_some_and(|ptr| {
                unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) }.is_frozen_cell()
            });
        (
            is_proxy(vm, val),
            frozen,
            cell_kind(vm, val) == Some(CellKind::Object),
        )
    };
    if is_proxy_val {
        let js_err = rt
            .vm_mut()
            .make_type_error("Cannot set native state on a Proxy or HostObject");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    if is_frozen_val {
        let js_err = rt
            .vm_mut()
            .make_type_error("Cannot set native state on a frozen object");
        return unsafe { set_js_error(rt, err, js_err) };
    }
    if is_plain_obj {
        // Swap the new guard and update the C++ mirror before dropping the old guard outside any
        // `&Vm` or `RefCell` borrow, so a re-entrant destructor calling `getNativeState` or
        // `setNativeState` sees the new state and cannot trigger UB or a borrow panic.
        let replaced_old = {
            let vm = rt.vm_ref();
            vm.host_data::<NativeStateBox>(val).map(|(slot, _)| {
                let old = std::mem::replace(
                    &mut *slot.guard.borrow_mut(),
                    CppOwnerGuard::new(state_ptr, destroy_fn),
                );
                let cap_gen = slot.cap_gen.get();
                if cap_gen != 0 {
                    rt.update_fast_native_state_ptr(slot.cap_slot.get(), cap_gen, state_ptr);
                }
                old
            })
        };
        if let Some(old) = replaced_old {
            drop(old);
            return IBEX_JSI_OK;
        }
        // Pass a disarmed guard into `attach_host_data` and arm it only after attachment
        // succeeds, so any error path leaves `state_ptr` owned by the caller (no double-free).
        let empty = NativeStateBox {
            guard: RefCell::new(CppOwnerGuard::new(ptr::null_mut(), None)),
            cap_slot: Cell::new(0),
            cap_gen: Cell::new(0),
            external_bytes: Cell::new(0),
            plain_ext_bytes: Rc::clone(&rt.live_plain_external_bytes),
            in_gc: Rc::clone(&rt.in_gc),
            fast_table: Rc::clone(&rt.fast_native_states),
        };
        let relocated = match rt.vm_mut().attach_host_data(val, empty, Value::UNDEFINED) {
            Ok(v) => v,
            Err(e) => return unsafe { set_native_error(err, &e.to_string()) },
        };
        let migrated = rt.take_external_pressure_record(relocated);
        let vm_after = rt.vm_ref();
        let cap_info = extract_host_data_cap(vm_after, relocated);
        if let Some((slot, _)) = vm_after.host_data::<NativeStateBox>(relocated) {
            *slot.guard.borrow_mut() = CppOwnerGuard::new(state_ptr, destroy_fn);
            if migrated > 0 {
                slot.external_bytes.set(migrated);
                rt.adjust_plain_external_bytes(0, migrated);
            }
            if let Some((cap_slot, cap_gen)) = cap_info {
                slot.cap_slot.set(cap_slot);
                slot.cap_gen.set(cap_gen);
                rt.set_fast_native_state_slot(cap_slot, cap_gen, state_ptr);
            }
            return IBEX_JSI_OK;
        }
        return unsafe { set_native_error(err, "Failed to install NativeState") };
    }
    // Non-plain objects (Function, Array, TypedArray, ArrayBuffer, etc.): track via WeakRef.
    if let Some(idx) = rt.find_fallback_native_state(val) {
        let old = {
            let mut list = rt.fallback_native_states.borrow_mut();
            std::mem::replace(
                &mut list[idx].guard,
                CppOwnerGuard::new(state_ptr, destroy_fn),
            )
        };
        drop(old);
        return IBEX_JSI_OK;
    }
    let Ok(weak_val) = rt.vm_mut().alloc_weak_ref(val) else {
        return unsafe {
            set_native_error(err, "Out of memory allocating WeakRef for NativeState")
        };
    };
    let weak_root = rt.pin_root_sync(weak_val);
    let migrated = rt
        .read_handle(obj)
        .map_or(0, |live| rt.take_external_pressure_record(live));
    let new_idx = {
        let mut list = rt.fallback_native_states.borrow_mut();
        let idx = list.len();
        list.push(FallbackNativeState {
            weak: weak_root,
            guard: CppOwnerGuard::new(state_ptr, destroy_fn),
            external_bytes: migrated,
        });
        rt.fallback_native_state_count.set(list.len());
        idx
    };
    if migrated > 0 {
        rt.adjust_weak_external_bytes(0, migrated);
    }
    let gc_gen = {
        let vm = rt.vm_ref();
        vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs)
    };
    if rt.fallback_native_index_gc.get() == gc_gen
        && let Some(live_ptr) = rt.read_handle(obj).and_then(|v| v.as_ptr())
    {
        rt.fallback_native_index
            .borrow_mut()
            .insert(live_ptr.raw(), new_idx);
    }
    rt.on_weak_resource_added();
    IBEX_JSI_OK
}

/// Overwrite the advisory external memory pressure associated with `obj` and trigger reclamation
/// when cumulative external bytes cross the runtime's geometric threshold.
///
/// @ref LLP 0038#4-gc-reclamation-and-finalization -- external memory pressure tracking
pub(crate) fn set_external_memory_pressure(
    rt: &IbexJsiRuntime,
    obj: IbexJsiHandle,
    amount: usize,
) {
    if rt.in_gc.get() {
        return;
    }
    rt.drain_released_handles();
    let Some(val) = rt.read_handle(obj) else {
        return;
    };
    let Some(ptr) = val.as_ptr().filter(|_| val.is_object()) else {
        return;
    };
    let amount = amount.min(MAX_OBJECT_EXTERNAL_BYTES);

    // 1. HostObject slot.
    if let Some(slot_id) = read_host_obj_slot_id(rt.vm_ref(), ptr) {
        let updated = {
            let slots = unsafe { &mut *rt.host_obj_slots.get() };
            slots.get_mut(slot_id).and_then(|s| s.as_mut()).map(|slot| {
                let old = slot.external_bytes;
                slot.external_bytes = amount;
                old
            })
        };
        if let Some(old) = updated {
            rt.adjust_weak_external_bytes(old, amount);
            if amount > old {
                rt.maybe_trigger_external_pressure_gc();
            }
            return;
        }
    }

    // 2. HostFunction slot.
    if let Some((b_idx, op_id)) = find_host_fn_slot(rt, val) {
        let updated = {
            let buckets = unsafe { &mut *rt.host_fn_buckets.get() };
            buckets[b_idx].slots[op_id as usize]
                .as_mut()
                .map(|slot| {
                    let old = slot.external_bytes;
                    slot.external_bytes = amount;
                    old
                })
        };
        if let Some(old) = updated {
            rt.adjust_weak_external_bytes(old, amount);
            if amount > old {
                rt.maybe_trigger_external_pressure_gc();
            }
            return;
        }
    }

    // 3. Plain object with attached `NativeStateBox` (tracked in CapTable).
    let plain_old = {
        let vm = rt.vm_ref();
        vm.host_data::<NativeStateBox>(val)
            .map(|(slot, _)| slot.external_bytes.replace(amount))
    };
    if let Some(old) = plain_old {
        rt.adjust_plain_external_bytes(old, amount);
        if amount > old {
            rt.maybe_trigger_external_pressure_gc();
        }
        return;
    }

    // 4. Non-plain object with fallback `NativeState`.
    if let Some(idx) = rt.find_fallback_native_state(val) {
        let old = {
            let mut list = rt.fallback_native_states.borrow_mut();
            let prev = list[idx].external_bytes;
            list[idx].external_bytes = amount;
            prev
        };
        rt.adjust_weak_external_bytes(old, amount);
        if amount > old {
            rt.maybe_trigger_external_pressure_gc();
        }
        return;
    }

    // 5. ArrayBuffer and TypedArray backing stores are already charged directly to
    //    `Heap::external_bytes` (including native `MutableBuffer`s) and reclaimed on any minor or
    //    major GC. Wrapping them in a standalone `WeakRef` here would pin their backing stores
    //    until a between-turn `clear_weak_refs()` checkpoint.
    if matches!(
        cell_kind(rt.vm_ref(), val),
        Some(CellKind::ArrayBuffer | CellKind::TypedArray)
    ) {
        return;
    }

    // 6. Any other JS object (including plain objects before `setNativeState`).
    if let Some(idx) = rt.find_external_pressure_record(val) {
        if amount == 0 {
            let _ = rt.take_external_pressure_record(val);
            return;
        }
        let old = {
            let mut list = rt.external_pressure_records.borrow_mut();
            let prev = list[idx].bytes;
            list[idx].bytes = amount;
            prev
        };
        rt.adjust_weak_external_bytes(old, amount);
        if amount > old {
            rt.maybe_trigger_external_pressure_gc();
        }
        return;
    }

    if amount == 0 {
        return;
    }
    let Ok(weak_val) = rt.vm_mut().alloc_weak_ref(val) else {
        return;
    };
    let weak_root = rt.pin_root_sync(weak_val);
    let new_idx = {
        let mut list = rt.external_pressure_records.borrow_mut();
        let idx = list.len();
        list.push(ExternalPressureRecord {
            weak: weak_root,
            bytes: amount,
        });
        idx
    };
    let gc_gen = {
        let vm = rt.vm_ref();
        vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs)
    };
    if rt.external_pressure_index_gc.get() == gc_gen
        && let Some(live_ptr) = rt.read_handle(obj).and_then(|v| v.as_ptr())
    {
        rt.external_pressure_index
            .borrow_mut()
            .insert(live_ptr.raw(), new_idx);
    }
    rt.live_weak_resources
        .set(rt.live_weak_resources.get().saturating_add(1));
    rt.adjust_weak_external_bytes(0, amount);
    rt.maybe_trigger_external_pressure_gc();
}
