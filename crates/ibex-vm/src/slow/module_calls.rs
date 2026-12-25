//! Switch modules for a nested call without the general entry.

use super::*;

#[cfg(ibex_direct_dispatch)]
impl Vm {
    /// Bind a finished map of the active module, as `dispatch_bias` would on entry.
    #[cfg(any(feature = "jit", feature = "ssa-abi"))]
    pub(crate) fn bind_dispatch_window(&mut self) {
        if let Some(window) = self.modules.get(self.active_module as usize).and_then(dispatch_window) {
            self.state.dispatch_window = window;
        }
    }
}

/// The span of a module's code and the bias of its handler map, once it has one.
#[cfg(ibex_direct_dispatch)]
#[inline(always)]
fn dispatch_window(m: &crate::modules_rt::LoadedModule) -> Option<[usize; 3]> {
    let crate::dispatch_map::DispatchMap::Live(words) = &m.dispatch_map else {
        return None;
    };
    if words.read(0).unwrap_or(0) == 0 {
        return None;
    }
    let start = m.bytes.get(m.header.code_off as usize..)?.as_ptr() as usize;
    // SAFETY: `words.len() >= 2` for every live dispatch map.
    let table = unsafe { words.as_ptr().add(1) } as usize;
    let bias = table.wrapping_sub(start.wrapping_mul(size_of::<usize>()));
    Some([start, m.header.code_len as usize, bias])
}

/// A caller suspended by a call into another module (lockstep with `dispatch_modules.c`).
/// A module's tables are allocated once, when it loads. Only a realm reset or
/// the collection of unused modules frees them, and neither can happen to a
/// module with a live frame, so the caller's pointers survive the call.
#[repr(C)]
pub struct ModuleEntry {
    window: [usize; 3],
    funcs: *mut crate::abi::FuncExecMeta,
    obj_tmpls: *mut crate::abi::ObjTmplEntry,
    arr_tmpls: *mut crate::abi::ArrTmplEntry,
    consts: *const f64,
    mod_strings: *const ibex_value::HeapPtr32,
    counts: [u32; 4],
    module: u32,
    pause: u32,
}

/// Switch to `module` for a nested call, or return null to use the general entry.
///
/// # Safety
/// The interpreter owns `state`, and `caller` is writable.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_enter_module(
    state: *mut VmState,
    module: u32,
    id: u32,
    refused: u32,
    caller: *mut ModuleEntry,
) -> *const crate::abi::FuncExecMeta {
    let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
    // Fuel limits, profiling and stress tests need the complete entry protocol.
    if vm.state.fuel_remaining_u64 != u64::MAX
        || vm.profiler.is_some()
        || vm.heap.gc_stress
        || vm.memory_exhausted()
        || vm.nested_rust_depth >= crate::vm::MAX_NATIVE_REENTRIES
        || vm.native_stack_low()
    {
        return core::ptr::null();
    }
    let index = module as usize;
    let (Some(m), Some(strings)) = (vm.modules.get_mut(index), vm.roots.mod_strings.get(index)) else {
        return core::ptr::null();
    };
    let Some(f) = m.funcs.get(id as usize) else {
        return core::ptr::null();
    };
    if f.code.is_null() || f.aot_fn.is_some() || u32::from(f.flags) & refused != 0 {
        return core::ptr::null();
    }
    let f = f as *const _;
    // Borrowed once, so the compiler need not reload the box before each store.
    let s = &mut *vm.state;
    let entry = ModuleEntry {
        #[cfg(ibex_direct_dispatch)]
        window: s.dispatch_window,
        #[cfg(not(ibex_direct_dispatch))]
        window: [0; 3],
        funcs: s.funcs,
        obj_tmpls: s.obj_tmpls,
        arr_tmpls: s.arr_tmpls,
        consts: s.consts,
        mod_strings: s.mod_strings,
        counts: [s.num_funcs, s.num_obj_tmpls, s.num_arr_tmpls, s.num_mod_strings],
        module: vm.active_module,
        pause: vm.allow_pause_active as u32,
    };
    unsafe { caller.write(entry) };
    vm.nested_rust_depth += 1;
    vm.allow_pause_active = false;
    #[cfg(not(any(feature = "jit", feature = "ssa-abi")))]
    {
        // Lockstep with `Vm::activate_module`.
        vm.active_module = module;
        s.invalidate_relative_getter();
        s.cur_module_id = module;
        (s.funcs, s.num_funcs) = (m.funcs.as_mut_ptr(), m.funcs.len() as u32);
        (s.obj_tmpls, s.num_obj_tmpls) = (m.obj_tmpls.as_mut_ptr(), m.obj_tmpls.len() as u32);
        (s.arr_tmpls, s.num_arr_tmpls) = (m.arr_tmpls.as_mut_ptr(), m.arr_tmpls.len() as u32);
        (s.mod_strings, s.num_mod_strings) = (strings.as_ptr(), strings.len() as u32);
        s.consts = m.consts.as_ptr();
        #[cfg(ibex_direct_dispatch)]
        {
            s.dispatch_window = dispatch_window(m).unwrap_or([0; 3]);
        }
    }
    // These builds bind more tables, some of which change while code runs.
    #[cfg(any(feature = "jit", feature = "ssa-abi"))]
    {
        let _ = strings;
        vm.activate_module(module);
        #[cfg(ibex_direct_dispatch)]
        vm.bind_dispatch_window();
    }
    f
}

/// Undo [`ibex_enter_module`] once the callee's frame has finished with `status`.
///
/// # Safety
/// The interpreter owns `state`, and `caller` came from the matching entry.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_leave_module(state: *mut VmState, caller: *const ModuleEntry, status: i32) {
    let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
    let caller = unsafe { &*caller };
    if status != DISPATCH_OK {
        vm.sync_heap_from_state();
        vm.record_failed_entry(status);
    }
    vm.nested_rust_depth -= 1;
    vm.allow_pause_active = caller.pause != 0;
    #[cfg(any(feature = "jit", feature = "ssa-abi"))]
    vm.activate_module(caller.module);
    #[cfg(not(any(feature = "jit", feature = "ssa-abi")))]
    {
        vm.active_module = caller.module;
        let s = &mut *vm.state;
        s.invalidate_relative_getter();
        s.cur_module_id = caller.module;
        (s.funcs, s.obj_tmpls, s.arr_tmpls) = (caller.funcs, caller.obj_tmpls, caller.arr_tmpls);
        (s.consts, s.mod_strings) = (caller.consts, caller.mod_strings);
        [s.num_funcs, s.num_obj_tmpls, s.num_arr_tmpls, s.num_mod_strings] = caller.counts;
    }
    // The caller's frame is live, so its module and handler map are too.
    #[cfg(ibex_direct_dispatch)]
    {
        vm.state.dispatch_window = caller.window;
    }
}
