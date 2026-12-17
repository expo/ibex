//! AOT module registration, content-hash verification, and standalone `ibex_aot_main` runtime entry.
//!
//! @ref LLP 0004#settled-decisions-post-blind-panel — AOT module hash verification & standalone entry

use crate::abi::{
    DISPATCH_OK, DISPATCH_THROW, DISPATCH_VERIFY_ERR, IBEX_AOT_ABI_VERSION, IbexAotFn, VmState,
};
use crate::vm::{RunOutcome, Vm, VmConfig, VmError};
use ibex_heap::{CellHeader, CellKind, ClosureCell};
use ibex_value::{HeapPtr32, Value};

/// Deterministic 64-bit FNV-1a content hash of an `.ibc` module byte slice.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Vm {
    /// Bind AOT-compiled native function pointers to the currently loaded `.ibc` module after
    /// verifying ABI version, FNV-1a 64-bit `.ibc` content hash, and function table length.
    /// Also eagerly ensures each registered function's bytecode pointer is verified and populated
    /// so OSR exits (`DISPATCH_BUDGET`) and exception unwinding always have valid `fm->code`.
    pub fn register_aot_functions(
        &mut self,
        expected_hash: u64,
        abi_version: u32,
        fns: &[Option<IbexAotFn>],
    ) -> Result<(), String> {
        if abi_version != IBEX_AOT_ABI_VERSION {
            return Err(format!(
                "AOT ABI version mismatch: expected {IBEX_AOT_ABI_VERSION}, got {abi_version}"
            ));
        }
        let (actual_hash, num_funcs) = {
            let m = self
                .current_module()
                .ok_or_else(|| "no module loaded before register_aot_functions".to_owned())?;
            (fnv1a64(&m.bytes), m.funcs.len())
        };
        if actual_hash != expected_hash {
            return Err(format!(
                "AOT module hash mismatch: expected 0x{expected_hash:016x}, got 0x{actual_hash:016x}"
            ));
        }
        if fns.len() != num_funcs {
            return Err(format!(
                "AOT function count mismatch: expected {num_funcs}, got {}",
                fns.len()
            ));
        }
        for (idx, &f) in fns.iter().enumerate() {
            if f.is_some() {
                self.ensure_verified(idx as u32)
                    .map_err(|e| format!("failed to verify fn#{idx}: {e}"))?;
            }
        }
        let m = self.current_module_mut().unwrap();
        for (idx, &f) in fns.iter().enumerate() {
            m.funcs[idx].aot_fn = f;
        }
        Ok(())
    }

    /// Bind AOT functions for a compile-time-verified embedded `.ibc` payload whose `abi_version`
    /// and `fnv1a64` content hash match. Marks the loaded module `preverified = true`, which skips
    /// CFG bytecode verification for **all** functions in the module (both AOT-compiled and
    /// interpreter-dispatched functions).
    ///
    /// # Safety
    /// The caller must guarantee that:
    /// 1. The loaded `.ibc` bytes authenticated by `expected_hash` already passed full whole-module
    ///    bytecode verification (`ibex_bc::verify`) at build time.
    /// 2. Every `Some(fn_ptr)` entry in `fns` was emitted by `ibex-aot` for that exact `.ibc`
    ///    module and ABI version.
    pub unsafe fn register_aot_functions_preverified(
        &mut self,
        expected_hash: u64,
        abi_version: u32,
        fns: &[Option<IbexAotFn>],
    ) -> Result<(), String> {
        if abi_version != IBEX_AOT_ABI_VERSION {
            return Err(format!(
                "AOT ABI version mismatch: expected {IBEX_AOT_ABI_VERSION}, got {abi_version}"
            ));
        }
        let (actual_hash, num_funcs) = {
            let m = self
                .current_module()
                .ok_or_else(|| "no module loaded before register_aot_functions".to_owned())?;
            (fnv1a64(&m.bytes), m.funcs.len())
        };
        if actual_hash != expected_hash {
            return Err(format!(
                "AOT module hash mismatch: expected 0x{expected_hash:016x}, got 0x{actual_hash:016x}"
            ));
        }
        if fns.len() != num_funcs {
            return Err(format!(
                "AOT function count mismatch: expected {num_funcs}, got {}",
                fns.len()
            ));
        }
        if let Some(m) = self.current_module_mut() {
            m.preverified = true;
        }
        for (idx, &f) in fns.iter().enumerate() {
            if let Some(aot_fn) = f {
                self.bind_preverified_aot_func(idx as u32, aot_fn)?;
            }
        }
        Ok(())
    }

    /// Execute the entry function of an already-loaded module (with optional AOT functions bound)
    /// using resumable fuel stepping.
    pub fn run_loaded_module_stepped(&mut self) -> Result<RunOutcome, VmError> {
        let mod_id = self.active_module;
        let entry_fn = self
            .current_module()
            .ok_or_else(|| VmError::Internal("no module loaded".into()))?
            .entry_func;
        let code_ptr = self.ensure_verified_in(mod_id, entry_fn)?;
        let cl_ptr = self
            .alloc_gc(ibex_heap::closure_size(0))
            .map_err(|_| VmError::OutOfMemory)?;
        unsafe {
            let cl = self.heap.ptr_to_raw(cl_ptr) as *mut ClosureCell;
            (*cl).header = CellHeader::new(CellKind::Closure, 0, 0, entry_fn);
            (*cl).proto = self.roots.intrinsics.function_proto;
            (*cl).instance_shape = 0;
            (*cl).props = HeapPtr32::NULL;
            (*cl).module_id = mod_id;
        }
        let closure_val = Value::from_object(cl_ptr);
        let this_val = Value::from_object(self.roots.intrinsics.global_obj);
        match self
            .enter_closure_inner(mod_id, entry_fn, code_ptr, closure_val, this_val, &[], true)
            .map_err(|e| self.report_thrown(e))?
        {
            RunOutcome::OutOfFuel => {
                self.state.pad0 = crate::fuel::TURN_PAUSED_MODULE;
                Ok(RunOutcome::OutOfFuel)
            }
            // @ref LLP 0031.007#charge — queued jobs and outstanding debt use the
            // same resumable checkpoint as bytecode entered through run_module_stepped.
            RunOutcome::Completed(res)
                if self.has_pending_microtasks()
                    || (self.pause_pending && self.nested_overdraw_used > 0) =>
            {
                self.begin_drain_phase(res)
            }
            RunOutcome::Completed(res) => {
                let saved = self.push_root(res);
                self.drain_microtasks()?;
                let final_res = self.root_at(saved);
                self.pop_roots(saved);
                Ok(RunOutcome::Completed(final_res))
            }
        }
    }

    /// Convenience helper: load module, bind AOT functions, and run to completion.
    pub fn run_aot_module(
        &mut self,
        ibc_bytes: Vec<u8>,
        expected_hash: u64,
        abi_version: u32,
        fns: &[Option<IbexAotFn>],
    ) -> Result<Value, VmError> {
        self.load_module(ibc_bytes)?;
        self.run_loaded_aot(expected_hash, abi_version, fns)
    }

    /// @ref LLP 0019.003#6-source-loader — make packaged function text available
    /// before the first call without installing the live module loader.
    #[cfg(feature = "host-source-text")]
    pub fn run_aot_source_module(
        &mut self,
        ibc_bytes: Vec<u8>,
        files: Vec<crate::modules_rt::FunctionSourceFile>,
        expected_hash: u64,
        abi_version: u32,
        fns: &[Option<IbexAotFn>],
    ) -> Result<Value, VmError> {
        self.load_module(ibc_bytes)?;
        self.current_module_mut()
            .ok_or_else(|| VmError::Internal("no loaded AOT module".into()))?
            .source_files = files;
        self.run_loaded_aot(expected_hash, abi_version, fns)
    }

    fn run_loaded_aot(
        &mut self,
        expected_hash: u64,
        abi_version: u32,
        fns: &[Option<IbexAotFn>],
    ) -> Result<Value, VmError> {
        self.register_aot_functions(expected_hash, abi_version, fns)
            .map_err(VmError::Verify)?;
        self.run_module_once(Self::run_loaded_module_stepped)
    }
}

struct AotCliArgs {
    print_result: bool,
    print_fuel: bool,
    print_stats: bool,
    step_fuel: Option<u64>,
    cfg: VmConfig,
}

/// @ref LLP 0004#android-standalone-arguments — Android native packages start in C.
#[cfg(target_os = "android")]
fn android_cli_args() -> std::io::Result<Vec<String>> {
    // Rust hosts initialize std's argv. Generated C and SSA entry points can
    // reach the static runtime without that startup hook.
    let mut args = std::env::args_os();
    if args.next().is_some() {
        return args
            .map(|arg| {
                arg.into_string().map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "non-UTF-8 argument")
                })
            })
            .collect();
    }
    decode_android_cmdline(&std::fs::read("/proc/self/cmdline")?)
}

#[cfg(any(test, target_os = "android"))]
fn decode_android_cmdline(bytes: &[u8]) -> std::io::Result<Vec<String>> {
    let bytes = bytes.strip_suffix(&[0]).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "unterminated process arguments",
        )
    })?;
    bytes
        .split(|&b| b == 0)
        .skip(1)
        .map(|arg| {
            std::str::from_utf8(arg)
                .map(str::to_owned)
                .map_err(std::io::Error::other)
        })
        .collect()
}

fn parse_aot_cli_args(args: &[String]) -> Result<AotCliArgs, String> {
    let mut print_result = false;
    let mut print_fuel = false;
    let mut print_stats = false;
    let mut step_fuel: Option<u64> = None;
    let mut cfg = VmConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--print-result" => print_result = true,
            "--print-fuel" => print_fuel = true,
            "--no-lockdown" => cfg.lockdown = false,
            "--stats" => print_stats = true,
            "--fuel" => {
                i += 1;
                let Some(raw) = args.get(i) else {
                    return Err("--fuel requires a non-negative integer".to_owned());
                };
                cfg.fuel_budget = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --fuel value '{raw}'"))?;
            }
            "--step-fuel" => {
                i += 1;
                let Some(raw) = args.get(i) else {
                    return Err("--step-fuel requires a positive integer (> 0)".to_owned());
                };
                let f = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --step-fuel value '{raw}'"))?;
                if f == 0 {
                    return Err("--step-fuel must be a positive integer (> 0)".to_owned());
                }
                step_fuel = Some(f);
                cfg.fuel_budget = f;
            }
            "--max-heap-mb" => {
                i += 1;
                let Some(raw) = args.get(i) else {
                    return Err("--max-heap-mb requires an integer in 1..=2047".to_owned());
                };
                let mb = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --max-heap-mb value '{raw}'"))?;
                if !(1..=2047).contains(&mb) {
                    return Err(format!("--max-heap-mb must be in 1..=2047, got {mb}"));
                }
                cfg.max_heap_bytes = mb.saturating_mul(1024 * 1024);
            }
            a if a.starts_with("--max-heap-mb=") => {
                let raw = &a["--max-heap-mb=".len()..];
                let mb = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --max-heap-mb value '{raw}'"))?;
                if !(1..=2047).contains(&mb) {
                    return Err(format!("--max-heap-mb must be in 1..=2047, got {mb}"));
                }
                cfg.max_heap_bytes = mb.saturating_mul(1024 * 1024);
            }
            _ => {}
        }
        i += 1;
    }
    Ok(AotCliArgs {
        print_result,
        print_fuel,
        print_stats,
        step_fuel,
        cfg,
    })
}

/// Standalone C-ABI entry point linked into AOT-compiled native binaries (full ES2024).
/// Supports `--print-result`, `--print-fuel`, `--fuel <N>`, `--step-fuel <N>`, `--no-lockdown`, `--stats` CLI flags.
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn ibex_aot_main(
    ibc_ptr: *const u8,
    ibc_len: usize,
    expected_hash: u64,
    abi_version: u32,
    fns_ptr: *const Option<IbexAotFn>,
    num_fns: usize,
) -> i32 {
    unsafe {
        aot_main_impl(
            ibc_ptr,
            ibc_len,
            expected_hash,
            abi_version,
            fns_ptr,
            num_fns,
            core::ptr::null(),
            &[],
            crate::subsystems::SubsystemHooks::all(),
            ibex_heap::GcProfile::Throughput,
            true,
        )
    }
}

/// [`ibex_aot_main`] for a program whose constructors make instances with room for at least
/// `caps[f]` fields from the start, so compiled code finds them all in the object itself.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_main_whole(
    ibc_ptr: *const u8,
    ibc_len: usize,
    expected_hash: u64,
    abi_version: u32,
    fns_ptr: *const Option<IbexAotFn>,
    num_fns: usize,
    caps: *const u8,
) -> i32 {
    // SAFETY: the generated table has one entry per function and lives throughout main.
    let caps = unsafe { core::slice::from_raw_parts(caps, num_fns) };
    unsafe {
        aot_main_impl(
            ibc_ptr, ibc_len, expected_hash, abi_version, fns_ptr, num_fns,
            core::ptr::null(), caps, crate::subsystems::SubsystemHooks::all(),
            ibex_heap::GcProfile::Throughput, true,
        )
    }
}

fn set_ctor_caps(vm: &mut Vm, caps: &[u8]) {
    let m = vm.active_module as usize;
    for (f, &cap) in vm.modules[m].funcs.iter_mut().zip(caps) {
        f.ctor_inline_cap = f.ctor_inline_cap.max(cap);
    }
}

/// Standalone C-ABI entry point for Arm A `--aot=ssa` binaries carrying a shared VM stub table
/// (`ibex_ssa_stubs`, `LLP 0032.001` §2.3) installed into `VmState::jit_stubs`.
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn ibex_aot_main_ssa(
    ibc_ptr: *const u8,
    ibc_len: usize,
    expected_hash: u64,
    abi_version: u32,
    fns_ptr: *const Option<IbexAotFn>,
    num_fns: usize,
    stubs_ptr: *const *const core::ffi::c_void,
) -> i32 {
    unsafe {
        aot_main_impl(
            ibc_ptr,
            ibc_len,
            expected_hash,
            abi_version,
            fns_ptr,
            num_fns,
            stubs_ptr,
            &[],
            crate::subsystems::SubsystemHooks::all(),
            ibex_heap::GcProfile::Throughput,
            true,
        )
    }
}

/// Trimmed C-ABI entry point linked into `--aot-size` native binaries with an explicit
/// [`crate::subsystems::SubsystemHooks`] table so `ld -dead_strip` / `--gc-sections` drops
/// unreachable ES2024 subsystems from a single `libibex_aot_rt.a`. Size builds also use the compact GC profile.
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn ibex_aot_main_trimmed(
    ibc_ptr: *const u8,
    ibc_len: usize,
    expected_hash: u64,
    abi_version: u32,
    fns_ptr: *const Option<IbexAotFn>,
    num_fns: usize,
    hooks_ptr: *const crate::subsystems::SubsystemHooks,
) -> i32 {
    let hooks = if hooks_ptr.is_null() {
        crate::subsystems::SubsystemHooks::none()
    } else {
        unsafe { *hooks_ptr }
    };
    unsafe {
        aot_main_impl(
            ibc_ptr,
            ibc_len,
            expected_hash,
            abi_version,
            fns_ptr,
            num_fns,
            core::ptr::null(),
            &[],
            hooks,
            ibex_heap::GcProfile::Compact,
            false,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn aot_main_impl(
    ibc_ptr: *const u8,
    ibc_len: usize,
    expected_hash: u64,
    abi_version: u32,
    fns_ptr: *const Option<IbexAotFn>,
    num_fns: usize,
    stubs_ptr: *const *const core::ffi::c_void,
    caps: &[u8],
    subsystems: crate::subsystems::SubsystemHooks,
    gc_profile: ibex_heap::GcProfile,
    include_stats: bool,
) -> i32 {
    if ibc_ptr.is_null() || ibc_len == 0 {
        eprintln!("ibex3-aot: empty embedded .ibc module");
        return 1;
    }
    let ibc_bytes = unsafe { core::slice::from_raw_parts(ibc_ptr, ibc_len) }.to_vec();
    let fns: &[Option<IbexAotFn>] = if fns_ptr.is_null() || num_fns == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(fns_ptr, num_fns) }
    };

    #[cfg(target_os = "android")]
    let raw_args = match android_cli_args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("ibex3-aot: cannot read process arguments: {error}");
            return 2;
        }
    };
    #[cfg(not(target_os = "android"))]
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let mut cli = match parse_aot_cli_args(&raw_args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ibex3-aot: {e}");
            return 1;
        }
    };

    cli.cfg.gc_profile = gc_profile;
    let mut vm = match Vm::new_with_subsystems(cli.cfg, subsystems) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ibex3-aot: failed to initialize VM: {e}");
            return 1;
        }
    };
    // Ensure VM-owned `jit_root_stack` is allocated so Arm A `--aot=ssa` native code
    // has its dedicated GC root stack ready from frame 0 (`LLP 0029` §3.1).
    crate::jit_rt::ensure_jit_root_stack(&mut vm);
    if !stubs_ptr.is_null() {
        vm.state.jit_stubs = stubs_ptr;
    }

    let run_res = if let Some(slice) = cli.step_fuel {
        let mut pauses = 0u64;
        let res = (|| -> Result<Value, VmError> {
            if slice == 0 {
                return Err(VmError::Verify(
                    "--step-fuel must be a positive integer (> 0)".into(),
                ));
            }
            vm.load_module(ibc_bytes)?;
            vm.register_aot_functions(expected_hash, abi_version, fns)
                .map_err(VmError::Verify)?;
            set_ctor_caps(&mut vm, caps);
            let mut outcome = vm.run_loaded_module_stepped()?;
            while matches!(outcome, RunOutcome::OutOfFuel) {
                pauses += 1;
                outcome = vm.resume_with_fuel(slice)?;
            }
            match outcome {
                RunOutcome::Completed(v) => Ok(v),
                RunOutcome::OutOfFuel => Err(VmError::BudgetExceeded),
            }
        })();
        if cli.print_fuel {
            eprintln!("pauses={pauses}");
        }
        res
    } else {
        (|| -> Result<Value, VmError> {
            vm.load_module(ibc_bytes)?;
            // SAFETY: standalone AOT binary embeds `.ibc` bytes verified at compile time alongside
            // their matching `expected_hash`, `abi_version`, and generated AOT function table.
            unsafe { vm.register_aot_functions_preverified(expected_hash, abi_version, fns) }
                .map_err(VmError::Verify)?;
            set_ctor_caps(&mut vm, caps);
            vm.run_module_once(Vm::run_loaded_module_stepped)
        })()
    };

    match run_res {
        Ok(val) => {
            if cli.print_result {
                println!("{}", vm.format_value(val));
            }
            if cli.print_fuel {
                eprintln!("fuel_spent={}", vm.fuel_spent());
            }
            if include_stats && cli.print_stats {
                let gc = vm.heap_stats();
                eprintln!(
                    "stats: minor_gcs={} major_gcs={} slow_get={} slow_put={} slow_new_obj={} slow_call={} slow_budget={} slow_get_val={} slow_put_val={} slow_construct={} slow_builtin={} slow_add={} minor_gc_total_us={} major_gc_total_us={}",
                    vm.heap.minor_gcs,
                    vm.heap.major_gcs,
                    vm.slow_get_by_id_cnt,
                    vm.slow_put_by_id_cnt,
                    vm.slow_new_obj_cnt,
                    vm.slow_call_cnt,
                    vm.slow_budget_cnt,
                    vm.slow_stats.get_by_val,
                    vm.slow_stats.put_by_val,
                    vm.slow_stats.construct,
                    vm.slow_stats.call_builtin,
                    vm.slow_stats.add,
                    gc.minor_gc_total_us,
                    gc.major_gc_total_us,
                );
                let detail = vm.format_slow_stats_detail();
                if !detail.is_empty() {
                    eprint!("{detail}");
                }
            }
            0
        }
        Err(e) => {
            eprintln!("ibex3-aot: {e}");
            1
        }
    }
}

/// Single-frame exception handler lookup for AOT-compiled frames.
/// Returns the matching `handler_pc` and writes `exc_reg` into `out_exc_reg`, or `u32::MAX`
/// if no handler in `fn_id` covers `bc_pc`. Never allocates or triggers GC.
///
/// @ref LLP 0004#settled-decisions-post-blind-panel — single-frame AOT exception lookup
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_slow_find_handler_in_frame(
    state: *mut VmState,
    fn_id: u32,
    bc_pc: u32,
    out_exc_reg: *mut u32,
) -> u32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    if let Some(h) = vm.lookup_exception_handler(fn_id, bc_pc) {
        if !out_exc_reg.is_null() {
            unsafe { *out_exc_reg = h.exc_reg as u32 };
        }
        vm.state.status = DISPATCH_OK;
        return h.handler_pc;
    }
    u32::MAX
}

/// Allocate and install a `RangeError` for native AOT / call-stack overflow.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_slow_stack_overflow(state: *mut VmState) -> i32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let err = vm.make_range_error("Maximum call stack size exceeded");
    vm.record_throw(err);
    DISPATCH_THROW
}

/// Invoke an interpreted `.ibc` callee from an AOT-compiled caller, establishing an
/// `entry_fp = nxt` boundary so `L_ret` and `ibex_slow_throw` stop cleanly at the AOT caller.
///
/// @ref LLP 0004#settled-decisions-post-blind-panel — AOT-to-interpreter entry_fp boundary
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_dispatch_interpreted(
    state: *mut VmState,
    nxt: *mut crate::abi::CallFrame,
    fn_id: u32,
    out_ret: *mut u64,
) -> i32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let code_ptr = match vm.ensure_verified(fn_id) {
        Ok(p) => p,
        Err(_) => {
            vm.state.status = DISPATCH_VERIFY_ERR;
            return DISPATCH_VERIFY_ERR;
        }
    };
    let ics_ptr = unsafe { (*vm.state.funcs.add(fn_id as usize)).ics };
    let regs_ptr = unsafe { (*nxt).regs };
    let budget = vm.state.fuel_budget_left;
    let prev_entry_fp = vm.state.entry_fp;
    vm.state.entry_fp = nxt;
    vm.state.fp = nxt;
    vm.state.status = DISPATCH_OK;
    let cage_ptr = vm.state.cage_base;
    let status = unsafe { vm.enter_c_dispatch(code_ptr, regs_ptr, cage_ptr, ics_ptr, budget) };
    vm.state.entry_fp = prev_entry_fp;
    if status == DISPATCH_OK && !out_ret.is_null() {
        unsafe { *out_ret = vm.state.return_val.raw() };
    }
    status
}

/// Continue in the interpreter after typed AOT code gave up mid-call: the frames from `entry`
/// up to `vm.fp` are materialized and `vm.cur_ip` is the instruction to retry in the deepest one.
/// Runs until `entry` returns, like `ibex_aot_dispatch_interpreted`.
///
/// @ref LLP 0024#11-typed-tier-2026-12-12 — deopt hands materialized frames to the interpreter
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_resume_interpreted(
    state: *mut VmState,
    entry: *mut crate::abi::CallFrame,
    out_ret: *mut u64,
) -> i32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let top = vm.state.fp;
    let mut f = entry;
    while f <= top {
        if vm.ensure_verified(unsafe { (*f).fn_id }).is_err() {
            vm.state.status = DISPATCH_VERIFY_ERR;
            return DISPATCH_VERIFY_ERR;
        }
        f = unsafe { f.add(1) };
    }
    let (ip, regs) = (vm.state.cur_ip, unsafe { (*top).regs });
    let ics = unsafe { (*vm.state.funcs.add((*top).fn_id as usize)).ics };
    let budget = vm.state.fuel_budget_left;
    let prev_entry_fp = vm.state.entry_fp;
    vm.state.entry_fp = entry;
    vm.state.status = DISPATCH_OK;
    let cage = vm.state.cage_base;
    let status = unsafe { vm.enter_c_dispatch(ip, regs, cage, ics, budget) };
    vm.state.entry_fp = prev_entry_fp;
    if status == DISPATCH_OK && !out_ret.is_null() {
        unsafe { *out_ret = vm.state.return_val.raw() };
    }
    status
}

/// Slot of the own writable data property named by module string `sid` in object `obj`, or
/// `u32::MAX`. Never allocates, so typed AOT code may call it with unrooted values in C locals.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_own_slot(state: *mut VmState, obj: u32, sid: u32) -> u32 {
    let vm = unsafe { crate::slow::vm_from_state(state) };
    let atom = vm.modules[vm.active_module as usize].mod_str_atoms.get(sid as usize).copied().unwrap_or(u32::MAX);
    let shape = unsafe { (vm.state.cage_base.add(obj as usize + 4) as *const u32).read_unaligned() };
    if atom == u32::MAX || shape == 0 || vm.shapes.is_dict(shape) {
        return u32::MAX;
    }
    match vm.shapes.lookup(shape, atom) {
        Some(d) if d.attrs & (crate::shape::PROP_ACCESSOR | crate::shape::PROP_WRITABLE) == crate::shape::PROP_WRITABLE => d.slot,
        _ => u32::MAX,
    }
}

/// Atom of module string `sid` if this module already resolved it. Never allocates.
fn resolved_atom(vm: &crate::vm::Vm, sid: u32) -> Option<u32> {
    vm.modules[vm.active_module as usize].mod_str_atoms.get(sid as usize).copied().filter(|&a| a != u32::MAX)
}

/// Intern the atoms of module strings `sids[..n]` so later lookups never allocate. Called by
/// typed AOT code at a root's entry, where every live value is in a frame. Returns 0 on OOM.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_ty_atoms(state: *mut VmState, sids: *const u16, n: u32) -> u32 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let ok = (0..n as usize).all(|j| vm.resolve_mod_atom(u32::from(unsafe { *sids.add(j) })).is_some());
    u32::from(ok)
}

/// For typed AOT code: the slot of each field `sids[..n]` in `shape` (255 when absent), written
/// to `out`, and the shape's property count; `u32::MAX` when the shape is unusable (dictionary,
/// frozen, a prototype, or a field that is an accessor or read-only). Never allocates.
///
/// @ref LLP 0024#12-typed-tier-allocation-2026-12-13 — learned shape families
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_ty_layout(state: *mut VmState, shape: u32, sids: *const u16, n: u32, out: *mut u8) -> u32 {
    let vm = unsafe { crate::slow::vm_from_state(state) };
    if !vm.shapes.is_valid_id(shape) || vm.shapes.is_dict(shape) || vm.shapes.is_frozen(shape) || vm.shapes.is_proto(shape) {
        return u32::MAX;
    }
    for j in 0..n as usize {
        let Some(atom) = resolved_atom(&vm, u32::from(unsafe { *sids.add(j) })) else { return u32::MAX };
        let slot = match vm.shapes.lookup(shape, atom) {
            None => 255,
            Some(d) if d.slot < 255 && d.attrs & (crate::shape::PROP_ACCESSOR | crate::shape::PROP_WRITABLE) == crate::shape::PROP_WRITABLE => d.slot as u8,
            Some(_) => return u32::MAX,
        };
        unsafe { *out.add(j) = slot };
    }
    vm.shapes.get(shape).prop_count
}

/// The existing transition from `shape` that adds the ordinary data property `sid`, or 0.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_ty_child(state: *mut VmState, shape: u32, sid: u32) -> u32 {
    let vm = unsafe { crate::slow::vm_from_state(state) };
    let Some(atom) = resolved_atom(&vm, sid) else { return 0 };
    if !vm.shapes.is_valid_id(shape) {
        return 0;
    }
    vm.shapes.get(shape).transitions.as_slice().iter().find(|t| t.0 == atom && t.1 == crate::shape::PROP_DEFAULT).map_or(0, |t| t.2)
}

/// 1 when assigning `sid` on an instance whose prototype chain starts at `proto` just adds an
/// own data property: no object on the chain has it as an accessor or read-only.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_ty_addable(state: *mut VmState, proto: u32, sid: u32) -> u32 {
    let vm = unsafe { crate::slow::vm_from_state(state) };
    let Some(atom) = resolved_atom(&vm, sid) else { return 0 };
    let cage = vm.state.cage_base;
    let mut obj = proto;
    for _ in 0..64 {
        if obj == 0 {
            return 1;
        }
        let (meta, shape) = unsafe { ((cage.add(obj as usize) as *const u32).read_unaligned(), (cage.add(obj as usize + 4) as *const u32).read_unaligned()) };
        if meta & 0xff != ibex_heap::CellKind::Object as u32 || !vm.shapes.is_valid_id(shape) {
            return 0;
        }
        if let Some(d) = vm.shapes.lookup(shape, atom) {
            return u32::from(d.attrs & (crate::shape::PROP_ACCESSOR | crate::shape::PROP_WRITABLE) == crate::shape::PROP_WRITABLE);
        }
        obj = unsafe { (cage.add(obj as usize + 12) as *const u32).read_unaligned() };
    }
    0
}

#[repr(C)]
pub struct TyVaFix {
    pub fp: *mut crate::abi::CallFrame,
    pub reg_mask: u64,
    pub is_args: u8,
    pub argc: u8,
    pub _pad: [u8; 6],
    pub vals: [u64; 16],
}

/// Materialize virtual varargs (rest array / arguments object) recorded during typed-tier unwind.
/// Called at `ty_root_*` exit after all live typed registers are in VM frames, so GC is safe.
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_ty_fix_varargs(
    state: *mut VmState,
    fixes: *mut core::ffi::c_void,
    count: *mut u32,
) {
    let n = unsafe { *count } as usize;
    unsafe { *count = 0 };
    if n == 0 {
        return;
    }
    let mut vm_guard = unsafe { crate::slow::vm_from_state(state) };
    let vm: &mut Vm = &mut vm_guard;
    vm.sync_heap_from_state();
    let saved_status = vm.state.status;
    let slice = unsafe { core::slice::from_raw_parts(fixes as *const TyVaFix, n) };
    let mut scope = vm.root_scope();
    let mut rooted = Vec::with_capacity(n);
    for f in slice {
        let mut hs = Vec::with_capacity(f.argc as usize);
        for &raw in &f.vals[..f.argc as usize] {
            hs.push(scope.root(Value(raw)));
        }
        rooted.push((f.fp, f.reg_mask, f.is_args != 0, hs));
    }
    for (fp, mask, is_args, hs) in rooted {
        let arr = match crate::array::alloc_array(scope.vm(), hs.len(), ibex_heap::ElementsKind::PackedValues) {
            Ok(p) => p,
            Err(_) => {
                scope.vm().state.status = crate::abi::DISPATCH_OOM;
                scope.vm().sync_state_from_heap();
                return;
            }
        };
        let h_arr = scope.root(Value::from_object(arr));
        for h in hs {
            let v = scope.get(h);
            let a = scope.get_ptr(h_arr);
            if crate::array::array_push(scope.vm(), a, v).is_err() {
                scope.vm().state.status = crate::abi::DISPATCH_OOM;
                scope.vm().sync_state_from_heap();
                return;
            }
        }
        let val = if is_args {
            let av = scope.get(h_arr);
            match crate::builtins::call_builtin(
                scope.vm(),
                crate::builtin_ids::BuiltinId::TagArgumentsObj,
                Value::UNDEFINED,
                &[av],
                0,
            ) {
                Ok(v) => v,
                Err(_) => {
                    scope.vm().state.status = crate::abi::DISPATCH_OOM;
                    scope.vm().sync_state_from_heap();
                    return;
                }
            }
        } else {
            scope.get(h_arr)
        };
        unsafe {
            let regs = (*fp).regs;
            let mut m = mask;
            while m != 0 {
                let r = m.trailing_zeros() as usize;
                *regs.add(r) = val.raw();
                m &= m - 1;
            }
        }
    }
    scope.vm().state.status = saved_status;
    scope.vm().sync_state_from_heap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_c_main_arguments_preserve_boundaries_and_ignore_argv_zero() {
        let args = decode_android_cmdline(b"my app\0--fuel\x001\0\0a b\0").unwrap();
        assert_eq!(args, ["--fuel", "1", "", "a b"]);
        assert!(decode_android_cmdline(b"app\0").unwrap().is_empty());
        assert!(decode_android_cmdline(b"\xff\0--print-fuel\0").is_ok());
        assert!(decode_android_cmdline(b"app\0\xff\0").is_err());
        assert!(decode_android_cmdline(b"app\0--fuel").is_err());
        assert!(decode_android_cmdline(b"").is_err());
    }

    #[test]
    fn parse_aot_cli_rejects_zero_step_fuel_and_accepts_positive() {
        let zero = vec!["--step-fuel".to_owned(), "0".to_owned()];
        assert!(parse_aot_cli_args(&zero).is_err());

        let missing = vec!["--step-fuel".to_owned()];
        assert!(parse_aot_cli_args(&missing).is_err());

        let one = vec![
            "--step-fuel".to_owned(),
            "1".to_owned(),
            "--print-result".to_owned(),
        ];
        let parsed = parse_aot_cli_args(&one).expect("--step-fuel 1 must succeed");
        assert_eq!(parsed.step_fuel, Some(1));
        assert_eq!(parsed.cfg.fuel_budget, 1);
        assert!(parsed.print_result);
    }

    #[test]
    fn parse_aot_cli_max_heap_mb() {
        assert!(parse_aot_cli_args(&["--max-heap-mb".to_owned(), "0".to_owned()]).is_err());
        assert!(parse_aot_cli_args(&["--max-heap-mb=2048".to_owned()]).is_err());
        assert!(parse_aot_cli_args(&["--max-heap-mb".to_owned()]).is_err());

        let parsed = parse_aot_cli_args(&["--max-heap-mb".to_owned(), "256".to_owned()])
            .expect("--max-heap-mb 256 must succeed");
        assert_eq!(parsed.cfg.max_heap_bytes, 256 * 1024 * 1024);

        let parsed_eq = parse_aot_cli_args(&["--max-heap-mb=512".to_owned()])
            .expect("--max-heap-mb=512 must succeed");
        assert_eq!(parsed_eq.cfg.max_heap_bytes, 512 * 1024 * 1024);
    }
}
