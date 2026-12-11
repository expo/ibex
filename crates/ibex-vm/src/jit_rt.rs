//! Runtime VM hooks for `crates/ibex-ssa` (shared between Arm A AOT `.o` and Arm B opt-in JIT).
//!
//! Separated into its own module to keep `vm.rs`, `aot_rt.rs`, and `dispatch_abi.h` cleanly under
//! the 1,500-line cap while keeping every `--features jit` runtime hook `0 B` in default/iOS builds.
//!
//! @ref LLP 0029#31-dedicated-vm-owned-jit_root_stack-never-extending-fp-regsbc_num_regs — dedicated GC-traced jit_root_stack
//! @ref LLP 0029#32-explicit-deopt-trampoline-osr-entry-leaf-entry-fuel--jit_depth-fallback — explicit deopt trampoline

use crate::abi::{
    CallFrame, DISPATCH_BUDGET, DISPATCH_OK, DISPATCH_OOM, DISPATCH_THROW, DISPATCH_VERIFY_ERR,
    VmState,
};
#[cfg(feature = "jit")]
use crate::abi::IbexAotFn;
use crate::vm::Vm;
use ibex_value::Value;

/// Dedicated GC-traced temporary root stack length for SSA/JIT compiled frames (`8,192` slots = 64 KiB, demand-zeroed).
pub const DEFAULT_JIT_ROOT_STACK_LEN: usize = 8_192;

/// Number of C/Rust runtime helper slots exposed in `VmState::jit_helpers` (`LLP 0029` §4, `LLP 0030.000`–`.002`).
pub const JIT_HELPER_COUNT: usize = 58;

/// Number of position-independent shared x86-64 VM stub entries exposed in `VmState::jit_stubs`
/// (`LLP 0030.001` §2.3, unified across Arm A `.o` and Arm B runtime W^X JIT).
pub const JIT_STUB_COUNT: usize = 13;

/// Fixed indices into `VmState::jit_stubs` (`*const *const core::ffi::c_void`).
#[repr(usize)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum JitStubId {
    UnpackSv = 0,
    PackSv = 1,
    StrictEq = 2,
    StoreCell = 3,
    GetById = 4,
    PutById = 5,
    GetByVal = 6,
    PutByVal = 7,
    /// Shared cold `GetById` / `GetGlobalById` / `CallProp` slow wrapper (`CompactGetById` -> `CompactGetIdSlow` / `SlowGetGlobalById`).
    GetByIdSlow = 8,
    /// Shared cold `PutById` slow wrapper (`CompactPutById` -> `SlowPutById`).
    PutByIdSlow = 9,
    /// Shared cold `GetByVal` slow wrapper (`CompactGetByVal` -> `SlowGetByVal`).
    GetByValSlow = 10,
    /// Shared cold `PutByVal` slow wrapper (`CompactPutByVal` -> `SlowPutByVal`).
    PutByValSlow = 11,
    /// Shared cold `Call` slow wrapper (`CompactCallRegNoleaf` / `CompactCallNoleaf` for `argc <= 8`).
    CallSlow = 12,
}

/// Fixed indices into `VmState::jit_helpers` (`*const *const core::ffi::c_void`) so generated
/// position-independent machine code (both Arm A `.o` and Arm B JIT) never bakes raw addresses.
#[repr(usize)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum JitHelperId {
    DeoptToInterp = 0,
    SlowBudget = 1,
    SlowThrow = 2,
    SlowStackOverflow = 3,
    SlowWriteBarrier = 4,
    SlowBoxDouble = 5,
    SlowAdd = 6,
    SlowNumBinop = 7,
    SlowNumUnop = 8,
    SlowToNumber = 9,
    SlowToBool = 10,
    SlowStrictEq = 11,
    SlowAbstractEq = 12,
    SlowLt = 13,
    SlowLe = 14,
    SlowGt = 15,
    SlowGe = 16,
    SlowTypeof = 17,
    SlowInstanceof = 18,
    SlowIn = 19,
    SlowLoadStr = 20,
    SlowGetLength = 21,
    SlowGetById = 22,
    SlowGetGlobalById = 23,
    SlowPutById = 24,
    SlowGetByVal = 25,
    SlowPutByVal = 26,
    SlowNewObject = 27,
    SlowNewObjectBuf = 28,
    SlowNewArray = 29,
    SlowNewArrayBuf = 30,
    SlowArrayPush = 31,
    SlowNewClosure = 32,
    SlowNewClosure1 = 33,
    SlowNewCell = 34,
    SlowStoreCell = 35,
    SlowCallNative = 36,
    SlowConstruct = 37,
    SlowCallBuiltin = 38,
    SlowVerifyFn = 39,
    CompactGetById = 40,
    CompactPutById = 41,
    CompactGetByVal = 42,
    CompactPutByVal = 43,
    CompactCallRegNoleaf = 44,
    CompactCallNoleaf = 45,
    CompactConstruct = 46,
    TryCallNativeFast = 47,
    SlowPutOwnSlot = 48,
    TryAddStrFast = 49,
    ThrowToInterp = 50,
    JitIterOpen = 51,
    JitIterNext = 52,
    JitIterClose = 53,
    SlowDefineOwn = 54,
    CompactGetIdSlow = 55,
    EnterInterpPrepared = 56,
    HandleExit = 57,
}

/// Optional runtime JIT compiler callback registered by `crates/ibex-ssa` when `--features jit` is enabled.
///
/// Called synchronously on the VM thread when a function's hotness counter reaches 0.
/// Returns `Some(fn_ptr)` if compiled and installed into `LoadedModule::jit_fns[fn_id]`.
#[cfg(feature = "jit")]
pub type JitCompileHook = Box<dyn FnMut(&mut Vm, u32, u32) -> Option<IbexAotFn>>;

/// Optional selective loop-header OSR compiler callback (`LLP 0030.003` §2.3, `0 B` when `jit` disabled).
#[cfg(feature = "jit")]
pub type JitOsrHook = Box<dyn FnMut(&mut Vm, u32, u32, u32) -> Option<IbexAotFn>>;

/// Optional runtime JIT turn-boundary / reset callback (retires dead code slabs safely at `jit_depth == 0`).
#[cfg(feature = "jit")]
pub type JitLifecycleHook = Box<dyn FnMut(&mut Vm, bool)>;

/// Single deopt trampoline shared by Arm A (build-time `.o`) and Arm B (runtime W^X JIT).
///
/// Resumes the *current* frame `fp` in `dispatch.c` starting at `deopt_ip` (`fm->code + deopt_pc`),
/// setting `entry_fp = fp` so `OP_RET`, `OP_THROW`, `DISPATCH_BUDGET`, and `DISPATCH_OOM` return
/// cleanly to the compiled caller with zero caller-side awareness.
///
/// @ref LLP 0029#32-explicit-deopt-trampoline-osr-entry-leaf-entry-fuel--jit_depth-fallback — ibex_jit_deopt_to_interp
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jit_deopt_to_interp(
    state: *mut VmState,
    fp: *mut CallFrame,
    deopt_pc: u32,
    out_ret: *mut u64,
) -> i32 {
    unsafe {
        ibex_jit_deopt_to_interp_with_reason(
            state,
            fp,
            deopt_pc,
            crate::jit_exit::JIT_EXIT_REASON_SPEC_GUARD,
            out_ret,
        )
    }
}

/// Deopt trampoline carrying explicit exit `reason` (`LLP 0030.000` §2.3, `LLP 0030.001` §2.2):
/// only `JIT_EXIT_REASON_SPEC_GUARD` (`0`) increments eviction / records `jit_despec_pcs`;
/// fuel exhaustion, cold unsupported ops, and root-stack overflow NEVER evict compiled code!
#[allow(clippy::missing_safety_doc)]
pub unsafe fn ibex_jit_deopt_to_interp_with_reason(
    state: *mut VmState,
    fp: *mut CallFrame,
    deopt_pc: u32,
    reason: u8,
    out_ret: *mut u64,
) -> i32 {
    #[cfg(not(feature = "jit"))]
    let _ = reason;
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let fn_id = unsafe { (*fp).fn_id };
    static TRACE_DEOPT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE_DEOPT.get_or_init(|| std::env::var_os("IBEX_JIT_TRACE_DEOPT").is_some()) {
        eprintln!("[ibex-jit] DEOPT fn#{fn_id} pc={deopt_pc}");
    }
    let code_ptr = match vm.ensure_verified(fn_id) {
        Ok(p) => p,
        Err(_) => {
            vm.state.status = DISPATCH_VERIFY_ERR;
            return DISPATCH_VERIFY_ERR;
        }
    };
    let ics_ptr = unsafe { (*vm.state.funcs.add(fn_id as usize)).ics };
    let regs_ptr = unsafe { (*fp).regs };
    let budget = vm.state.fuel_budget_left;
    let prev_entry_fp = vm.state.entry_fp;
    let deopt_ip = unsafe { code_ptr.add(deopt_pc as usize) };
    vm.state.entry_fp = fp;
    vm.state.fp = fp;
    vm.state.cur_ip = deopt_ip;
    vm.state.status = DISPATCH_OK;
    let cage_ptr = vm.state.cage_base;
    let status = unsafe { vm.enter_c_dispatch(deopt_ip, regs_ptr, cage_ptr, ics_ptr, budget) };
    vm.state.entry_fp = prev_entry_fp;
    if status == DISPATCH_OK && !out_ret.is_null() {
        unsafe { *out_ret = vm.state.return_val.raw() };
    }
    // Hot-deopt adaptive recompile / eviction (`LLP 0030.000` §2.3):
    // Evict stale JIT code after 8 speculation deopts (NEVER on fuel/budget pause or throw!),
    // recording the deopting `bc_pc` so recompile de-speculates specifically that site!
    #[cfg(feature = "jit")]
    if reason == crate::jit_exit::JIT_EXIT_REASON_SPEC_GUARD
        && status != DISPATCH_BUDGET
        && status != DISPATCH_THROW
        && status != DISPATCH_OOM
    {
        let mod_id = vm.active_module;
        // Record any same-module closure parameters on `fp->regs[0..argc]` BEFORE eviction so
        // 2-way polymorphic callback callers (e.g. `RBush.quickselect` `compareMinX`/`compareMinY`)
        // capture BOTH observed comparator `fn_id`s on recompile (`LLP 0030.003` §2.1.4)!
        let mut obs_param_cls: Vec<(u8, u32)> = Vec::new();
        let argc = (unsafe { (*fp).argc } as usize).min(8);
        let cage = vm.heap.cage_base();
        let cl_len = vm.heap.cage_len();
        if !regs_ptr.is_null() {
            for r in 0..argc {
                let v = unsafe { *regs_ptr.add(r) };
                if (v & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_OBJECT {
                    let off = (v as u32) as usize;
                    if off != 0 && off + 24 <= cl_len {
                        let h = unsafe { *(cage.add(off) as *const ibex_heap::CellHeader) };
                        let cmod = unsafe { *(cage.add(off + 20) as *const u32) };
                        if h.kind() == Some(ibex_heap::CellKind::Closure) && cmod == mod_id {
                            obs_param_cls.push((r as u8, h.extra));
                        }
                    }
                }
            }
        }
        let ptrs = if let Some(m) = vm.modules.get_mut(mod_id as usize)
            && (fn_id as usize) < m.jit_fns.len()
        {
            // Retire any active OSR entry for `fn_id` immediately on first speculation deopt so
            // a deopting OSR loop can NEVER self-reenter on the next budget refill (`LLP 0030.003` §2.3.1)!
            for entry in &mut m.jit_osr_fns {
                if entry.0 == fn_id && entry.2.is_some() {
                    entry.2 = None;
                }
            }
            if m.jit_fns[fn_id as usize].is_some() {
                if let Some(poly) = m.jit_param_poly2.get_mut(fn_id as usize) {
                    for &(pr, cfid) in &obs_param_cls {
                        if poly.len() < 8 && !poly.contains(&(pr, cfid)) {
                            poly.push((pr, cfid));
                        }
                    }
                }
                if let Some(pcs) = m.jit_despec_pcs.get_mut(fn_id as usize)
                    && pcs.len() < 8
                    && !pcs.contains(&deopt_pc)
                {
                    pcs.push(deopt_pc);
                }
                let hc = m.jit_hotness[fn_id as usize];
                if hc > 0xFFF7 {
                    m.jit_hotness[fn_id as usize] = hc - 1;
                    None
                } else {
                    m.jit_fns[fn_id as usize] = None;
                    let prev_ev = m.jit_evictions.get(fn_id as usize).copied().unwrap_or(2);
                    if let Some(e) = m.jit_evictions.get_mut(fn_id as usize) {
                        *e = e.saturating_add(1);
                    }
                    m.jit_hotness[fn_id as usize] = if prev_ev == 0 { 8 } else { u16::MAX };
                    Some((m.jit_fns.as_mut_ptr(), m.jit_hotness.as_mut_ptr()))
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((fp_ptr, hp_ptr)) = ptrs {
            vm.state.jit_fns = fp_ptr;
            vm.state.jit_hotness = hp_ptr;
        }
    }
    status
}

/// Exception-handler trampoline for JIT-compiled frames with `exc_count > 0` (`try/catch`, `for..of` finally).
///
/// Called ONLY when an exception (`vm->status == DISPATCH_THROW`) was raised inside a compiled
/// frame AFTER all live bytecode registers at `throw_pc` were materialized into `fp->regs`.
/// Looks up an enclosing handler for `(fp->fn_id, throw_pc)`:
/// - If NO handler covers `throw_pc`: leaves `vm->status == DISPATCH_THROW` and returns `DISPATCH_THROW`
///   so the caller unwinds normally.
/// - If a handler covers `throw_pc`: stores `vm->exception` into `fp->regs[h.exc_reg]`, resets
///   `vm->status = DISPATCH_OK`, and resumes `fp` in `dispatch.c` at `h.handler_pc`!
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jit_throw_to_interp(
    state: *mut VmState,
    fp: *mut CallFrame,
    throw_pc: u32,
    out_ret: *mut u64,
) -> i32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let fn_id = unsafe { (*fp).fn_id };
    let Some(h) = vm.lookup_exception_handler(fn_id, throw_pc) else {
        return DISPATCH_THROW;
    };
    let code_ptr = match vm.ensure_verified(fn_id) {
        Ok(p) => p,
        Err(_) => {
            vm.state.status = DISPATCH_VERIFY_ERR;
            return DISPATCH_VERIFY_ERR;
        }
    };
    let exc_val = vm.state.exception;
    let regs_ptr = unsafe { (*fp).regs };
    unsafe { *regs_ptr.add(h.exc_reg as usize) = exc_val.raw() };
    let ics_ptr = unsafe { (*vm.state.funcs.add(fn_id as usize)).ics };
    let mut budget = vm.state.fuel_budget_left;
    let prev_entry_fp = vm.state.entry_fp;
    let handler_ip = unsafe { code_ptr.add(h.handler_pc as usize) };
    vm.state.entry_fp = fp;
    vm.state.fp = fp;
    vm.state.cur_ip = handler_ip;
    vm.state.status = DISPATCH_OK;
    // Match `dispatch.c` `L_handle_throw` exact fuel parity: every exception handler transition
    // consumes 1 fuel tick (refilling via `ibex_slow_budget` if `budget <= 1`, pausing cleanly on 0!).
    if budget <= 1 {
        vm.state.fuel_budget_left = 0;
        budget = unsafe { crate::slow::ibex_slow_budget(state) };
        if budget == 0 {
            vm.state.paused_regs = regs_ptr;
            vm.state.paused_ics = ics_ptr;
            vm.state.fuel_budget_left = 0;
            vm.state.entry_fp = prev_entry_fp;
            return vm.state.status;
        }
    } else {
        budget -= 1;
    }
    vm.state.fuel_budget_left = budget;
    let cage_ptr = vm.state.cage_base;
    let status = unsafe { vm.enter_c_dispatch(handler_ip, regs_ptr, cage_ptr, ics_ptr, budget) };
    vm.state.entry_fp = prev_entry_fp;
    if status == DISPATCH_OK && !out_ret.is_null() {
        unsafe { *out_ret = vm.state.return_val.raw() };
    }
    status
}

/// Cold runtime JIT hotness trigger called from `dispatch.c` when a function's `u16` hotness
/// counter reaches zero (`#ifdef IBEX_JIT` only).
///
/// Never throws or mutates `fp->regs`; returns the newly compiled `IbexAotFn` or `NULL` (in which
/// case `dispatch.c` continues interpreting normally and disables further attempts for `fn_id`).
#[cfg(feature = "jit")]
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_slow_jit_compile(
    state: *mut VmState,
    fn_id: u32,
) -> Option<IbexAotFn> {
    let mut vm_guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut Vm = &mut vm_guard;
    let mod_id = vm.active_module;
    let mut hook = vm.jit_compile_hook.take()?;
    let compiled = hook(vm, mod_id, fn_id);
    vm.jit_compile_hook = Some(hook);
    if let Some(f) = compiled {
        if let Some(m) = vm.modules.get_mut(mod_id as usize)
            && (fn_id as usize) < m.jit_fns.len()
        {
            m.jit_fns[fn_id as usize] = Some(f);
            m.jit_hotness[fn_id as usize] = u16::MAX;
            if vm.active_module == mod_id {
                vm.state.jit_fns = m.jit_fns.as_mut_ptr();
                vm.state.jit_hotness = m.jit_hotness.as_mut_ptr();
            }
        }
    } else if let Some(m) = vm.modules.get_mut(mod_id as usize)
        && (fn_id as usize) < m.jit_hotness.len()
    {
        // Permanently mark uncompilable / over-cap so we never re-enter slow compile on hot loops.
        m.jit_hotness[fn_id as usize] = u16::MAX;
    }
    compiled
}

/// Selective same-frame loop-header OSR lookup/compile hook called ONLY from `dispatch.c`
/// `L_refill_budget` on taken backward jumps after `ibex_slow_budget > 0` (`LLP 0030.003` §2.3).
///
/// Enforces all Pass 2 safety invariants:
/// - Returns `None` if `vm->jit_depth >= AOT_MAX_DEPTH`, `osr_pc == 0`, or `(int32_t)fp->mod_id < 0`
///   (constructor frame).
/// - Once `(fn_id, osr_pc)` is recorded as `None` (declined OR retired on first speculation deopt),
///   returns `None` in O(1) without re-compiling or self-reentering!
#[cfg(feature = "jit")]
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_slow_jit_osr(
    state: *mut VmState,
    fp: *mut CallFrame,
    osr_pc: u32,
) -> Option<IbexAotFn> {
    if osr_pc == 0 || fp.is_null() {
        return None;
    }
    let mut vm_guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut Vm = &mut vm_guard;
    if vm.state.jit_depth >= crate::abi::AOT_MAX_DEPTH {
        return None;
    }
    let fn_id = unsafe { (*fp).fn_id };
    let mod_id_raw = unsafe { (*fp).mod_id };
    if (mod_id_raw as i32) < 0 || mod_id_raw != vm.active_module {
        return None;
    }
    let mod_id = vm.active_module;
    if let Some(m) = vm.modules.get(mod_id as usize) {
        // Don't OSR-compile a function that is already entry-compiled (or just waiting for its hotness
        // countdown to finish its 2nd call) — OSR is strictly for cold-entry / 1-call hot-loop functions!
        if (fn_id as usize) < m.jit_fns.len() && m.jit_fns[fn_id as usize].is_some() {
            return None;
        }
        if let Some(&(_, _, cached)) = m
            .jit_osr_fns
            .iter()
            .find(|&&(fid, pc, _)| fid == fn_id && pc == osr_pc)
        {
            return cached;
        }
    }
    let mut hook = vm.jit_osr_hook.take()?;
    let compiled = hook(vm, mod_id, fn_id, osr_pc);
    vm.jit_osr_hook = Some(hook);
    if let Some(m) = vm.modules.get_mut(mod_id as usize) {
        m.jit_osr_fns.push((fn_id, osr_pc, compiled));
    }
    compiled
}

unsafe extern "C" {
    fn ibex_aot_compact_get_by_id(
        vm: *const VmState,
        cage: *const u8,
        ov: u64,
        atom_id: u16,
        pic: *const crate::abi::Pic4,
        out_val: *mut u64,
    ) -> i32;
    fn ibex_aot_compact_put_by_id(
        vm: *mut VmState,
        cage: *mut u8,
        ov: u64,
        val: u64,
        atom_id: u32,
        pic: *const crate::abi::Pic4,
    ) -> i32;
    fn ibex_aot_compact_get_by_val(
        vm: *const VmState,
        cage: *const u8,
        ov: u64,
        kv: u64,
        out_val: *mut u64,
    ) -> i32;
    fn ibex_aot_compact_put_by_val(
        vm: *mut VmState,
        cage: *mut u8,
        ov: u64,
        kv: u64,
        vv: u64,
    ) -> i32;
    fn ibex_aot_compact_call_reg_noleaf(
        vm: *mut VmState,
        fp: *mut CallFrame,
        fm: *mut crate::abi::FuncExecMeta,
        pc: u32,
        post_pc: u32,
        cv: u64,
        tv: u64,
        a0: u64,
        a1: u64,
        argc: u32,
        dst: u8,
        out_ret: *mut u64,
    ) -> i32;
    fn ibex_aot_compact_call_noleaf(
        vm: *mut VmState,
        fp: *mut CallFrame,
        fm: *mut crate::abi::FuncExecMeta,
        pc: u32,
        post_pc: u32,
        cv: u64,
        tv: u64,
        args: *const u64,
        argc: u32,
        dst: u8,
        out_ret: *mut u64,
    ) -> i32;
    fn ibex_aot_compact_construct(
        vm: *mut VmState,
        fp: *mut CallFrame,
        fm: *mut crate::abi::FuncExecMeta,
        pc: u32,
        post_pc: u32,
        cv: u64,
        args: *const u64,
        argc: u32,
        dst: u8,
        out_ret: *mut u64,
    ) -> i32;
    fn ibex_try_call_native_fast(
        vm: *mut VmState,
        cage: *mut u8,
        bid: u32,
        this_val: u64,
        args: *const u64,
        argc: u32,
        out_res: *mut u64,
    ) -> i32;
    fn ibex_try_add_str_fast(
        vm: *mut VmState,
        cage: *mut u8,
        a: u64,
        b: u64,
        out_val: *mut u64,
    ) -> i32;
    fn ibex_jit_iter_open(vm: *mut VmState, src: u64, out_iter: *mut u64) -> i32;
    fn ibex_jit_iter_next(
        vm: *mut VmState,
        iter_v: u64,
        next_v: u64,
        out_val: *mut u64,
    ) -> i32;
    fn ibex_jit_iter_close(vm: *mut VmState, iter_v: u64, flags: u32) -> i32;
    fn ibex_jit_instanceof(vm: *mut VmState, lhs: u64, rhs: u64) -> u32;
    fn ibex_jit_in(vm: *mut VmState, key: u64, obj: u64) -> u32;
    fn ibex_jit_strict_eq(vm: *mut VmState, a: u64, b: u64) -> u32;
    fn ibex_jit_get_length(vm: *mut VmState, ov: u64) -> u64;
    fn ibex_jit_array_push(vm: *mut VmState, arr_v: u64, val_v: u64) -> i32;
    fn ibex_jit_call_builtin(vm: *mut VmState, bid: u32, args: *const u64, argc: u32) -> u64;
    fn ibex_jit_define_own(vm: *mut VmState, obj: u64, key: u64, val: u64, flags: u32);
    fn ibex_aot_compact_get_id_slow(
        vm: *mut VmState,
        fp: *mut CallFrame,
        fm: *mut crate::abi::FuncExecMeta,
        pc: u32,
        post_pc: u32,
        ov: u64,
        atom: u16,
        pic: *mut crate::abi::Pic4,
        dst: u8,
        gk: i32,
        io_cr: *mut u64,
    ) -> i32;
    fn ibex_aot_enter_interp_prepared(
        vm: *mut VmState,
        nxt: *mut CallFrame,
        cfm: *mut crate::abi::FuncExecMeta,
        out_ret: *mut u64,
    ) -> i32;
}

/// Static immutable helper-pointer table bound into `VmState::jit_helpers` so compiled machine
/// code calls runtime slow paths indirectly via `[vm + OFF_JIT_HELPERS]` (position-independent).
pub fn jit_helper_table() -> *const *const core::ffi::c_void {
    use crate::slow;
    #[repr(transparent)]
    struct SyncPtr(*const core::ffi::c_void);
    unsafe impl Sync for SyncPtr {}
    static TABLE: [SyncPtr; JIT_HELPER_COUNT] = [
        SyncPtr(ibex_jit_deopt_to_interp as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_budget as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_throw as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_stack_overflow as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_write_barrier as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_box_double as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_add as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_num_binop as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_num_unop as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_to_number as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_to_bool as *const core::ffi::c_void),
        SyncPtr(ibex_jit_strict_eq as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_abstract_eq as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_lt as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_le as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_gt as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_ge as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_typeof as *const core::ffi::c_void),
        SyncPtr(ibex_jit_instanceof as *const core::ffi::c_void),
        SyncPtr(ibex_jit_in as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_load_str as *const core::ffi::c_void),
        SyncPtr(ibex_jit_get_length as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_get_by_id as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_get_global_by_id as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_put_by_id as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_get_by_val as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_put_by_val as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_object as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_object_buf as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_array as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_array_buf as *const core::ffi::c_void),
        SyncPtr(ibex_jit_array_push as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_closure as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_closure1 as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_new_cell as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_store_cell as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_call_native as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_construct as *const core::ffi::c_void),
        SyncPtr(ibex_jit_call_builtin as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_verify_fn as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_get_by_id as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_put_by_id as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_get_by_val as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_put_by_val as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_call_reg_noleaf as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_call_noleaf as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_construct as *const core::ffi::c_void),
        SyncPtr(ibex_try_call_native_fast as *const core::ffi::c_void),
        SyncPtr(slow::ibex_slow_put_own_slot as *const core::ffi::c_void),
        SyncPtr(ibex_try_add_str_fast as *const core::ffi::c_void),
        SyncPtr(ibex_jit_throw_to_interp as *const core::ffi::c_void),
        SyncPtr(ibex_jit_iter_open as *const core::ffi::c_void),
        SyncPtr(ibex_jit_iter_next as *const core::ffi::c_void),
        SyncPtr(ibex_jit_iter_close as *const core::ffi::c_void),
        SyncPtr(ibex_jit_define_own as *const core::ffi::c_void),
        SyncPtr(ibex_aot_compact_get_id_slow as *const core::ffi::c_void),
        SyncPtr(ibex_aot_enter_interp_prepared as *const core::ffi::c_void),
        SyncPtr(crate::jit_exit::ibex_jit_handle_exit as *const core::ffi::c_void),
    ];
    TABLE.as_ptr() as *const *const core::ffi::c_void
}

/// Ensure the demand-allocated `jit_root_stack` is allocated and wired into `VmState`.
pub fn ensure_jit_root_stack(vm: &mut Vm) {
    if vm.roots.jit_root_stack.is_empty() {
        let mut stack: Box<[Value]> =
            vec![Value::UNDEFINED; DEFAULT_JIT_ROOT_STACK_LEN].into_boxed_slice();
        let base = stack.as_mut_ptr() as *mut u64;
        let end = unsafe { base.add(stack.len()) };
        vm.state.jit_root_sp = base;
        vm.state.jit_root_end = end;
        vm.roots.jit_root_stack = stack;
    }
}

/// Validate `DISPATCH_BUDGET`/`DISPATCH_OOM`/`DISPATCH_THROW` constants match `jit_rt` expectations.
const _: () = {
    assert!(DISPATCH_OK == 0);
    assert!(DISPATCH_THROW == 1);
    assert!(DISPATCH_OOM == 2);
    assert!(DISPATCH_BUDGET == 3);
};
