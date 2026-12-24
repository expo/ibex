//! Native entries for short host functions that keep their JavaScript body as the fallback.
//!
//! @ref LLP 0019.003#3-built-in-identity-and-discovery — a call to a shim
//! function changes modules, which costs more than a numeric Buffer method does.
use crate::abi::VmState;
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, FLAG_NF_BOUND_PTR, NativeFnCell, OutOfMemory};
use ibex_value::Value;

/// A number in a byte view, as C's `host_leaf_number` reads the `aux` field:
/// the `DataView` accessor order in bits 0..3, then little-endian and write.
pub const NUMBER: u16 = 1 << 15;
pub const LITTLE_ENDIAN: u16 = 1 << 3;
pub const WRITE: u16 = 1 << 4;

/// Return undefined for two identical values. C tests it without a call.
pub const SAME: u16 = 1;

/// Return the first variable that the fallback captures. The interpreter reads
/// it at a global property whose getter is this leaf. A call runs the fallback
/// while the variable is undefined.
pub const CAPTURED: u16 = 2;

/// Answer any other leaf. `None` runs the fallback, and is valid only while
/// nothing has been allocated or changed: the arguments are not rooted.
pub type Handler = fn(&mut Vm, u16, Value, &[Value]) -> Result<Option<Value>, Value>;

/// Install the host's handler. Without one, every such call runs its fallback.
pub fn set_handler(vm: &mut Vm, handler: Handler) {
    vm.host_leaf = Some(handler);
}

/// # Safety
/// The interpreter owns `state` and has published its frame, `args` holds
/// `argc` live values, and `out` is writable.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_host_leaf(
    state: *mut VmState,
    leaf: u32,
    this: u64,
    args: *const u64,
    argc: u32,
    out: *mut u64,
) -> i32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut Vm = &mut guard;
    let Some(handler) = vm.host_leaf else {
        return 0;
    };
    let args = if argc == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(args.cast::<Value>(), argc as usize) }
    };
    let result = match handler(vm, leaf as u16, Value(this), args) {
        Ok(None) => return 0,
        Ok(Some(value)) => Ok(value),
        Err(error) => Err(error),
    };
    unsafe { out.write(crate::slow::settle_slow_call(vm, result)) };
    1
}

/// Wrap `fallback`, a plain function. A hit answers with no guest code. On a
/// miss the original runs with the same receiver and arguments, so it alone
/// defines coercions and errors.
pub fn alloc(vm: &mut Vm, fallback: Value, leaf: u16, name: &str) -> Result<Value, OutOfMemory> {
    debug_assert!(is_closure(vm, fallback));
    let mut scope = vm.root_scope();
    let fallback = scope.root(fallback);
    let id = crate::builtins::BuiltinId::HostLeaf as u32;
    let ptr = crate::object::alloc_native_fn(scope.vm(), id, name, 0)?;
    let bound = scope.get_ptr(fallback);
    let vm = scope.vm();
    // SAFETY: the cell is fresh, and the flag makes the collector trace `bound_cap`.
    unsafe {
        let cell = vm.heap.ptr_to_raw(ptr) as *mut NativeFnCell;
        (*cell).header = CellHeader::new(CellKind::NativeFn, FLAG_NF_BOUND_PTR, leaf, id);
        (*cell).bound_cap = bound.raw();
    }
    vm.heap.write_barrier_ptr(ptr, bound);
    Ok(Value::from_object(ptr))
}

pub fn is_closure(vm: &Vm, value: Value) -> bool {
    value.is_object()
        && value.as_ptr().is_some_and(|p| {
            // SAFETY: an object value refers to a live cell.
            unsafe {
                (*(vm.heap.ptr_to_raw(p) as *const CellHeader)).kind() == Some(CellKind::Closure)
            }
        })
}

/// The atom of a hidden mark that a leaf tests on every call. The hint keeps the last
/// answer and is checked against this VM's table, so one from another VM does no harm.
pub fn mark_atom(vm: &Vm, name: &str, hint: &core::cell::Cell<u32>) -> Option<u32> {
    let atoms = &vm.roots.atoms;
    let id = hint.get() as usize;
    if atoms.kinds.get(id) == Some(&crate::string::AtomKind::Internal) && atoms.names[id] == name {
        return Some(id as u32);
    }
    let id = atoms.lookup_internal(name)?;
    hint.set(id);
    Some(id)
}

/// The original behind a leaf, or the value itself. Only a call can use the
/// native answer: construction and constructor checks need the original.
pub(crate) fn original(vm: &Vm, value: Value) -> Value {
    let Some(ptr) = value.as_ptr().filter(|_| value.is_object()) else {
        return value;
    };
    // SAFETY: an object value refers to a live cell, and a leaf's `bound_cap`
    // always holds its fallback.
    unsafe {
        let raw = vm.heap.ptr_to_raw(ptr);
        let header = *(raw as *const CellHeader);
        if header.kind() == Some(CellKind::NativeFn)
            && header.extra == crate::builtins::BuiltinId::HostLeaf as u32
        {
            return Value::from_object(ibex_value::HeapPtr32::new((*(raw as *const NativeFnCell)).bound_cap));
        }
    }
    value
}

/// Whether the accessor in `slot` reads as a [`CAPTURED`] leaf.
pub(crate) fn is_captured_getter(vm: &Vm, object: ibex_value::HeapPtr32, slot: u32) -> bool {
    let pair = crate::object::read_own_slot(vm, object, slot);
    let (getter, _) = crate::descriptor::read_accessor_pair(vm, pair);
    getter.is_object()
        && getter.as_ptr().is_some_and(|p| {
            // SAFETY: an object value refers to a live cell.
            let header = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
            header.kind() == Some(CellKind::NativeFn)
                && header.extra == crate::builtins::BuiltinId::HostLeaf as u32
                && header.aux() == CAPTURED
        })
}
