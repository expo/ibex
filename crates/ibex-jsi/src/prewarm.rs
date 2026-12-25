//! Parallel Stage-2 verification for `prepare` and asynchronous read-only bundle prewarming
//! for `ibex-jsi`.
//!
//! Unprewarmed `ibex_jsi_eval` / `ibex_jsi_eval_buffer` calls keep `ibex-vm`'s lazy per-function
//! verification (`LLP 0001 §3.4`) so partial-startup bundles pay zero cost for uncalled functions.
//! For mobile apps shipping large precompiled `.ibc` / `IBXB` bundles, `ibex_jsi_prewarm_file`
//! maps the immutable file read-only and Stage-1 + Stage-2 verifies chunks on background cores
//! between `didFinishLaunching` and `evaluateJavaScript` (dropping temporary `VerifyCache` tables
//! per chunk while keeping `FuncExecMeta` and `IcArena` lazy). When `eval` / `eval_buffer` later
//! receives byte-for-byte identical bytes, it runs every already-verified chunk via
//! `Vm::run_verified_script` without waiting on background workers, hands off still-pending or
//! in-progress chunks via `BgVerifiedModule` (`Vm::run_bg_verified_script_bytes`) so live loaded
//! modules upgrade to `preverified` in place once background workers finish (cancelling unfinished
//! work on eval error or runtime teardown), and falls back lazily to
//! `Vm::run_header_verified_script_bytes` for any chunk whose eager Stage-2 check failed.
//! `prepare` / `prepare_buffer` also reuse a matching prewarm job and parallelize remaining chunks
//! across scoped workers.
//!
//! @ref LLP 0038#1-architecture -- parallel multi-chunk verification and bundle prewarm

use crate::error::{IBEX_JSI_OK, IbexJsiError, IbexJsiValue, set_native_error, set_vm_error};
use crate::handles::IbexJsiRuntime;
use ibex_bc::bundle::{IBXB_MAGIC, decode_ibxb};
use ibex_bc::format::IBC_MAGIC;
use ibex_value::Value;
use ibex_vm::VerifiedModule;
use ibex_vm::modules_rt::{BgVerifiedModule, HeaderVerifiedModule, ModuleBytes};
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const MAX_VERIFY_WORKERS: usize = 6;
const MAX_PREWARM_WORKERS: usize = 4;

#[cfg(target_vendor = "apple")]
fn set_prewarm_thread_qos() {
    // Run background Stage-2 prewarm at `QOS_CLASS_UTILITY`, below UIKit launch and JS
    // initialization. This is a scheduler hint that favors Efficiency cores, not a core affinity.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

#[cfg(not(target_vendor = "apple"))]
fn set_prewarm_thread_qos() {}

fn worker_count(chunk_count: usize) -> usize {
    let avail = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(2);
    chunk_count.min(avail).clamp(1, MAX_VERIFY_WORKERS)
}

fn prewarm_worker_count(chunk_count: usize) -> usize {
    let avail = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(2);
    // Keep background prewarm bounded to at most 4 workers at `QOS_CLASS_UTILITY` so the
    // scheduler can favor Efficiency cores and limit contention with UIKit launch and JS.
    let budget = avail.saturating_sub(1).max(1);
    chunk_count.min(budget).clamp(1, MAX_PREWARM_WORKERS)
}

/// Spawn up to `extra_workers` scoped worker threads without panicking if the OS thread limit
/// is reached; the caller runs the same work closure so remaining chunks still complete.
fn spawn_scoped_workers<'scope, F>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    extra_workers: usize,
    worker_fn: F,
) where
    F: Fn() + Send + Sync + Copy + 'scope,
{
    for _ in 0..extra_workers {
        if std::thread::Builder::new()
            .spawn_scoped(scope, worker_fn)
            .is_err()
        {
            break;
        }
    }
}

pub(crate) fn is_precompiled_magic(bytes: &[u8]) -> bool {
    (bytes.len() >= IBXB_MAGIC.len() && bytes[..IBXB_MAGIC.len()] == IBXB_MAGIC)
        || (bytes.len() >= IBC_MAGIC.len() && bytes[..IBC_MAGIC.len()] == IBC_MAGIC)
}

/// Stage-1 header-verify an `IBC0` module or zero-copy sliced `IBXB` bundle.
pub(crate) fn decode_precompiled_chunks(
    root: &ModuleBytes,
) -> Result<Vec<HeaderVerifiedModule>, String> {
    let data: &[u8] = root;
    if data.len() >= IBXB_MAGIC.len() && data[..IBXB_MAGIC.len()] == IBXB_MAGIC {
        let base = data.as_ptr() as usize;
        let raw_chunks = decode_ibxb(data).map_err(|e| format!("Invalid IBXB bundle: {e}"))?;
        let mut chunks = Vec::with_capacity(raw_chunks.len());
        for (idx, slice) in raw_chunks.into_iter().enumerate() {
            let off = (slice.as_ptr() as usize) - base;
            let chunk = root
                .slice(off..off + slice.len())
                .ok_or_else(|| format!("IBXB chunk {idx} out of bounds"))?;
            let hv = HeaderVerifiedModule::verify(chunk)
                .map_err(|e| format!("Invalid IBC chunk {idx} in IBXB bundle: {e}"))?;
            chunks.push(hv);
        }
        return Ok(chunks);
    }
    if data.len() >= IBC_MAGIC.len() && data[..IBC_MAGIC.len()] == IBC_MAGIC {
        let hv = HeaderVerifiedModule::verify(root.clone())
            .map_err(|e| format!("Invalid IBC bytecode: {e}"))?;
        return Ok(vec![hv]);
    }
    Err("File is not precompiled IBC0 or IBXB bytecode".into())
}

enum SlotState {
    Pending,
    InProgress,
    Ready(Result<VerifiedModule, String>),
}

struct PrewarmSlot {
    bg: BgVerifiedModule,
    state: Mutex<SlotState>,
    cv: Condvar,
}

impl PrewarmSlot {
    fn new(hv: HeaderVerifiedModule) -> Self {
        Self {
            bg: BgVerifiedModule::new(hv),
            state: Mutex::new(SlotState::Pending),
            cv: Condvar::new(),
        }
    }
}

/// Ensures an `InProgress` slot is always resolved even if a worker thread unwinds on panic.
struct SlotPanicGuard<'a> {
    slot: &'a PrewarmSlot,
    armed: bool,
}

impl<'a> SlotPanicGuard<'a> {
    fn new(slot: &'a PrewarmSlot) -> Self {
        Self { slot, armed: true }
    }

    fn finish(mut self, res: Result<VerifiedModule, String>) {
        self.armed = false;
        let mut guard = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
        *guard = SlotState::Ready(res);
        self.slot.cv.notify_all();
    }
}

impl Drop for SlotPanicGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut guard = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
            *guard = SlotState::Ready(Err("Bytecode verification worker panicked".into()));
            self.slot.cv.notify_all();
        }
    }
}

fn verify_slot(slot: &PrewarmSlot) {
    {
        let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*guard, SlotState::Pending) {
            return;
        }
        *guard = SlotState::InProgress;
    }
    let panic_guard = SlotPanicGuard::new(slot);
    let res = slot.bg.verify().map_err(|e| e.to_string());
    panic_guard.finish(res);
}

fn wait_or_verify_slot(slot: &PrewarmSlot) -> Result<VerifiedModule, String> {
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match &*guard {
            SlotState::Ready(res) => return res.clone(),
            SlotState::Pending => {
                *guard = SlotState::InProgress;
                drop(guard);
                let panic_guard = SlotPanicGuard::new(slot);
                let res = slot.bg.verify().map_err(|e| e.to_string());
                panic_guard.finish(res.clone());
                return res;
            }
            SlotState::InProgress => {
                guard = slot.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

enum EvalSlotAction {
    Verified(VerifiedModule),
    LiveBg(BgVerifiedModule),
    LazyOnly(HeaderVerifiedModule),
}

fn classify_slot_for_eval(slot: &PrewarmSlot) -> EvalSlotAction {
    let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    match &*guard {
        SlotState::Ready(Ok(vm_mod)) => EvalSlotAction::Verified(vm_mod.clone()),
        SlotState::Ready(Err(_)) => EvalSlotAction::LazyOnly(slot.bg.header_verified().clone()),
        SlotState::Pending | SlotState::InProgress => EvalSlotAction::LiveBg(slot.bg.clone()),
    }
}

fn verify_slots_parallel<S: std::borrow::Borrow<PrewarmSlot> + Sync>(
    slots: &[S],
) -> Result<Vec<VerifiedModule>, String> {
    let n = slots.len();
    if n > 1 {
        let workers = worker_count(n);
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);

        let run_worker = || {
            while !failed.load(Ordering::Relaxed) {
                let idx = next.fetch_add(1, Ordering::Relaxed);
                if idx >= n {
                    break;
                }
                let slot = slots[idx].borrow();
                verify_slot(slot);
                let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                if matches!(&*guard, SlotState::Ready(Err(_))) {
                    failed.store(true, Ordering::Relaxed);
                    break;
                }
            }
        };

        std::thread::scope(|scope| {
            spawn_scoped_workers(scope, workers - 1, run_worker);
            run_worker();
        });
    }

    let mut out = Vec::with_capacity(n);
    for slot in slots {
        out.push(wait_or_verify_slot(slot.borrow())?);
    }
    Ok(out)
}

/// Stage-2 verify one or more Stage-1 header-verified chunks, using scoped worker threads
/// when multiple chunks are present.
pub(crate) fn verify_chunks_parallel(
    chunks: Vec<HeaderVerifiedModule>,
) -> Result<Vec<VerifiedModule>, String> {
    if chunks.len() <= 1 {
        return chunks
            .into_iter()
            .map(|hv| VerifiedModule::from_header_verified(hv).map_err(|e| e.to_string()))
            .collect();
    }
    let slots: Vec<PrewarmSlot> = chunks.into_iter().map(PrewarmSlot::new).collect();
    verify_slots_parallel(&slots)
}

#[derive(Clone, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(not(unix))]
    path: String,
    len: u64,
    mtime: Option<std::time::SystemTime>,
}

fn file_identity(path_str: &str, meta: &std::fs::Metadata) -> FileIdentity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path_str;
        FileIdentity {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: meta.modified().ok(),
        }
    }
    #[cfg(not(unix))]
    {
        FileIdentity {
            path: path_str.to_owned(),
            len: meta.len(),
            mtime: meta.modified().ok(),
        }
    }
}

enum Stage1State {
    Pending,
    Ready(Result<Vec<Arc<PrewarmSlot>>, String>),
}

struct PrewarmJob {
    file_id: FileIdentity,
    root: ModuleBytes,
    stage1: (Mutex<Stage1State>, Condvar),
    cancelled: Arc<AtomicBool>,
}

/// Ensures `stage1` always transitions out of `Pending` even if the prewarm thread panics.
struct Stage1PanicGuard<'a> {
    job: &'a PrewarmJob,
    armed: bool,
}

impl<'a> Stage1PanicGuard<'a> {
    fn new(job: &'a PrewarmJob) -> Self {
        Self { job, armed: true }
    }

    fn publish(mut self, res: Result<Vec<Arc<PrewarmSlot>>, String>) -> Option<Vec<Arc<PrewarmSlot>>> {
        self.armed = false;
        let mut g = self.job.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
        let cloned = res.as_ref().ok().cloned();
        *g = Stage1State::Ready(res);
        self.job.stage1.1.notify_all();
        cloned
    }
}

impl Drop for Stage1PanicGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut g = self.job.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
            *g = Stage1State::Ready(Err("Prewarm worker panicked".into()));
            self.job.stage1.1.notify_all();
        }
    }
}

static PREWARM_CACHE: Mutex<Option<Arc<PrewarmJob>>> = Mutex::new(None);

fn run_prewarm_job(job: Arc<PrewarmJob>) {
    // Keep default QoS during Stage-1 header verification because `eval` and `prepare` wait on
    // `wait_stage1`. Workers lower to `QOS_CLASS_UTILITY` in `run_worker` once Stage-2 begins.
    let stage1_guard = Stage1PanicGuard::new(&job);
    if job.cancelled.load(Ordering::Relaxed) {
        stage1_guard.publish(Err("Prewarm cancelled".into()));
        return;
    }
    let stage1_res = decode_precompiled_chunks(&job.root).map(|chunks| {
        chunks
            .into_iter()
            .map(|hv| Arc::new(PrewarmSlot::new(hv)))
            .collect::<Vec<_>>()
    });
    let Some(slots) = stage1_guard.publish(stage1_res) else {
        return;
    };
    let n = slots.len();
    if n == 0 {
        return;
    }
    let workers = prewarm_worker_count(n);
    let next = AtomicUsize::new(0);
    let run_worker = || {
        set_prewarm_thread_qos();
        while !job.cancelled.load(Ordering::Relaxed) {
            let idx = next.fetch_add(1, Ordering::Relaxed);
            if idx >= n {
                break;
            }
            verify_slot(&slots[idx]);
        }
    };
    if workers <= 1 {
        run_worker();
    } else {
        std::thread::scope(|scope| {
            spawn_scoped_workers(scope, workers - 1, run_worker);
            run_worker();
        });
    }
}

#[cfg(unix)]
fn map_open_file(file: std::fs::File, len_u64: u64) -> Option<ModuleBytes> {
    use std::ffi::c_void;
    use std::os::unix::io::AsRawFd;

    struct MmapOwner {
        ptr: *mut c_void,
        len: usize,
    }
    unsafe impl Send for MmapOwner {}
    unsafe impl Sync for MmapOwner {}

    unsafe extern "C" fn munmap_drop(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let owner = unsafe { Box::from_raw(ctx.cast::<MmapOwner>()) };
        unsafe {
            libc::munmap(owner.ptr, owner.len);
        }
    }

    if len_u64 < 4 || len_u64 > isize::MAX as u64 {
        return None;
    }
    let len = len_u64 as usize;
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            file.as_raw_fd(),
            0,
        )
    };
    drop(file);
    if ptr == libc::MAP_FAILED || ptr.is_null() {
        return None;
    }
    let owner = Box::into_raw(Box::new(MmapOwner { ptr, len })).cast::<c_void>();
    // SAFETY: `ptr..ptr+len` is a valid read-only `MAP_PRIVATE` mapping owned by `owner` and
    // released once by `munmap_drop` when the last `ModuleBytes` clone drops.
    Some(unsafe { ModuleBytes::from_external(ptr.cast::<u8>(), len, munmap_drop, owner) })
}

#[cfg(not(unix))]
fn map_open_file(mut file: std::fs::File, len_u64: u64) -> Option<ModuleBytes> {
    use std::io::Read;
    if len_u64 < 4 || len_u64 > isize::MAX as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(len_u64 as usize);
    file.read_to_end(&mut bytes).ok()?;
    if bytes.len() < 4 || bytes.len() > isize::MAX as usize {
        return None;
    }
    Some(ModuleBytes::from(bytes))
}

pub(crate) struct MatchedPrewarm(Arc<PrewarmJob>);

/// If a cached prewarm job matches `incoming` byte-for-byte, atomically claim and return it.
pub(crate) fn try_take_matching(incoming: &[u8]) -> Option<MatchedPrewarm> {
    if !is_precompiled_magic(incoming) {
        return None;
    }
    let candidate = {
        let guard = PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .filter(|j| j.root.len() == incoming.len())
            .cloned()
    }?;
    // Exact byte-for-byte authentication outside the global cache lock (~0.3-0.7 ms for 14.8 MB
    // depending on page residency).
    if candidate.root.as_ref() != incoming {
        return None;
    }
    // Only claim if the entry was not concurrently evicted or replaced (which sets `cancelled`).
    let mut guard = PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|j| Arc::ptr_eq(j, &candidate)) {
        *guard = None;
        Some(MatchedPrewarm(candidate))
    } else {
        None
    }
}

fn wait_stage1(job: &PrewarmJob) -> Result<Vec<Arc<PrewarmSlot>>, String> {
    let mut guard = job.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match &*guard {
            Stage1State::Ready(res) => return res.clone(),
            Stage1State::Pending => {
                guard = job.stage1.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

/// Execute a previously matched prewarm job on `rt`.
///
/// Chunks already Stage-2 verified by background workers run directly via `run_verified_script`
/// (zero verification work and no `VerifyCache`). Chunks still pending or in progress hand off
/// through `BgVerifiedModule` (`run_bg_verified_script_bytes`) without blocking, allowing the live
/// `LoadedModule` to upgrade to `preverified` once background verification finishes while tracking
/// cancellation on `rt` for teardown or eval errors. Chunks whose eager Stage-2 check failed (e.g.
/// an invalid uncalled function) fall back lazily via `run_header_verified_script_bytes`, matching
/// unprewarmed evaluation semantics identically.
pub(crate) unsafe fn eval_prewarm_job(
    rt: &IbexJsiRuntime,
    matched: MatchedPrewarm,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    let candidate = matched.0;
    let slots = match wait_stage1(&candidate) {
        Ok(slots) => slots,
        Err(msg) => {
            candidate.cancelled.store(true, Ordering::Relaxed);
            return unsafe { set_native_error(err, &msg) };
        }
    };

    let mut last_val = Value::UNDEFINED;
    let mut has_live_bg = false;
    for slot in &slots {
        let step = match classify_slot_for_eval(slot) {
            EvalSlotAction::Verified(vm_mod) => rt.vm_mut().run_verified_script(&vm_mod, false),
            EvalSlotAction::LiveBg(bg) => {
                has_live_bg = true;
                rt.vm_mut()
                    .run_bg_verified_script_bytes(bg, false, Value::UNDEFINED)
            }
            EvalSlotAction::LazyOnly(hv) => rt
                .vm_mut()
                .run_header_verified_script_bytes(hv, false, Value::UNDEFINED),
        };
        match step {
            Ok(v) => last_val = v,
            Err(vm_err) => {
                candidate.cancelled.store(true, Ordering::Relaxed);
                return unsafe { set_vm_error(rt, err, vm_err) };
            }
        }
    }
    if has_live_bg {
        let mut cancels = rt.active_prewarm_cancels.borrow_mut();
        cancels.retain(|c| Arc::strong_count(c) > 1);
        cancels.push(Arc::clone(&candidate.cancelled));
    } else {
        candidate.cancelled.store(true, Ordering::Relaxed);
    }
    unsafe { *out = rt.box_value(last_val) };
    IBEX_JSI_OK
}

/// Complete eager Stage-2 verification for a previously matched prewarm job (for `prepare`).
pub(crate) fn prepare_prewarm_job(matched: MatchedPrewarm) -> Result<Vec<VerifiedModule>, String> {
    let candidate = matched.0;
    let slots = wait_stage1(&candidate)?;
    verify_slots_parallel(&slots).inspect_err(|_| {
        candidate.cancelled.store(true, Ordering::Relaxed);
    })
}

/// Begin asynchronous read-only mmap + parallel Stage-2 verification of an immutable `.ibc` or
/// `IBXB` bundle file on background threads. Returns `true` if a prewarm job is running or already
/// cached for the same unchanged file.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prewarm_file(path: *const c_char, path_len: usize) -> bool {
    if path.is_null() || path_len == 0 || path_len > isize::MAX as usize {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(path.cast::<u8>(), path_len) };
    let Ok(path_str) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(file) = std::fs::File::open(std::path::Path::new(path_str)) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let fid = file_identity(path_str, &meta);
    {
        let guard = PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .as_ref()
            .is_some_and(|j| j.file_id == fid && !j.cancelled.load(Ordering::Relaxed))
        {
            return true;
        }
    }
    let Some(root) = map_open_file(file, meta.len()) else {
        return false;
    };
    if !is_precompiled_magic(&root) {
        return false;
    }
    let job = Arc::new(PrewarmJob {
        file_id: fid,
        root,
        stage1: (Mutex::new(Stage1State::Pending), Condvar::new()),
        cancelled: Arc::new(AtomicBool::new(false)),
    });
    let bg_job = Arc::clone(&job);
    let spawned = std::thread::Builder::new()
        .name("ibex-prewarm".into())
        .spawn(move || run_prewarm_job(bg_job));
    if spawned.is_err() {
        return false;
    }
    let mut guard = PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = guard.replace(job) {
        prev.cancelled.store(true, Ordering::Relaxed);
    }
    true
}

/// Evict and cancel any cached prewarmed bundle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_clear_prewarm_cache() {
    let mut guard = PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = guard.take() {
        prev.cancelled.store(true, Ordering::Relaxed);
    }
}

#[cfg(all(test, feature = "compiler"))]
mod tests {
    use super::*;
    use crate::error::{
        IBEX_JSI_ERR_JS, IBEX_JSI_ERR_NATIVE, IBEX_JSI_NUMBER, IbexJsiError, IbexJsiValue,
        ibex_jsi_error_free,
    };
    use crate::{
        ibex_jsi_eval_buffer, ibex_jsi_eval_prepared, ibex_jsi_prepare_buffer,
        ibex_jsi_prepared_free, ibex_jsi_runtime_create, ibex_jsi_runtime_destroy,
    };
    use std::ffi::c_void;
    use std::sync::atomic::AtomicUsize;

    /// Serialize unit tests that touch the process-global `PREWARM_CACHE`.
    static TEST_PREWARM_LOCK: Mutex<()> = Mutex::new(());

    unsafe extern "C" fn drop_counter(ctx: *mut c_void) {
        unsafe { &*(ctx as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
    }

    fn unique_tmp_path(tag: &str) -> std::path::PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "ibex-jsi-{tag}-{}-{}.ibc",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        p
    }

    #[test]
    fn prewarm_file_hits_matching_ibxb_and_misses_modified_bytes() {
        let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let c0 = ibex_compile::compile_source(
            "globalThis.__pw = 10;",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let c1 = ibex_compile::compile_source(
            "globalThis.__pw += 32; globalThis.__pw",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let bundle = ibex_bc::bundle::encode_ibxb(&[c0.as_slice(), c1.as_slice()]).unwrap();
        let path = unique_tmp_path("prewarm-hit");
        std::fs::write(&path, &bundle).unwrap();
        let path_str = path.to_str().unwrap();

        unsafe {
            ibex_jsi_clear_prewarm_cache();
            assert!(ibex_jsi_prewarm_file(
                path_str.as_ptr().cast::<c_char>(),
                path_str.len()
            ));
            // Duplicate prewarm on the same unchanged file reuses the cached job without restart.
            let job_before = PREWARM_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .expect("job cached");
            assert!(ibex_jsi_prewarm_file(
                path_str.as_ptr().cast::<c_char>(),
                path_str.len()
            ));
            let job_after = PREWARM_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .expect("job still cached");
            assert!(Arc::ptr_eq(&job_before, &job_after));

            let rt = ibex_jsi_runtime_create(0);
            assert!(!rt.is_null());
            let drops = AtomicUsize::new(0);
            let mut val = IbexJsiValue::UNDEFINED;
            let mut err = IbexJsiError::EMPTY;
            let st = ibex_jsi_eval_buffer(
                rt,
                bundle.as_ptr(),
                bundle.len(),
                Some(drop_counter),
                (&raw const drops) as *mut c_void,
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            );
            assert_eq!(st, IBEX_JSI_OK);
            assert_eq!(val.kind, IBEX_JSI_NUMBER);
            assert_eq!(val.data.number, 42.0);
            // Prewarm hit owns its own mmap and immediately drops the incoming external buffer.
            assert_eq!(drops.load(Ordering::SeqCst), 1);

            // Re-prewarm, then pass slightly modified bytes -> must miss prewarm and evaluate new bytes.
            assert!(ibex_jsi_prewarm_file(
                path_str.as_ptr().cast::<c_char>(),
                path_str.len()
            ));
            let c1_mod = ibex_compile::compile_source(
                "globalThis.__pw += 58; globalThis.__pw",
                &ibex_compile::CompileOptions::classic_script(),
            )
            .unwrap();
            let mod_bundle =
                ibex_bc::bundle::encode_ibxb(&[c0.as_slice(), c1_mod.as_slice()]).unwrap();
            let mut val2 = IbexJsiValue::UNDEFINED;
            let mut err2 = IbexJsiError::EMPTY;
            let st2 = ibex_jsi_eval_buffer(
                rt,
                mod_bundle.as_ptr(),
                mod_bundle.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val2,
                &mut err2,
            );
            assert_eq!(st2, IBEX_JSI_OK);
            assert_eq!(val2.kind, IBEX_JSI_NUMBER);
            assert_eq!(val2.data.number, 68.0);
            ibex_jsi_error_free(&mut err);
            ibex_jsi_error_free(&mut err2);
            ibex_jsi_clear_prewarm_cache();
            ibex_jsi_runtime_destroy(rt);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prewarm_eviction_prepare_hit_throw_and_corrupt_files() {
        let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b1 = ibex_compile::compile_source(
            "11 + 22",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let b2 = ibex_compile::compile_source(
            "throw new TypeError('boom');",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let p1 = unique_tmp_path("evict-1");
        let p2 = unique_tmp_path("evict-2");
        let p_corrupt = unique_tmp_path("corrupt");
        std::fs::write(&p1, &b1).unwrap();
        std::fs::write(&p2, &b2).unwrap();
        let mut corrupt = b"IBC0".to_vec();
        corrupt.extend_from_slice(&[0xff; 24]);
        std::fs::write(&p_corrupt, &corrupt).unwrap();

        unsafe {
            ibex_jsi_clear_prewarm_cache();
            let p1_s = p1.to_str().unwrap();
            let p2_s = p2.to_str().unwrap();
            let pc_s = p_corrupt.to_str().unwrap();

            // 1. Eviction via second prewarm cancels first job; clear evicts second job.
            assert!(ibex_jsi_prewarm_file(p1_s.as_ptr().cast(), p1_s.len()));
            let first = PREWARM_CACHE.lock().unwrap().clone().unwrap();
            assert!(ibex_jsi_prewarm_file(p2_s.as_ptr().cast(), p2_s.len()));
            assert!(first.cancelled.load(Ordering::Relaxed));
            assert!(try_take_matching(&b1).is_none());
            ibex_jsi_clear_prewarm_cache();
            assert!(try_take_matching(&b2).is_none());

            // 2. prepare_buffer reuses prewarm hit and immediately drops incoming buffer.
            assert!(ibex_jsi_prewarm_file(p1_s.as_ptr().cast(), p1_s.len()));
            let rt = ibex_jsi_runtime_create(0);
            let drops = AtomicUsize::new(0);
            let mut err = IbexJsiError::EMPTY;
            let prep = ibex_jsi_prepare_buffer(
                rt,
                b1.as_ptr(),
                b1.len(),
                Some(drop_counter),
                (&raw const drops) as *mut c_void,
                std::ptr::null(),
                0,
                &mut err,
            );
            assert!(!prep.is_null());
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            let mut val = IbexJsiValue::UNDEFINED;
            assert_eq!(ibex_jsi_eval_prepared(rt, prep, &mut val, &mut err), IBEX_JSI_OK);
            assert_eq!(val.kind, IBEX_JSI_NUMBER);
            assert_eq!(val.data.number, 33.0);
            ibex_jsi_prepared_free(prep);

            // 3. JS throw on prewarm hit returns IBEX_JSI_ERR_JS and drops external buffer once.
            assert!(ibex_jsi_prewarm_file(p2_s.as_ptr().cast(), p2_s.len()));
            let throw_drops = AtomicUsize::new(0);
            let mut err_throw = IbexJsiError::EMPTY;
            let st_throw = ibex_jsi_eval_buffer(
                rt,
                b2.as_ptr(),
                b2.len(),
                Some(drop_counter),
                (&raw const throw_drops) as *mut c_void,
                std::ptr::null(),
                0,
                &mut val,
                &mut err_throw,
            );
            assert_eq!(st_throw, IBEX_JSI_ERR_JS);
            assert_eq!(throw_drops.load(Ordering::SeqCst), 1);
            ibex_jsi_error_free(&mut err_throw);

            // 4. Corrupt prewarmed IBC file returns IBEX_JSI_ERR_NATIVE cleanly.
            assert!(ibex_jsi_prewarm_file(pc_s.as_ptr().cast(), pc_s.len()));
            let mut err_bad = IbexJsiError::EMPTY;
            let st_bad = ibex_jsi_eval_buffer(
                rt,
                corrupt.as_ptr(),
                corrupt.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err_bad,
            );
            assert_eq!(st_bad, IBEX_JSI_ERR_NATIVE);
            ibex_jsi_error_free(&mut err_bad);

            ibex_jsi_error_free(&mut err);
            ibex_jsi_clear_prewarm_cache();
            ibex_jsi_runtime_destroy(rt);
        }
        let _ = std::fs::remove_file(&p1);
        let _ = std::fs::remove_file(&p2);
        let _ = std::fs::remove_file(&p_corrupt);
    }

    #[test]
    fn prewarm_hit_matches_miss_on_invalid_uncalled_function_and_prepare_rejects() {
        let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Build a valid IBC0 module whose entry returns 7 while an uncalled second function
        // fails Stage-2 verification (invalid register index).
        let mut mb = ibex_bc::ModuleBuilder::new();
        let entry_name = mb.intern_string("entry");
        let bad_name = mb.intern_string("bad");
        let mut entry = ibex_bc::Emitter::new();
        entry.emit_u8_i32(ibex_bc::Opcode::LoadI32, 0, 7);
        entry.emit_u8(ibex_bc::Opcode::Ret, 0);
        let mut bad = ibex_bc::Emitter::new();
        bad.emit_u8(ibex_bc::Opcode::Ret, 200);
        let entry_id = mb.add_function(ibex_bc::FuncBuild {
            name_str: entry_name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: entry.finish(),
            handlers: vec![],
        });
        mb.add_function(ibex_bc::FuncBuild {
            name_str: bad_name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: bad.finish(),
            handlers: vec![],
        });
        mb.set_entry(entry_id as u32);
        let ibc = mb.finish();
        let path = unique_tmp_path("bad-uncalled");
        std::fs::write(&path, &ibc).unwrap();
        let ps = path.to_str().unwrap();

        unsafe {
            ibex_jsi_clear_prewarm_cache();
            let rt = ibex_jsi_runtime_create(0);
            let mut val = IbexJsiValue::UNDEFINED;
            let mut err = IbexJsiError::EMPTY;

            // Miss: lazy eval succeeds because the invalid function is never called.
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    ibc.as_ptr(),
                    ibc.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.data.number, 7.0);

            // Hit: wait for background Stage-2 to finish failing on func 1, then eval still
            // matches miss semantics identically.
            assert!(ibex_jsi_prewarm_file(ps.as_ptr().cast(), ps.len()));
            let job = PREWARM_CACHE.lock().unwrap().clone().unwrap();
            let slots = wait_stage1(&job).unwrap();
            assert!(wait_or_verify_slot(&slots[0]).is_err());
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    ibc.as_ptr(),
                    ibc.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.data.number, 7.0);

            // Prepare (eager): rejects the invalid uncalled function on prewarm hit.
            assert!(ibex_jsi_prewarm_file(ps.as_ptr().cast(), ps.len()));
            let prep = ibex_jsi_prepare_buffer(
                rt,
                ibc.as_ptr(),
                ibc.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut err,
            );
            assert!(prep.is_null());
            ibex_jsi_error_free(&mut err);

            // Multi-chunk IBXB: valid chunk 0 + invalid-uncalled chunk 1.
            // `prepare_buffer` rejects both without and with prewarm, while `eval_buffer`
            // succeeds on both and returns chunk 1's entry value (7).
            let good_c0 = ibex_compile::compile_source(
                "globalThis.__mc_ok = 1;",
                &ibex_compile::CompileOptions::classic_script(),
            )
            .unwrap();
            let ibxb = ibex_bc::bundle::encode_ibxb(&[good_c0.as_slice(), ibc.as_slice()]).unwrap();
            let ibxb_path = unique_tmp_path("ibxb-bad-uncalled");
            std::fs::write(&ibxb_path, &ibxb).unwrap();
            let ibxb_ps = ibxb_path.to_str().unwrap();

            // Multi-chunk prepare miss: rejects invalid chunk 1 in `verify_slots_parallel`.
            ibex_jsi_clear_prewarm_cache();
            let prep_miss = ibex_jsi_prepare_buffer(
                rt,
                ibxb.as_ptr(),
                ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut err,
            );
            assert!(prep_miss.is_null());
            ibex_jsi_error_free(&mut err);

            // Multi-chunk prepare hit: rejects invalid chunk 1 in `prepare_prewarm_job`.
            assert!(ibex_jsi_prewarm_file(ibxb_ps.as_ptr().cast(), ibxb_ps.len()));
            let prep_hit = ibex_jsi_prepare_buffer(
                rt,
                ibxb.as_ptr(),
                ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut err,
            );
            assert!(prep_hit.is_null());
            ibex_jsi_error_free(&mut err);

            // Multi-chunk eval miss and prewarm hit both return chunk 1's entry value (7).
            ibex_jsi_clear_prewarm_cache();
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    ibxb.as_ptr(),
                    ibxb.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.data.number, 7.0);

            assert!(ibex_jsi_prewarm_file(ibxb_ps.as_ptr().cast(), ibxb_ps.len()));
            let job2 = PREWARM_CACHE.lock().unwrap().clone().unwrap();
            let slots2 = wait_stage1(&job2).unwrap();
            assert!(wait_or_verify_slot(&slots2[0]).is_ok());
            assert!(wait_or_verify_slot(&slots2[1]).is_err());
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    ibxb.as_ptr(),
                    ibxb.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.data.number, 7.0);

            // Multi-chunk Stage-1 corrupt chunk 1 returns "Invalid IBC chunk 1" on miss and hit.
            let bad_stage1_ibxb =
                ibex_bc::bundle::encode_ibxb(&[good_c0.as_slice(), b"NOT_IBC".as_slice()]).unwrap();
            let bad_s1_path = unique_tmp_path("ibxb-bad-stage1");
            std::fs::write(&bad_s1_path, &bad_stage1_ibxb).unwrap();
            let bad_s1_ps = bad_s1_path.to_str().unwrap();

            ibex_jsi_clear_prewarm_cache();
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    bad_stage1_ibxb.as_ptr(),
                    bad_stage1_ibxb.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_ERR_NATIVE
            );
            let msg_miss = std::str::from_utf8(std::slice::from_raw_parts(
                err.message.cast::<u8>(),
                err.message_len,
            ))
            .unwrap();
            assert!(msg_miss.contains("Invalid IBC chunk 1"), "unexpected error: {msg_miss}");
            ibex_jsi_error_free(&mut err);

            assert!(ibex_jsi_prewarm_file(bad_s1_ps.as_ptr().cast(), bad_s1_ps.len()));
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    bad_stage1_ibxb.as_ptr(),
                    bad_stage1_ibxb.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_ERR_NATIVE
            );
            let msg_hit = std::str::from_utf8(std::slice::from_raw_parts(
                err.message.cast::<u8>(),
                err.message_len,
            ))
            .unwrap();
            assert!(msg_hit.contains("Invalid IBC chunk 1"), "unexpected error: {msg_hit}");
            ibex_jsi_error_free(&mut err);

            // Multi-chunk JS throw in chunk 0 on prewarm hit aborts before chunk 1 runs.
            let throw_c0 = ibex_compile::compile_source(
                "globalThis.__after_throw = 0; throw new Error('chunk0 boom');",
                &ibex_compile::CompileOptions::classic_script(),
            )
            .unwrap();
            let set_c1 = ibex_compile::compile_source(
                "globalThis.__after_throw = 1;",
                &ibex_compile::CompileOptions::classic_script(),
            )
            .unwrap();
            let throw_ibxb =
                ibex_bc::bundle::encode_ibxb(&[throw_c0.as_slice(), set_c1.as_slice()]).unwrap();
            let throw_path = unique_tmp_path("ibxb-chunk0-throw");
            std::fs::write(&throw_path, &throw_ibxb).unwrap();
            let throw_ps = throw_path.to_str().unwrap();

            assert!(ibex_jsi_prewarm_file(throw_ps.as_ptr().cast(), throw_ps.len()));
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt,
                    throw_ibxb.as_ptr(),
                    throw_ibxb.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_ERR_JS
            );
            ibex_jsi_error_free(&mut err);
            assert_eq!((&*rt).vm_mut().get_global("__after_throw").as_f64(), Some(0.0));

            ibex_jsi_clear_prewarm_cache();
            ibex_jsi_runtime_destroy(rt);
            let _ = std::fs::remove_file(&ibxb_path);
            let _ = std::fs::remove_file(&bad_s1_path);
            let _ = std::fs::remove_file(&throw_path);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prewarm_rejects_invalid_paths_and_non_bytecode() {
        let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let path = unique_tmp_path("nonbc");
        std::fs::write(&path, b"console.log('hi');").unwrap();
        let path_str = path.to_str().unwrap();
        unsafe {
            assert!(!ibex_jsi_prewarm_file(std::ptr::null(), 0));
            assert!(!ibex_jsi_prewarm_file(
                path_str.as_ptr().cast::<c_char>(),
                path_str.len()
            ));
            let missing = "/nonexistent/ibex/bundle.ibc";
            assert!(!ibex_jsi_prewarm_file(
                missing.as_ptr().cast::<c_char>(),
                missing.len()
            ));
            ibex_jsi_clear_prewarm_cache();
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn bg_verified_slot_upgrades_loaded_module_without_blocking() {
        let ibc = ibex_compile::compile_source(
            "function helper(x) { return x + 1; } globalThis.__bg_helper = helper; 10",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let hv = HeaderVerifiedModule::verify(ModuleBytes::from(ibc)).unwrap();
        let slot = PrewarmSlot::new(hv);
        assert!(matches!(classify_slot_for_eval(&slot), EvalSlotAction::LiveBg(_)));

        let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig {
            lockdown: false,
            ..ibex_vm::VmConfig::default()
        })
        .unwrap();
        let res = vm
            .run_bg_verified_script_bytes(slot.bg.clone(), false, Value::UNDEFINED)
            .unwrap();
        assert_eq!(res.as_f64(), Some(10.0));
        assert!(!vm.modules[0].preverified);

        // Background verification finishes asynchronously and publishes completion.
        verify_slot(&slot);
        assert!(slot.bg.is_verified());

        // Calling a previously uncalled function in the loaded module upgrades it to `preverified`.
        let call_ibc = ibex_compile::compile_source(
            "globalThis.__bg_helper(41)",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let call_mod = VerifiedModule::from_bytes(call_ibc).unwrap();
        assert_eq!(vm.run_verified_script(&call_mod, false).unwrap().as_f64(), Some(42.0));
        assert!(vm.modules[0].preverified);
    }

    fn make_pending_prewarm_job(chunks: &[&[u8]]) -> (Vec<u8>, Arc<PrewarmJob>) {
        let bytes = if chunks.len() == 1 {
            chunks[0].to_vec()
        } else {
            ibex_bc::bundle::encode_ibxb(chunks).unwrap()
        };
        let root = ModuleBytes::from(bytes.clone());
        let hvs = decode_precompiled_chunks(&root).unwrap();
        let slots: Vec<Arc<PrewarmSlot>> = hvs
            .into_iter()
            .map(|hv| Arc::new(PrewarmSlot::new(hv)))
            .collect();
        let job = Arc::new(PrewarmJob {
            file_id: FileIdentity {
                #[cfg(unix)]
                dev: 0,
                #[cfg(unix)]
                ino: 0,
                #[cfg(not(unix))]
                path: String::new(),
                len: bytes.len() as u64,
                mtime: None,
            },
            root,
            stage1: (Mutex::new(Stage1State::Ready(Ok(slots))), Condvar::new()),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        (bytes, job)
    }

    #[test]
    fn live_bg_cancel_lifecycle_registers_cancels_on_destroy_throw_and_prunes() {
        let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ok_a = ibex_compile::compile_source(
            "globalThis.__bg_a = 10; 10",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let ok_b = ibex_compile::compile_source(
            "globalThis.__bg_b = 20; 20",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let ok_c = ibex_compile::compile_source(
            "globalThis.__bg_c = 30; 30",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let boom = ibex_compile::compile_source(
            "throw new Error('later chunk boom');",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();

        unsafe {
            ibex_jsi_clear_prewarm_cache();

            // 1. Successful eval with pending slots registers the cancel token, leaves
            // `cancelled == false` (even if `clear_prewarm_cache` is called later), and
            // `ibex_jsi_runtime_destroy` sets `cancelled == true`.
            let rt1 = ibex_jsi_runtime_create(0);
            let (bytes1, job1) = make_pending_prewarm_job(&[ok_a.as_slice()]);
            let worker_ref1 = Arc::clone(&job1);
            *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(job1);

            let mut val = IbexJsiValue::UNDEFINED;
            let mut err = IbexJsiError::EMPTY;
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt1,
                    bytes1.as_ptr(),
                    bytes1.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!(val.data.number, 10.0);
            assert_eq!((&*rt1).active_prewarm_cancels.borrow().len(), 1);
            assert!(Arc::ptr_eq(
                &(&*rt1).active_prewarm_cancels.borrow()[0],
                &worker_ref1.cancelled
            ));
            assert!(!worker_ref1.cancelled.load(Ordering::Relaxed));

            // Clearing the prewarm cache does not stop a job already claimed by a runtime.
            ibex_jsi_clear_prewarm_cache();
            assert!(!worker_ref1.cancelled.load(Ordering::Relaxed));

            ibex_jsi_runtime_destroy(rt1);
            assert!(worker_ref1.cancelled.load(Ordering::Relaxed));

            // 2. Throw in a later chunk cancels the job immediately and registers nothing.
            let rt2 = ibex_jsi_runtime_create(0);
            let (throw_bytes, throw_job) =
                make_pending_prewarm_job(&[ok_a.as_slice(), boom.as_slice()]);
            let throw_cancel = Arc::clone(&throw_job.cancelled);
            *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(throw_job);

            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt2,
                    throw_bytes.as_ptr(),
                    throw_bytes.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_ERR_JS
            );
            ibex_jsi_error_free(&mut err);
            assert!(throw_cancel.load(Ordering::Relaxed));
            assert!((&*rt2).active_prewarm_cancels.borrow().is_empty());

            // 3. A second eval prunes tokens of already-finished jobs (strong_count == 1)
            // while retaining still-live tokens (strong_count > 1).
            let (done_bytes, done_job) = make_pending_prewarm_job(&[ok_a.as_slice()]);
            let done_weak = Arc::downgrade(&done_job.cancelled);
            *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(done_job);
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt2,
                    done_bytes.as_ptr(),
                    done_bytes.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 1);
            assert!(done_weak.upgrade().is_some());

            let (live_bytes_b, live_job_b) = make_pending_prewarm_job(&[ok_b.as_slice()]);
            let live_worker_b = Arc::clone(&live_job_b);
            *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(live_job_b);
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt2,
                    live_bytes_b.as_ptr(),
                    live_bytes_b.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert!(done_weak.upgrade().is_none());
            assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 1);
            assert!(Arc::ptr_eq(
                &(&*rt2).active_prewarm_cancels.borrow()[0],
                &live_worker_b.cancelled
            ));

            let (live_bytes_c, live_job_c) = make_pending_prewarm_job(&[ok_c.as_slice()]);
            let live_worker_c = Arc::clone(&live_job_c);
            *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(live_job_c);
            assert_eq!(
                ibex_jsi_eval_buffer(
                    rt2,
                    live_bytes_c.as_ptr(),
                    live_bytes_c.len(),
                    None,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &mut val,
                    &mut err,
                ),
                IBEX_JSI_OK
            );
            assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 2);
            assert!(!live_worker_b.cancelled.load(Ordering::Relaxed));
            assert!(!live_worker_c.cancelled.load(Ordering::Relaxed));

            ibex_jsi_runtime_destroy(rt2);
            assert!(live_worker_b.cancelled.load(Ordering::Relaxed));
            assert!(live_worker_c.cancelled.load(Ordering::Relaxed));
            ibex_jsi_clear_prewarm_cache();
        }
    }
}
