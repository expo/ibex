//! Parallel Stage-2 verification and asynchronous read-only bundle prewarming for `ibex-jsi`.
//!
//! React Native apps shipping multi-chunk `IBXB` bundles have tens of milliseconds of idle
//! multi-core headroom between `didFinishLaunching` / `createJSRuntimeFactory` and
//! `evaluateJavaScript`. Prewarming maps the immutable `.ibc` / `IBXB` file read-only and
//! Stage-1 + Stage-2 verifies every chunk in parallel into `VerifiedModule`s (which drop
//! temporary `VerifyCache` tables immediately while keeping `FuncExecMeta` and `IcArena` lazy).
//! When `ibex_jsi_eval_buffer` / `ibex_jsi_eval` later receives identical bytes (verified by
//! exact byte-for-byte equality), it runs the pre-verified modules with zero Stage-2 overhead
//! on the JS thread. Even without explicit prewarming, multi-chunk `IBXB` bundles pipeline
//! Stage-2 verification across background cores while chunk 0 runs.
//!
//! @ref LLP 0038#1-architecture -- parallel multi-chunk verification and bundle prewarm

use crate::error::{IBEX_JSI_OK, IbexJsiError, IbexJsiValue, set_native_error, set_vm_error};
use crate::handles::IbexJsiRuntime;
use ibex_bc::bundle::{IBXB_MAGIC, decode_ibxb};
use ibex_bc::format::IBC_MAGIC;
use ibex_value::Value;
use ibex_vm::VerifiedModule;
use ibex_vm::modules_rt::{HeaderVerifiedModule, ModuleBytes};
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const MAX_VERIFY_WORKERS: usize = 6;
const MAX_PREWARM_WORKERS: usize = 5;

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
    // Leave 1 core free for the host app's high-priority UI main thread while keeping
    // default QoS so a P-core can accelerate verification before evaluateJavaScript().
    let budget = avail.saturating_sub(1).max(1);
    chunk_count.min(budget).clamp(1, MAX_PREWARM_WORKERS)
}

enum ChunkSlot {
    Pending(HeaderVerifiedModule),
    InProgress,
    Ready(Result<VerifiedModule, String>),
}

type SharedChunkSlot = (Mutex<ChunkSlot>, Condvar);

fn verify_slot(slot: &SharedChunkSlot) {
    let hv = {
        let mut guard = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        let state = std::mem::replace(&mut *guard, ChunkSlot::InProgress);
        match state {
            ChunkSlot::Pending(hv) => hv,
            other => {
                *guard = other;
                return;
            }
        }
    };
    let res = VerifiedModule::from_header_verified(hv).map_err(|e| e.to_string());
    let mut guard = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    *guard = ChunkSlot::Ready(res);
    slot.1.notify_all();
}

fn wait_or_verify_slot(slot: &SharedChunkSlot) -> Result<VerifiedModule, String> {
    let mut guard = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match &*guard {
            ChunkSlot::Ready(res) => return res.clone(),
            ChunkSlot::Pending(_) => {
                let ChunkSlot::Pending(hv) = std::mem::replace(&mut *guard, ChunkSlot::InProgress)
                else {
                    unreachable!();
                };
                drop(guard);
                let res = VerifiedModule::from_header_verified(hv).map_err(|e| e.to_string());
                let mut done = slot.0.lock().unwrap_or_else(|e| e.into_inner());
                *done = ChunkSlot::Ready(res.clone());
                slot.1.notify_all();
                return res;
            }
            ChunkSlot::InProgress => {
                guard = slot.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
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
    let slots: Vec<SharedChunkSlot> = chunks
        .into_iter()
        .map(|hv| (Mutex::new(ChunkSlot::Pending(hv)), Condvar::new()))
        .collect();
    let n = slots.len();
    let workers = worker_count(n);
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);

    let run_worker = || {
        while !failed.load(Ordering::Relaxed) {
            let idx = next.fetch_add(1, Ordering::Relaxed);
            if idx >= n {
                break;
            }
            verify_slot(&slots[idx]);
            let guard = slots[idx].0.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(&*guard, ChunkSlot::Ready(Err(_))) {
                failed.store(true, Ordering::Relaxed);
                break;
            }
        }
    };

    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(run_worker);
        }
        run_worker();
    });

    let mut out = Vec::with_capacity(n);
    for slot in slots {
        out.push(wait_or_verify_slot(&slot)?);
    }
    Ok(out)
}

/// Evaluate multiple Stage-1 header-verified chunks while pipelining Stage-2 verification of
/// later chunks on background cores (dropping temporary `VerifyCache` per chunk).
pub(crate) unsafe fn eval_chunks_pipelined(
    rt: &IbexJsiRuntime,
    chunks: Vec<HeaderVerifiedModule>,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    let n = chunks.len();
    debug_assert!(n > 1);
    let slots: Vec<SharedChunkSlot> = chunks
        .into_iter()
        .map(|hv| (Mutex::new(ChunkSlot::Pending(hv)), Condvar::new()))
        .collect();
    let workers = worker_count(n);
    let next_bg = AtomicUsize::new(1);
    let cancelled = AtomicBool::new(false);

    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(|| {
                while !cancelled.load(Ordering::Relaxed) {
                    let idx = next_bg.fetch_add(1, Ordering::Relaxed);
                    if idx >= n {
                        break;
                    }
                    verify_slot(&slots[idx]);
                }
            });
        }

        let mut last_val = Value::UNDEFINED;
        for slot in &slots {
            let vm_mod = match wait_or_verify_slot(slot) {
                Ok(m) => m,
                Err(msg) => {
                    cancelled.store(true, Ordering::Relaxed);
                    return unsafe { set_native_error(err, &msg) };
                }
            };
            match rt.vm_mut().run_verified_script(&vm_mod, false) {
                Ok(v) => last_val = v,
                Err(vm_err) => {
                    cancelled.store(true, Ordering::Relaxed);
                    return unsafe { set_vm_error(rt, err, vm_err) };
                }
            }
        }
        cancelled.store(true, Ordering::Relaxed);
        unsafe { *out = rt.box_value(last_val) };
        IBEX_JSI_OK
    })
}

enum Stage1State {
    Pending,
    Ready(Result<Vec<Arc<SharedChunkSlot>>, String>),
}

struct PrewarmJob {
    root: ModuleBytes,
    stage1: (Mutex<Stage1State>, Condvar),
    cancelled: AtomicBool,
}

static PREWARM_CACHE: Mutex<Option<Arc<PrewarmJob>>> = Mutex::new(None);

fn decode_prewarm_chunks(root: &ModuleBytes) -> Result<Vec<HeaderVerifiedModule>, String> {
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

fn run_prewarm_job(job: Arc<PrewarmJob>) {
    if job.cancelled.load(Ordering::Relaxed) {
        let mut g = job.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
        *g = Stage1State::Ready(Err("Prewarm cancelled".into()));
        job.stage1.1.notify_all();
        return;
    }
    let stage1_res = decode_prewarm_chunks(&job.root).map(|chunks| {
        chunks
            .into_iter()
            .map(|hv| Arc::new((Mutex::new(ChunkSlot::Pending(hv)), Condvar::new())))
            .collect::<Vec<_>>()
    });
    let slots = {
        let mut g = job.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
        let cloned = stage1_res.as_ref().ok().cloned();
        *g = Stage1State::Ready(stage1_res);
        job.stage1.1.notify_all();
        match cloned {
            Some(s) => s,
            None => return,
        }
    };
    let n = slots.len();
    if n == 0 {
        return;
    }
    let workers = prewarm_worker_count(n);
    let next = AtomicUsize::new(0);
    let run_worker = || {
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
            for _ in 1..workers {
                scope.spawn(run_worker);
            }
            run_worker();
        });
    }
}

#[cfg(unix)]
fn map_immutable_file(path: &std::path::Path) -> Option<ModuleBytes> {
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

    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let len_u64 = meta.len();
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
fn map_immutable_file(path: &std::path::Path) -> Option<ModuleBytes> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 4 || bytes.len() > isize::MAX as usize {
        return None;
    }
    Some(ModuleBytes::from(bytes))
}

fn is_precompiled_magic(bytes: &[u8]) -> bool {
    (bytes.len() >= IBXB_MAGIC.len() && bytes[..IBXB_MAGIC.len()] == IBXB_MAGIC)
        || (bytes.len() >= IBC_MAGIC.len() && bytes[..IBC_MAGIC.len()] == IBC_MAGIC)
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
    // Exact byte-for-byte authentication outside the global cache lock (~0.26 ms for 14.8 MB).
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

/// Execute a previously matched prewarm job on `rt`.
pub(crate) unsafe fn eval_prewarm_job(
    rt: &IbexJsiRuntime,
    matched: MatchedPrewarm,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    let candidate = matched.0;
    let slots = {
        let mut guard = candidate.stage1.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*guard {
                Stage1State::Ready(Ok(slots)) => break slots.clone(),
                Stage1State::Ready(Err(msg)) => {
                    return unsafe { set_native_error(err, msg) };
                }
                Stage1State::Pending => {
                    guard = candidate
                        .stage1
                        .1
                        .wait(guard)
                        .unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    };

    let mut last_val = Value::UNDEFINED;
    for slot in &slots {
        let vm_mod = match wait_or_verify_slot(slot) {
            Ok(m) => m,
            Err(msg) => {
                candidate.cancelled.store(true, Ordering::Relaxed);
                return unsafe { set_native_error(err, &msg) };
            }
        };
        match rt.vm_mut().run_verified_script(&vm_mod, false) {
            Ok(v) => last_val = v,
            Err(vm_err) => {
                candidate.cancelled.store(true, Ordering::Relaxed);
                return unsafe { set_vm_error(rt, err, vm_err) };
            }
        }
    }
    unsafe { *out = rt.box_value(last_val) };
    IBEX_JSI_OK
}

/// Begin asynchronous read-only mmap + parallel Stage-2 verification of an immutable `.ibc` or
/// `IBXB` bundle file on background threads. Returns `true` if prewarm started successfully.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_prewarm_file(path: *const c_char, path_len: usize) -> bool {
    if path.is_null() || path_len == 0 || path_len > isize::MAX as usize {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(path.cast::<u8>(), path_len) };
    let Ok(path_str) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Some(root) = map_immutable_file(std::path::Path::new(path_str)) else {
        return false;
    };
    if !is_precompiled_magic(&root) {
        return false;
    }
    let job = Arc::new(PrewarmJob {
        root,
        stage1: (Mutex::new(Stage1State::Pending), Condvar::new()),
        cancelled: AtomicBool::new(false),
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
    use crate::error::{IBEX_JSI_NUMBER, IbexJsiError, IbexJsiValue, ibex_jsi_error_free};
    use crate::{ibex_jsi_eval_buffer, ibex_jsi_runtime_create, ibex_jsi_runtime_destroy};
    use std::ffi::c_void;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn prewarm_file_hits_matching_ibxb_and_misses_modified_bytes() {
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
        let mut path = std::env::temp_dir();
        path.push(format!("ibex-jsi-prewarm-test-{}.ibc", std::process::id()));
        std::fs::write(&path, &bundle).unwrap();
        let path_str = path.to_str().unwrap();

        unsafe extern "C" fn drop_counter(ctx: *mut c_void) {
            unsafe { &*(ctx as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
        }

        unsafe {
            assert!(ibex_jsi_prewarm_file(
                path_str.as_ptr().cast::<c_char>(),
                path_str.len()
            ));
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
    fn prewarm_rejects_invalid_paths_and_non_bytecode() {
        let mut path = std::env::temp_dir();
        path.push(format!("ibex-jsi-nonbc-test-{}.js", std::process::id()));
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
}
