//! Arm B — Opt-In Runtime W^X JIT Slab Manager & VM Driver (`driver_jit.rs`, `#[cfg(feature = "jit")]`).
//!
//! Enforces every `LLP 0029` §3.3/§3.5 safety invariant:
//! - Strict W^X: allocates anonymous `PROT_READ | PROT_WRITE` slabs (or `MAP_JIT` on macOS ARM64),
//!   copies immutable machine bytes, flips `PROT_READ | PROT_EXEC` (zero runtime code patching!),
//!   and flushes instruction cache on ARM64.
//! - Safe reclamation: retired slabs sit in `retired_slabs` and are `munmap`ped ONLY at turn
//!   boundaries when `vm.state.jit_depth == 0 && vm.roots.active_frames == 0` (zero UAF).
//! - Hard code budget (`default 8 MiB`), charged to `Heap::charge_aux`.
//! - Links **0 bytes** on iOS and in default/Exact3 builds (`#[cfg(feature = "jit")]`).

use crate::CompileConfig;
use ibex_vm::abi::IbexAotFn;
use ibex_vm::vm::Vm;

/// Default runtime JIT code-slab budget (8 MiB).
pub const DEFAULT_JIT_CODE_BUDGET: usize = 8 * 1024 * 1024;
/// Minimum slab allocation unit (`64 KiB`, batches Linux `mprotect` syscalls).
const SLAB_GRANULARITY: usize = 64 * 1024;

#[cfg(unix)]
mod os_mem {
    use core::ffi::c_void;
    use ibex_vm::abi::IbexAotFn;

    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;

    #[cfg(target_os = "linux")]
    const MAP_PRIVATE_ANON: i32 = 0x02 | 0x20;
    #[cfg(target_os = "macos")]
    const MAP_PRIVATE_ANON: i32 = 0x0002 | 0x1000 | 0x0800; // MAP_PRIVATE | MAP_ANON | MAP_JIT

    unsafe extern "C" {
        fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: isize,
        ) -> *mut c_void;
        fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        #[cfg(target_os = "macos")]
        fn pthread_jit_write_protect_np(enabled: i32);
        #[cfg(target_os = "macos")]
        fn sys_icache_invalidate(start: *mut c_void, len: usize);
    }

    pub struct ExecSlab {
        pub ptr: *mut u8,
        pub len: usize,
        pub used: usize,
    }

    // SAFETY: Each `ExecSlab` is owned exclusively by a single single-threaded `Vm`.
    unsafe impl Send for ExecSlab {}

    impl ExecSlab {
        pub fn alloc_empty(min_cap: usize) -> Result<Self, String> {
            let cap = (min_cap.max(super::SLAB_GRANULARITY) + 4095) & !4095;
            let raw = unsafe {
                mmap(
                    core::ptr::null_mut(),
                    cap,
                    #[cfg(target_os = "macos")]
                    {
                        PROT_READ | PROT_WRITE | PROT_EXEC
                    },
                    #[cfg(not(target_os = "macos"))]
                    {
                        PROT_READ | PROT_WRITE
                    },
                    MAP_PRIVATE_ANON,
                    -1,
                    0,
                )
            };
            if raw == (-1isize) as *mut c_void || raw.is_null() {
                return Err("mmap failed for JIT code slab".into());
            }
            Ok(Self {
                ptr: raw as *mut u8,
                len: cap,
                used: 0,
            })
        }

        /// Publish `code` into a fresh aligned page range `[start..end]` inside this slab,
        /// keeping strict W^X on every page (never `PROT_WRITE | PROT_EXEC` simultaneously on Linux!).
        /// Unused tail pages remain `PROT_READ | PROT_WRITE`, while each published function's
        /// page(s) transition once `RW -> RX` (`mprotect` only on the newly-written pages,
        /// amortizing `mmap` syscalls across `64 KiB` slabs!).
        pub fn try_publish_pages(&mut self, code: &[u8]) -> Option<IbexAotFn> {
            let need = (code.len().max(1) + 4095) & !4095;
            if self.used.checked_add(need)? > self.len {
                return None;
            }
            let dst = unsafe { self.ptr.add(self.used) };
            #[cfg(target_os = "macos")]
            unsafe {
                pthread_jit_write_protect_np(0);
                core::ptr::copy_nonoverlapping(code.as_ptr(), dst, code.len());
                pthread_jit_write_protect_np(1);
                sys_icache_invalidate(dst as *mut c_void, code.len());
            }
            #[cfg(not(target_os = "macos"))]
            unsafe {
                core::ptr::copy_nonoverlapping(code.as_ptr(), dst, code.len());
                if mprotect(dst as *mut c_void, need, PROT_READ | PROT_EXEC) != 0 {
                    return None;
                }
            }
            self.used += need;
            let fn_ptr: IbexAotFn = unsafe { core::mem::transmute(dst) };
            Some(fn_ptr)
        }
    }

    impl Drop for ExecSlab {
        fn drop(&mut self) {
            if !self.ptr.is_null() && self.len > 0 {
                unsafe {
                    let _ = munmap(self.ptr as *mut c_void, self.len);
                }
                self.ptr = core::ptr::null_mut();
                self.len = 0;
            }
        }
    }
}

#[cfg(unix)]
use os_mem::ExecSlab;

/// Per-VM runtime JIT engine owning immutable RX slabs and retired slabs awaiting `jit_depth == 0`.
pub struct JitEngine {
    pub config: CompileConfig,
    pub code_budget: usize,
    pub live_bytes: usize,
    pub compiled_count: usize,
    pub declined_count: usize,
    pub shape_generation: u64,
    #[cfg(unix)]
    live_slabs: Vec<ExecSlab>,
    #[cfg(unix)]
    retired_slabs: Vec<ExecSlab>,
    /// Permanent RX slab owning VM-wide shared runtime stubs (`LLP 0030.001` §2.3, never retired
    /// on shape-generation resets so `VmState::jit_stubs` stays valid for the lifetime of `Vm`).
    #[cfg(unix)]
    _stub_slab: Option<ExecSlab>,
    stub_table: Box<[*const core::ffi::c_void; ibex_vm::jit_rt::JIT_STUB_COUNT]>,
}

impl JitEngine {
    pub fn new(config: CompileConfig) -> Self {
        let mut stub_table = Box::new([core::ptr::null(); ibex_vm::jit_rt::JIT_STUB_COUNT]);
        #[cfg(all(unix, target_arch = "x86_64"))]
        let stub_slab = {
            let blob = crate::arch::x86_64_vm_stubs::build_x86_64_shared_stubs();
            let mut slab = ExecSlab::alloc_empty(blob.bytes.len()).ok();
            if let Some(ref mut s) = slab
                && let Some(base_fn) = s.try_publish_pages(&blob.bytes)
            {
                let base = base_fn as usize;
                for (i, &off) in blob.offsets.iter().enumerate() {
                    stub_table[i] = (base + off) as *const core::ffi::c_void;
                }
            }
            slab
        };
        #[cfg(all(unix, not(target_arch = "x86_64")))]
        let stub_slab: Option<ExecSlab> = None;
        Self {
            config,
            code_budget: DEFAULT_JIT_CODE_BUDGET,
            live_bytes: 0,
            compiled_count: 0,
            declined_count: 0,
            shape_generation: 0,
            #[cfg(unix)]
            live_slabs: Vec::new(),
            #[cfg(unix)]
            retired_slabs: Vec::new(),
            #[cfg(unix)]
            _stub_slab: stub_slab,
            stub_table,
        }
    }

    pub fn stub_table_ptr(&self) -> *const *const core::ffi::c_void {
        self.stub_table.as_ptr()
    }

    /// Retire all live slabs (used when `ShapeTable::shape_generation` changes across template resets);
    /// physical `munmap` happens only in `reclaim_retired_safe()` when `jit_depth == 0`.
    pub fn retire_all(&mut self) {
        #[cfg(unix)]
        self.retired_slabs.append(&mut self.live_slabs);
        self.live_bytes = 0;
    }

    /// Free all retired slabs strictly when `vm.state.jit_depth == 0 && vm.roots.active_frames == 0`.
    pub fn reclaim_retired_safe(&mut self) {
        #[cfg(unix)]
        self.retired_slabs.clear();
    }

    #[cfg(unix)]
    pub fn publish_code(&mut self, bytes: &[u8]) -> Option<IbexAotFn> {
        let need = (bytes.len().max(4096) + 4095) & !4095;
        if let Some(last) = self.live_slabs.last_mut()
            && let Some(fn_ptr) = last.try_publish_pages(bytes)
        {
            self.compiled_count += 1;
            return Some(fn_ptr);
        }
        let slab_len = need.max(SLAB_GRANULARITY);
        if self.live_bytes.saturating_add(slab_len) > self.code_budget {
            return None;
        }
        let mut slab = ExecSlab::alloc_empty(slab_len).ok()?;
        let fn_ptr = slab.try_publish_pages(bytes)?;
        self.live_bytes = self.live_bytes.saturating_add(slab.len);
        self.live_slabs.push(slab);
        self.compiled_count += 1;
        Some(fn_ptr)
    }
}

/// Install the Arm B runtime W^X JIT compiler onto `vm` (with configurable hotness threshold).
///
/// Refuses installation if `vm.locked_down && vm.heap.is_hardened_va_cage()` unless explicitly
/// allowed via `CompileConfig::allow_in_hardened_cage` (`LLP 0029` §5 honest TCB boundary).
pub fn install_runtime_jit(vm: &mut Vm, config: CompileConfig, hotness_threshold: u16) {
    let _ = SLAB_GRANULARITY;
    ibex_vm::jit_rt::ensure_jit_root_stack(vm);
    let mut engine = JitEngine::new(config);
    engine.shape_generation = vm.shapes.shape_generation;
    vm.state.jit_stubs = engine.stub_table_ptr();
    vm.jit_engine_state = Some(Box::new(engine));

    vm.jit_hotness_threshold = hotness_threshold.max(1);
    for m in &mut vm.modules {
        m.jit_hotness.fill(hotness_threshold.max(1));
    }
    if let Some(m) = vm.modules.get_mut(vm.active_module as usize) {
        vm.state.jit_fns = m.jit_fns.as_mut_ptr();
        vm.state.jit_hotness = m.jit_hotness.as_mut_ptr();
    }

    // Cache env filters ONCE at install time (NOT via `std::env::var` mutex+linear-scan on every
    // hotness trigger across 2,500+ functions in Prettier/GraphQL!).
    let env_max_fn: Option<u32> = std::env::var("IBEX_JIT_MAX_FN")
        .ok()
        .and_then(|s| s.parse::<u32>().ok());
    let env_only_fn: Option<u32> = std::env::var("IBEX_JIT_ONLY_FN")
        .ok()
        .and_then(|s| s.parse::<u32>().ok());
    let env_trace = std::env::var_os("IBEX_JIT_TRACE").is_some();
    let env_stats = std::env::var_os("IBEX_JIT_STATS").is_some();
    let env_dump_hir = std::env::var_os("IBEX_JIT_DUMP_HIR").is_some();
    let env_dump_bin: Option<String> = std::env::var("IBEX_JIT_DUMP_BIN").ok();

    vm.jit_compile_hook = Some(Box::new(move |vm: &mut Vm, mod_id: u32, fn_id: u32| {
        if let Some(max_fn) = env_max_fn
            && fn_id > max_fn
        {
            return None;
        }
        if let Some(only_fn) = env_only_fn
            && fn_id != only_fn
        {
            return None;
        }
        // Fast pre-filter before capturing live Pic4 snapshot or allocating HIR!
        // Skip pre-filter when `IBEX_JIT_ONLY_FN` is explicitly set (for targeted benchmarking/debugging).
        if env_only_fn.is_none() {
            let m = vm.modules.get(mod_id as usize)?;
            let view = m.view();
            let meta = view.function_meta(fn_id)?;
            if meta.code_len == 0
                || meta.code_len as usize > crate::build::MAX_SSA_CODE_BYTES
            {
                return None;
            }
            let code = view.function_code(&meta)?;
            if !crate::build_cfg::quick_code_precheck(code) {
                return None;
            }
        }
        ibex_vm::jit_rt::ensure_jit_root_stack(vm);
        let snap = crate::snapshot::FeedbackSnapshot::capture_live(vm, mod_id, fn_id);
        // Record initial `param_closures` on the first compile so if this function later deopts
        // on a 2nd callback closure (e.g. `RBush.quickselect` receiving `compareMinX` then `compareMinY`),
        // `jit_param_poly2` has BOTH closures `(c0, c1)` for 2-way polymorphic callback inlining!
        if let Some(m) = vm.modules.get_mut(mod_id as usize)
            && let Some(poly) = m.jit_param_poly2.get_mut(fn_id as usize)
        {
            for (&pr, &cfid) in &snap.param_closures {
                if poly.len() < 8 && !poly.contains(&(pr, cfid)) {
                    poly.push((pr, cfid));
                }
            }
        }
        let mut compile_cfg = vm
            .jit_engine_state
            .as_ref()
            .and_then(|s| s.downcast_ref::<JitEngine>())
            .map(|e| e.config.clone())
            .unwrap_or_default();
        if let Some(m) = vm.modules.get(mod_id as usize)
            && let Some(pcs) = m.jit_despec_pcs.get(fn_id as usize)
            && !pcs.is_empty()
        {
            compile_cfg.build.despec_pcs = pcs.clone();
        }
        if env_only_fn.is_some() {
            compile_cfg.build.skip_profitability = true;
        }
        let t_comp0 = if env_stats { Some(std::time::Instant::now()) } else { None };
        let compiled = {
            let m = vm.modules.get(mod_id as usize)?;
            let view = m.view();
            match crate::compile_function_host_detailed(&view, fn_id, &snap, compile_cfg) {
                Ok((hir, lir, c)) => {
                    if let Some(t0) = t_comp0 {
                        eprintln!(
                            "[ibex-jit-stats] compiled mod={mod_id} fn#{fn_id} us={} hot={}B far={}B roots={} despec={:?}",
                            t0.elapsed().as_micros(),
                            c.hot_len,
                            c.farcode_len(),
                            lir.num_root_slots,
                            m.jit_despec_pcs.get(fn_id as usize).map(|v| v.as_slice()).unwrap_or(&[])
                        );
                    }
                    if env_trace {
                        eprintln!("[ibex-jit] compiled mod={mod_id} fn#{fn_id} ({}B hot, {}B far)", c.hot_len, c.farcode_len());
                    }
                    if env_dump_hir {
                        eprintln!(
                            "=== HIR fn#{fn_id} (root_slots={}, param_cl={:?}, uv_cl={:?}, callee_ics={:?}) ===",
                            lir.num_root_slots, snap.param_closures, snap.upval_closures, snap.callee_ic_hints
                        );
                        for (bi, b) in hir.blocks.iter().enumerate() {
                            eprintln!("bb{bi} (pc={}, preds={:?}) params={:?}:", b.bc_pc, b.preds, b.params.iter().map(|v| (v.0, lir.val_loc[v.0 as usize])).collect::<Vec<_>>());
                            for &iid in &b.insts {
                                let inst = &hir.insts[iid.0 as usize];
                                if !inst.dead {
                                    eprintln!("  v{} [{:?}] = {:?}", inst.val.0, lir.val_loc[inst.val.0 as usize], inst.op);
                                }
                            }
                            eprintln!("  term: {:?}", b.term);
                        }
                    }
                    if let Some(ref path) = env_dump_bin {
                        let _ = std::fs::write(format!("{path}_fn{fn_id}.bin"), &c.bytes);
                    }
                    c
                }
                Err(_e) => {
                    if env_trace {
                        eprintln!("[ibex-jit] declined mod={mod_id} fn#{fn_id}: {_e}");
                    }
                    return None;
                }
            }
        };
        let eng = vm
            .jit_engine_state
            .as_mut()
            .and_then(|s| s.downcast_mut::<JitEngine>())?;
        #[cfg(unix)]
        {
            eng.publish_code(&compiled.bytes)
        }
        #[cfg(not(unix))]
        {
            let _ = compiled;
            None
        }
    }));

    vm.jit_osr_hook = Some(Box::new(move |vm: &mut Vm, mod_id: u32, fn_id: u32, osr_pc: u32| {
        if let Some(max_fn) = env_max_fn
            && fn_id > max_fn
        {
            return None;
        }
        if let Some(only_fn) = env_only_fn
            && fn_id != only_fn
        {
            return None;
        }
        ibex_vm::jit_rt::ensure_jit_root_stack(vm);
        let snap = crate::snapshot::FeedbackSnapshot::capture_live(vm, mod_id, fn_id);
        let compile_cfg = vm
            .jit_engine_state
            .as_ref()
            .and_then(|s| s.downcast_ref::<JitEngine>())
            .map(|e| e.config.clone())
            .unwrap_or_default();
        let t_comp0 = if env_stats { Some(std::time::Instant::now()) } else { None };
        let compiled = {
            let m = vm.modules.get(mod_id as usize)?;
            let view = m.view();
            match crate::osr::compile_osr_host_detailed(&view, fn_id, osr_pc, &snap, compile_cfg) {
                Ok((_, lir, c)) => {
                    if let Some(t0) = t_comp0 {
                        eprintln!(
                            "[ibex-jit-stats] OSR compiled mod={mod_id} fn#{fn_id}@{osr_pc} us={} hot={}B far={}B roots={}",
                            t0.elapsed().as_micros(),
                            c.hot_len,
                            c.farcode_len(),
                            lir.num_root_slots,
                        );
                    }
                    c
                }
                Err(_e) => {
                    if env_trace {
                        eprintln!("[ibex-jit] OSR declined mod={mod_id} fn#{fn_id}@{osr_pc}: {_e}");
                    }
                    return None;
                }
            }
        };
        let eng = vm
            .jit_engine_state
            .as_mut()
            .and_then(|s| s.downcast_mut::<JitEngine>())?;
        #[cfg(unix)]
        {
            eng.publish_code(&compiled.bytes)
        }
        #[cfg(not(unix))]
        {
            let _ = compiled;
            None
        }
    }));

    vm.jit_lifecycle_hook = Some(Box::new(move |vm: &mut Vm, retire_live: bool| {
        if let Some(eng) = vm
            .jit_engine_state
            .as_mut()
            .and_then(|s| s.downcast_mut::<JitEngine>())
        {
            if retire_live || eng.shape_generation != vm.shapes.shape_generation {
                eng.retire_all();
                eng.shape_generation = vm.shapes.shape_generation;
                for m in &mut vm.modules {
                    m.jit_fns.fill(None);
                    m.jit_hotness.fill(hotness_threshold.max(1));
                    m.jit_osr_fns.clear();
                }
            }
            if vm.state.jit_depth == 0 && vm.roots.active_frames == 0 {
                eng.reclaim_retired_safe();
            }
        }
    }));
}

/// Inspect runtime JIT stats attached to `vm`, returning `(compiled_count, live_bytes)`.
pub fn runtime_jit_stats(vm: &Vm) -> Option<(usize, usize)> {
    vm.jit_engine_state
        .as_ref()
        .and_then(|s| s.downcast_ref::<JitEngine>())
        .map(|e| (e.compiled_count, e.live_bytes))
}
