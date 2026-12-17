//! Runtime entry points of whole-program AOT code (`crates/ibex-aot/src/whole`).

use crate::abi::VmState;
use crate::shape::{PROP_ACCESSOR, PROP_DEFAULT, PROP_WRITABLE};
use ibex_heap::{CellHeader, CellKind, ClosureCell, UpvalCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// Let the garbage collector update the `n` values at `roots` for the life of the program.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_wh_roots(state: *mut VmState, roots: *mut Value, n: usize) {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    vm.roots.aot_handles = (roots, n);
}

/// Atom of the UTF-8 string at `s`, or `u32::MAX` when out of memory.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_wh_atom(state: *mut VmState, s: *const u8, n: u32) -> u32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let s = unsafe { core::slice::from_raw_parts(s, n as usize) };
    let atom = core::str::from_utf8(s).map_or(u32::MAX, |s| vm.roots.atoms.intern(s));
    if vm.sync_atom_aux_bytes().is_err() { u32::MAX } else { atom }
}

/// Slot of the own writable data property `atom` of object `obj`: `u32::MAX` when it has none,
/// one less when it has one that is not read by slot. Never allocates.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_wh_slot(state: *mut VmState, obj: u32, atom: u32) -> u32 {
    let vm = unsafe { crate::slow::vm_from_state(state) };
    let shape = unsafe { (*(vm.state.cage_base.add(obj as usize) as *const CellHeader)).extra };
    if shape == 0 || vm.shapes.is_dict(shape) {
        return u32::MAX - 1;
    }
    match vm.shapes.lookup(shape, atom) {
        Some(d) if d.attrs & (PROP_ACCESSOR | PROP_WRITABLE) == PROP_WRITABLE => d.slot,
        Some(_) => u32::MAX - 1,
        None => u32::MAX,
    }
}

/// One step of the way to a named object: property `arg` (an atom) of `from`, or for `kind` 1
/// the value closure `from` captured at index `arg`. `kind` 2 is the string `arg` itself.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_wh_step(state: *mut VmState, from: Value, arg: u32, kind: u32) -> u64 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    if kind == 0 {
        return crate::object::get_prop_by_atom(&mut vm, from, arg).raw();
    }
    if kind == 2 {
        return vm.get_atom_str_cell(arg).map_or(Value::UNDEFINED, Value::from_string).raw();
    }
    let Some(p) = from.as_ptr() else { return Value::UNDEFINED.raw() };
    unsafe {
        let raw = vm.heap.ptr_to_raw(p);
        let h = &*(raw as *const CellHeader);
        if h.kind() != Some(CellKind::Closure) || arg >= u32::from(h.aux()) {
            return Value::UNDEFINED.raw();
        }
        let sv = *(raw.add(size_of::<ClosureCell>()) as *const SmallValue).add(arg as usize);
        let v = vm.unpack_small_value(sv);
        let Some(c) = v.as_ptr().filter(|_| v.is_cell()) else { return v.raw() };
        vm.unpack_small_value((*(vm.heap.ptr_to_raw(c) as *const UpvalCell)).value).raw()
    }
}

/// Shapes of an instance whose prototype is `proto`, after each of the fields
/// `atoms[fields[..n]]` is added: `out[0..=n]`. Returns 0 when one cannot be a plain field.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_wh_shapes(state: *mut VmState, proto: Value, atoms: *const u32, fields: *const u16, n: u32, out: *mut u32) -> u32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let vm = &mut *vm;
    let p = proto.as_ptr().unwrap_or(HeapPtr32::NULL);
    let mut shape = crate::object::root_shape_for_proto(vm, p);
    if p != vm.roots.intrinsics.object_proto {
        crate::object::mark_as_prototype_chain(vm, p);
    }
    unsafe { *out = shape };
    for i in 0..n as usize {
        let atom = unsafe { *atoms.add(usize::from(*fields.add(i))) };
        match vm.shapes.transition_add(shape, atom, PROP_DEFAULT) {
            Some((next, slot)) if slot as usize == i => shape = next,
            _ => return 0,
        }
        unsafe { *out.add(i + 1) = shape };
    }
    1
}
