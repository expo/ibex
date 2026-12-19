//! Runtime support for AOT speculative pure regions (`ibex-aot` `spec`).
//!
//! A region never runs getters, never allocates in the cage and never writes the heap, so it
//! can bail out at any point and let the generic AOT code re-execute the call from scratch.
//!
//! @ref LLP 0033#3-pure-regions-bail-by-re-execution — lookups that cannot run JS or allocate

#![allow(clippy::missing_safety_doc)]

use crate::abi::{PIC_ABSENT, PIC_OWN_INLINE, PIC_OWN_OVERFLOW, PIC_PROTO_INLINE, PIC_PROTO_OVERFLOW, PicEntry, Pic4, VmState};
use crate::object::read_own_slot;
use crate::shape::PROP_ACCESSOR;
use ibex_heap::{CellHeader, CellKind, ObjectCell};
use ibex_value::Value;

/// Data-property lookup of module string `mod_str_id` on object `obj_raw`, filling `pic`.
///
/// `own_only != 0` stops after the receiver's own properties (used for closure `props`).
/// Returns 1 (found, `*out` written), 2 (absent) or 0 (unsupported: accessor, dictionary,
/// exotic receiver or holder, or an unresolved atom). Never calls into JS and never allocates
/// in the cage, so live region values stay valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_spec_lookup(
    state: *mut VmState,
    obj_raw: u64,
    mod_str_id: u32,
    pic: *mut Pic4,
    own_only: u32,
    out: *mut u64,
) -> u32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut crate::vm::Vm = &mut guard;
    let recv = Value(obj_raw);
    let Some(ptr) = recv.as_ptr().filter(|_| recv.is_object()) else { return 0 };
    let Some(atom) = module_atom(vm, mod_str_id) else { return 0 };
    let recv_hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if recv_hdr.kind() != Some(CellKind::Object) {
        return 0;
    }
    let recv_shape = recv_hdr.extra;
    let pic = unsafe { &mut *pic };
    let mut cur = ptr;
    for _ in 0..64 {
        let raw = vm.heap.ptr_to_raw(cur);
        let hdr = unsafe { *(raw as *const CellHeader) };
        if hdr.kind() != Some(CellKind::Object) || vm.shapes.is_dict(hdr.extra) {
            return 0;
        }
        if let Some(desc) = vm.shapes.lookup(hdr.extra, atom) {
            if (desc.attrs & PROP_ACCESSOR) != 0 {
                return 0;
            }
            let icap = hdr.aux() as u32;
            let entry = if cur == ptr {
                let (kind, slot, aux_u32) =
                    if desc.slot < icap { (PIC_OWN_INLINE, desc.slot, PicEntry::own_key(icap)) } else { (PIC_OWN_OVERFLOW, desc.slot - icap, icap) };
                PicEntry { shape_id: recv_shape, aux_u32, slot, kind_epoch: PicEntry::pack_kind_epoch(kind, 0) }
            } else {
                let (kind, slot) = if desc.slot < icap { (PIC_PROTO_INLINE, desc.slot) } else { (PIC_PROTO_OVERFLOW, desc.slot - icap) };
                PicEntry { shape_id: recv_shape, aux_u32: cur.raw(), slot, kind_epoch: PicEntry::pack_kind_epoch(kind, vm.shapes.proto_epoch) }
            };
            crate::fast_paths_w18::note_pic_entry(vm, entry);
            crate::pic_cache::insert_pic(pic, entry);
            unsafe { *out = read_own_slot(vm, cur, desc.slot).raw() };
            return 1;
        }
        if crate::es2024_ops::boxed_string_key(vm, Value::from_object(cur), atom).is_some() {
            return 0;
        }
        let next = unsafe { (*(raw as *const ObjectCell)).proto };
        if own_only != 0 || next.is_null() {
            // Own-only absence depends on the receiver shape alone; full absence on every prototype.
            let epoch = if own_only != 0 { 0 } else { vm.shapes.proto_epoch };
            let entry = PicEntry { shape_id: recv_shape, aux_u32: own_only, slot: 0, kind_epoch: PicEntry::pack_kind_epoch(PIC_ABSENT, epoch) };
            crate::fast_paths_w18::note_pic_entry(vm, entry);
            crate::pic_cache::insert_pic(pic, entry);
            return 2;
        }
        cur = next;
    }
    0
}

/// VM-owned, zero-initialized PIC array of at least `count` entries for the active module's
/// speculative regions. Owned by the VM so shape ids never leak across VM instances.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_spec_pics(state: *mut VmState, count: u32) -> *mut Pic4 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut crate::vm::Vm = &mut guard;
    let mid = vm.active_module;
    if let Some(i) = vm.spec_pics.iter().position(|(m, p)| *m == mid && p.len() >= count as usize) {
        return vm.spec_pics[i].1.as_mut_ptr();
    }
    vm.spec_pics.retain(|(m, _)| *m != mid);
    vm.spec_pics.push((mid, vec![Pic4::default(); count.max(1) as usize].into_boxed_slice()));
    vm.spec_pics.last_mut().map_or(core::ptr::null_mut(), |(_, p)| p.as_mut_ptr())
}

/// Fuel for a speculative region that ran past the end of the current fuel slice.
///
/// Succeeds only when every refill `ibex_slow_budget` would have done is pure bookkeeping:
/// unlimited fuel, no deadline, no profiler, no pending interrupt, not nested in Rust.
/// `commit == 0` only checks and returns the slice size; otherwise it books the refills for
/// `used` units consumed from `fuel_budget_left` and returns the new budget (always > 0).
/// Returns 0 when a refill could have observable effects (the region must bail).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_spec_refill(state: *mut VmState, used: u32, commit: u32) -> u32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut crate::vm::Vm = &mut guard;
    if vm.state.fuel_remaining_u64 != u64::MAX
        || vm.profiler.is_some()
        || vm.deadline.is_some()
        || vm.timed_out
        || vm.nested_rust_depth > 0
        || vm.poll_interrupt() != crate::interrupt::InterruptKind::None
    {
        return 0;
    }
    let slice = crate::vm::DEFAULT_FUEL_SLICE;
    if commit == 0 {
        return slice;
    }
    let mut left = vm.state.fuel_budget_left;
    let mut need = used;
    while need >= left {
        need -= left;
        vm.slow_budget_cnt += 1;
        vm.state.fuel_spent = vm.state.fuel_spent.saturating_add(u64::from(vm.state.fuel_slice_granted));
        vm.overdraw_slice_active = false;
        vm.state.fuel_slice_granted = slice;
        left = slice;
    }
    left - need
}

/// Slot (+1) of an own, writable data property `mod_str_id` of ordinary object `obj_raw`, or
/// 0 if a plain slot store would not be exactly `obj.key = v` (missing, accessor, read-only,
/// frozen, dictionary or exotic). Used to validate a region's deferred writes before commit.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_spec_put_check(state: *mut VmState, obj_raw: u64, mod_str_id: u32) -> u32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut crate::vm::Vm = &mut guard;
    let v = Value(obj_raw);
    let Some(ptr) = v.as_ptr().filter(|_| v.is_object()) else { return 0 };
    let Some(atom) = module_atom(vm, mod_str_id) else { return 0 };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object)
        || (hdr.meta & ibex_heap::FLAG_FROZEN) != 0
        || vm.shapes.is_dict(hdr.extra)
    {
        return 0;
    }
    match vm.shapes.lookup(hdr.extra, atom) {
        Some(d) if (d.attrs & PROP_ACCESSOR) == 0 && (d.attrs & crate::shape::PROP_WRITABLE) != 0 => d.slot + 1,
        _ => 0,
    }
}

/// Own property count + 1 of an ordinary object with data properties only (0 for exotic,
/// dictionary or accessor-holding objects): a region snapshot that read this many own
/// properties by name has seen all of them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_spec_own_count(state: *mut VmState, obj_raw: u64) -> u32 {
    let guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &crate::vm::Vm = &guard;
    let v = Value(obj_raw);
    let Some(ptr) = v.as_ptr().filter(|_| v.is_object()) else { return 0 };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) || vm.shapes.is_dict(hdr.extra) || vm.shapes.has_accessor(hdr.extra) {
        return 0;
    }
    // Count keyed shapes on the transition chain: reserved root slots are not properties.
    let (mut n, mut cur) = (1u32, hdr.extra);
    while cur > 1 {
        let sh = vm.shapes.get(cur);
        n += u32::from(sh.key != u32::MAX);
        cur = sh.parent;
    }
    n
}

/// Resolve an existing realm atom without interning a new name (never `__proto__`).
fn module_atom(vm: &crate::vm::Vm, mod_str_id: u32) -> Option<u32> {
    let mid = vm.active_module as usize;
    let module = vm.modules.get(mid)?;
    let mut atom = *module.mod_str_atoms.get(mod_str_id as usize)?;
    if atom == u32::MAX {
        // @ref LLP 0033#3-pure-regions-bail-by-re-execution — a compiled
        // caller can bypass the generic lookup that warms the module table.
        // Reuse an existing atom without interning or touching the heap.
        let view = module.view();
        let entry = view.string_entry(mod_str_id)?;
        if entry.is_two_byte || !entry.raw.is_ascii() {
            return None;
        }
        atom = vm.roots.atoms.lookup(core::str::from_utf8(entry.raw).ok()?)?;
    }
    (atom != vm.wk.proto_key).then_some(atom)
}

#[test]
fn cold_module_atoms_reuse_only_existing_names() {
    let source = "function f(o) { return [o.floor, o.__proto__, o.unseenKey42]; }";
    let mut vm = crate::Vm::new(Default::default()).unwrap();
    vm.load_module(ibex_compile::compile_source(source, &Default::default()).unwrap()).unwrap();
    let mid = vm.active_module as usize;
    let sid = |name| {
        let m = &vm.modules[mid];
        let view = m.view();
        (0..m.mod_str_atoms.len() as u32).find(|&i| view.string_to_rust(i).as_deref() == Some(name)).unwrap()
    };
    let (floor, proto, unseen) = (sid("floor"), sid("__proto__"), sid("unseenKey42"));
    let existing = vm.roots.atoms.intern("floor");
    vm.modules[mid].mod_str_atoms.fill(u32::MAX);
    assert_eq!(module_atom(&vm, floor), Some(existing));
    assert_eq!(module_atom(&vm, proto), None);
    assert_eq!(module_atom(&vm, unseen), None);
    assert_eq!(vm.roots.atoms.lookup("unseenKey42"), None);
    assert_eq!(vm.modules[mid].mod_str_atoms[floor as usize], u32::MAX);
}
