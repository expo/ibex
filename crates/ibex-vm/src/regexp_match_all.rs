//! `matchAll` on a RegExp and a `RegExp.prototype` that nobody has changed.
//!
//! @ref LLP 0003#2 — no script can observe the lookups, the flags string or the constructor call
//! that this leaves out. Every doubt declines and the ordinary algorithm runs.

use super::{ensure_regexp_string_iter_proto, is_plain_fast_regexp};
use crate::object::{alloc_object_with_proto, object_inline_slots_mut, put_own_prop_unchecked};
use crate::regexp::{FLAG_G, FLAG_U, FLAG_V};
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, ObjectCell, OutOfMemory, RegExpCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

/// The flags of `rx` if `matchAll` may start it here.
pub(super) fn plain_flags(vm: &mut Vm, rx: Value, text: Value) -> Option<u32> {
    // A change of `RegExp` itself need not end the cached check of its prototype. As `split` does,
    // look at the species every time.
    if !text.is_string()
        || !is_plain_fast_regexp(vm, rx)
        || !crate::object_fast::has_default_regexp_species(vm)
    {
        return None;
    }
    // SAFETY: the test above established the kind of the cell.
    let cell = unsafe { &*vm.heap.ptr_to_raw(rx.as_ptr()?).cast::<RegExpCell>() };
    cell.last_index.as_smi().map(|_| cell.flags)
}

/// `rx[Symbol.matchAll](text)` after [`plain_flags`] accepted both.
pub(super) fn start(vm: &mut Vm, rx: Value, text: Value) -> Result<Value, Value> {
    let proto = ensure_regexp_string_iter_proto(vm)?;
    build(vm, rx, text, proto).map_err(|_| vm.make_range_error("Out of memory"))
}

fn build(vm: &mut Vm, rx: Value, text: Value, proto: HeapPtr32) -> Result<Value, OutOfMemory> {
    let mut scope = vm.root_scope();
    let h_rx = scope.root(rx);
    let h_text = scope.root(text);
    let iter = alloc_object_with_proto(scope.vm(), proto, 6)?;
    let h_iter = scope.root(Value::from_object(iter));
    if scope.vm_ref().match_all_shape == 0 {
        for atom in scope.vm_ref().wk.match_all {
            let iter = scope.get_ptr(h_iter);
            put_own_prop_unchecked(scope.vm(), iter, atom, Value::UNDEFINED)?;
        }
        let iter = scope.get_ptr(h_iter);
        let vm = scope.vm();
        // SAFETY: the object allocated above.
        vm.match_all_shape = unsafe { (*vm.heap.ptr_to_raw(iter).cast::<ObjectCell>()).header.extra };
    }
    let copy = scope.vm().alloc_gc(size_of::<RegExpCell>())?;
    let (rx, text, iter) = (scope.get_ptr(h_rx), scope.get(h_text), scope.get_ptr(h_iter));
    let vm = scope.vm();
    // SAFETY: nothing allocates or collects before every field below is written. The copy is the
    // youngest cell, so only the stores to the iterator can need a barrier.
    unsafe {
        let from = &*vm.heap.ptr_to_raw(rx).cast::<RegExpCell>();
        let flags = from.flags;
        let cell = RegExpCell {
            // A new header: the collector's bits belong to the original.
            header: CellHeader::new(CellKind::RegExp, 0, 0, from.header.extra),
            last_index: SmallValue::from_smi(from.last_index.as_smi().unwrap_or(0).max(0)).unwrap(),
            props: HeapPtr32::NULL,
            pad: 0,
            ..*from
        };
        vm.heap.ptr_to_raw(copy).cast::<RegExpCell>().write(cell);
        (*vm.heap.ptr_to_raw(iter).cast::<ObjectCell>()).header.extra = vm.match_all_shape;
        let bool = |set| if set { SmallValue::TRUE } else { SmallValue::FALSE };
        let state = [
            SmallValue::from_object(copy),
            SmallValue::from_string(text.as_ptr().unwrap()),
            bool(flags & FLAG_G != 0),
            bool(flags & (FLAG_U | FLAG_V) != 0),
            SmallValue::FALSE,
        ];
        object_inline_slots_mut(vm.heap.cage_base(), iter)[..5].copy_from_slice(&state);
        vm.heap.write_barrier_sv(iter, state[0]);
        vm.heap.write_barrier_sv(iter, state[1]);
    }
    Ok(Value::from_object(iter))
}
