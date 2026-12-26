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
use crate::host_bridge::IbexJsiDestroyFn;
use ibex_bc::bundle::{IBXB_MAGIC, decode_ibxb};
use ibex_bc::format::IBC_MAGIC;
use ibex_value::Value;
use ibex_vm::VerifiedModule;
use ibex_vm::modules_rt::{BgVerifiedModule, HeaderVerifiedModule, ModuleBytes};
use std::ffi::{c_char, c_void};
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

#[cfg(target_os = "android")]
fn set_prewarm_thread_qos() {
    // Lower Stage-2 background prewarm threads to `ANDROID_PRIORITY_BACKGROUND` (nice +10)
    // as a scheduler hint favoring LITTLE cores and limiting contention with UI and JS startup.
    // On Linux/Android, `setpriority(PRIO_PROCESS, 0, prio)` adjusts only the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS as _, 0, 10);
    }
}

#[cfg(not(any(target_vendor = "apple", target_os = "android")))]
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
    // Keep background prewarm bounded to at most 4 background-priority workers so the
    // scheduler can favor Efficiency / LITTLE cores and limit contention with UI launch and JS.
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

#[derive(Clone, PartialEq, Eq)]
enum PrewarmIdentity {
    File(FileIdentity),
    External,
}

enum Stage1State {
    Pending,
    Ready(Result<Vec<Arc<PrewarmSlot>>, String>),
}

struct PrewarmJob {
    identity: PrewarmIdentity,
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
    // Keep default thread priority during Stage-1 header verification because `eval` and `prepare`
    // wait on `wait_stage1`. Workers lower priority in `run_worker` once Stage-2 begins.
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

fn start_prewarm_job(identity: PrewarmIdentity, root: ModuleBytes) -> bool {
    let job = Arc::new(PrewarmJob {
        identity,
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
    // Release `PREWARM_CACHE` before dropping `prev` because dropping the last `Arc<PrewarmJob>`
    // can invoke an external `drop_fn` (which may take locks or call into prewarm APIs).
    let prev = PREWARM_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(job);
    if let Some(prev) = prev {
        prev.cancelled.store(true, Ordering::Relaxed);
    }
    true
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
        if guard.as_ref().is_some_and(|j| {
            matches!(&j.identity, PrewarmIdentity::File(f) if *f == fid)
                && !j.cancelled.load(Ordering::Relaxed)
        }) {
            return true;
        }
    }
    let Some(root) = map_open_file(file, meta.len()) else {
        return false;
    };
    if !is_precompiled_magic(&root) {
        return false;
    }
    start_prewarm_job(PrewarmIdentity::File(fid), root)
}

/// Begin asynchronous parallel Stage-1 + Stage-2 verification of an immutable external `.ibc` or
/// `IBXB` buffer (such as an Android `AAsset` buffer from `AAsset_getBuffer`).
///
/// When `drop_fn` is non-null, Rust unconditionally takes ownership of `(drop_fn, drop_ctx)` on
/// entry and invokes `drop_fn(drop_ctx)` once no cached job, active prewarm worker, runtime, or
/// prepared script references the buffer (or immediately before returning `false` on invalid
/// arguments, non-bytecode input, or thread-spawn failure). `drop_fn(drop_ctx)` must be
/// thread-safe and must not unwind (`ModuleBytes::from_external`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prewarm_buffer(
    data: *const u8,
    len: usize,
    drop_fn: Option<IbexJsiDestroyFn>,
    drop_ctx: *mut c_void,
) -> bool {
    struct ExternalDropGuard {
        drop_fn: Option<IbexJsiDestroyFn>,
        drop_ctx: *mut c_void,
    }
    impl Drop for ExternalDropGuard {
        fn drop(&mut self) {
            if let Some(f) = self.drop_fn.take() {
                unsafe { f(self.drop_ctx) };
            }
        }
    }
    let mut guard = ExternalDropGuard { drop_fn, drop_ctx };
    if data.is_null() || len < 4 || len > isize::MAX as usize {
        return false;
    }
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    if !is_precompiled_magic(slice) {
        return false;
    }
    let root = if let Some(f) = guard.drop_fn.take() {
        // SAFETY: caller guarantees `data..data+len` stays valid and immutable until `f(drop_ctx)`
        // runs once all `ModuleBytes` clones drop, and `f` is thread-safe and non-unwinding.
        unsafe { ModuleBytes::from_external(data, len, f, guard.drop_ctx) }
    } else {
        ModuleBytes::from(slice)
    };
    start_prewarm_job(PrewarmIdentity::External, root)
}

/// Evict and cancel any cached prewarmed bundle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_clear_prewarm_cache() {
    // Drop `prev` outside `PREWARM_CACHE` so external `drop_fn` callbacks never run under the lock.
    let prev = PREWARM_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(prev) = prev {
        prev.cancelled.store(true, Ordering::Relaxed);
    }
}

#[cfg(all(test, feature = "compiler"))]
#[path = "prewarm_tests.rs"]
mod tests;
