//! @ref LLP 0037.000#231 — keep small array traversals in ordinary guest frames.
//! A callback may take arbitrarily many slices. The private slots belong
//! to the frame, so collection and unwinding need no side table.

use super::{set_throw, vm_from_state};
use crate::abi::{CallFrame, DISPATCH_OK, VmState};
use crate::array::{array_get, array_has, resolve_fast_closure};
use crate::array_generic::{elem_get, elem_has, is_array_cell};
use crate::builtins::BuiltinId;
use crate::collections::collections_builtins::is_intrinsic_native;
use crate::vm::Vm;
use ibex_heap::{ArrayCell, FLAG_ARRAY_HAS_INDEX_PROPS};
use ibex_value::Value;

const TRAILER: usize = 3; // receiver, next index, captured length
// @ref LLP 0001#8 — bit 30 alone is a continuation, with bit 31 a super call.
const CONTINUATION: u32 = crate::abi::CALL_FRAME_SUPER_FLAG;

// The verified function owns at most num_regs - TRAILER slots. Its
// parameters, including the index and receiver, may all be overwritten.
unsafe fn publish(vm: &mut Vm, frame: CallFrame, array: Value, index: u32, len: u32, value: Value) {
    // SAFETY: start checked the frame and register limits. Every subsequent
    // iteration uses the same function, frame position and register window.
    unsafe {
        let slots = core::slice::from_raw_parts_mut(frame.regs, usize::from(frame.num_regs));
        let split = slots.len() - TRAILER;
        slots[0] = value.raw();
        slots[1] = Value::from_f64(f64::from(index)).raw();
        slots[2] = array.raw();
        slots[3..split].fill(Value::UNDEFINED.raw());
        slots[split] = array.raw();
        slots[split + 1] = Value::from_f64(f64::from(index + 1)).raw();
        slots[split + 2] = Value::from_f64(f64::from(len)).raw();
        vm.state.fp.add(1).write(frame);
    }
}

// Decline before the first observable operation. In particular, the first
// element must be an own data element. Leave the 1,024-index bulk charge
// and already synchronous callers to the established traversal.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_begin_for_each(
    state: *mut VmState,
    callee: u64,
    receiver: u64,
    cb: u64,
    this_arg: u64,
    call_len: u8,
) -> bool {
    let mut vm = unsafe { vm_from_state(state) };
    // @ref LLP 0032.003#2.3 — an OSR return uses the ordinary destination.
    // Even an interpreter-only module has a jit_fns table in a JIT build.
    #[cfg(feature = "jit")]
    if vm.state.jit_depth != 0
        || !vm.state.jit_loops.is_null()
        || vm.jit_compile_hook.is_some()
        || vm.jit_osr_hook.is_some()
    {
        return false;
    }
    if vm.nested_rust_depth != 0
        || vm.profiler.is_some()
        || vm.state.status != DISPATCH_OK
        || vm.state.fuel_budget_left == 0
        || vm.state.fuel_remaining_u64 == u64::MAX
        || vm.overdraw_slice_active
        || !is_intrinsic_native(&vm, Value(callee), BuiltinId::ArrayForEach)
    {
        return false;
    }
    let array = Value(receiver);
    let Some(ptr) = is_array_cell(&vm, array) else {
        return false;
    };
    let a = unsafe { &*vm.heap.ptr_to_raw(ptr).cast::<ArrayCell>() };
    let len = a.header.extra;
    if !(1..1024).contains(&len)
        || !a.props.is_null()
        || a.header.meta & FLAG_ARRAY_HAS_INDEX_PROPS != 0
        || !array_has(&vm, ptr, 0)
    {
        return false;
    }
    let Some((module, id, _)) = resolve_fast_closure(&mut vm, Value(cb)) else {
        return false;
    };
    let fp = vm.state.fp;
    if module != vm.state.cur_module_id || unsafe { fp.add(1) } >= vm.state.frames_end {
        return false;
    }
    let parent = unsafe { &*fp };
    let funcs = &vm.modules[module as usize].funcs;
    let Some(count) = funcs[id as usize]
        .num_regs
        .max(3)
        .checked_add(TRAILER as u16)
    else {
        return false;
    };
    let regs = unsafe { parent.regs.add(usize::from(parent.num_regs)) };
    if unsafe { vm.state.reg_stack_end.offset_from(regs) } < count as isize {
        return false;
    }
    let ip = vm.state.cur_ip;
    let frame = CallFrame {
        saved_ip: unsafe { ip.add(usize::from(call_len)) },
        saved_regs: parent.regs,
        saved_ics: funcs[parent.fn_id as usize].ics,
        regs,
        closure: Value(cb),
        this_val: Value(this_arg),
        fn_id: id,
        num_regs: count,
        dst_reg: unsafe { *ip.add(1) },
        call_len,
        argc: 3,
        mod_id: module | CONTINUATION,
    };
    let first = array_get(&vm, ptr, 0);
    unsafe { publish(&mut vm, frame, array, 0, len, first) };
    true
}

fn advance(vm: &mut Vm, mut frame: CallFrame) -> Result<bool, Value> {
    let tail = unsafe { frame.regs.add(usize::from(frame.num_regs) - TRAILER) };
    let array = Value(unsafe { *tail });
    let next = Value(unsafe { *tail.add(1) }).as_f64().unwrap() as u32;
    let len = Value(unsafe { *tail.add(2) }).as_f64().unwrap() as u32;
    if next >= len {
        return Ok(false);
    }

    // The child is already popped. Any getter can collect or reuse its
    // registers. Root the three live values before HasProperty or Get.
    let mut scope = vm.root_scope();
    let array = scope.root(array);
    let callback = scope.root(frame.closure);
    let this_arg = scope.root(frame.this_val);
    for index in next..len {
        let live = scope.get(array);
        if !elem_has(scope.vm(), live, u64::from(index))? {
            continue;
        }
        let live = scope.get(array);
        let value = elem_get(scope.vm(), live, u64::from(index))?;
        frame.closure = scope.get(callback);
        frame.this_val = scope.get(this_arg);
        let live = scope.get(array);
        unsafe { publish(scope.vm(), frame, live, index, len, value) };
        return Ok(true);
    }
    Ok(false)
}

// The dispatcher published the original call site. Throwing while reading
// a later element must unwind there, outside the preceding callback.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_advance_for_each(state: *mut VmState) -> bool {
    let mut vm = unsafe { vm_from_state(state) };
    let frame = unsafe { *vm.state.fp.add(1) };
    match advance(&mut vm, frame) {
        Ok(more) => more,
        Err(error) => {
            if vm.state.status == DISPATCH_OK {
                set_throw(&mut vm, error);
            }
            false
        }
    }
}
