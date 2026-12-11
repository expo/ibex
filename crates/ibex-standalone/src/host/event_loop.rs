//! Unified single-threaded `EventLoop` for `ibex-standalone` (`LLP 0019`).
//!
//! Zero `tokio` / `mio` bytes in the default `cli` stub:
//! - Monotonic timer min-heap (`setTimeout`/`setInterval`/`setImmediate`, `.ref()`/`.unref()`).
//! - Channel (`std::sync::mpsc`) fed by lazy helper threads: live non-EOF `process.stdin` chunks
//!   (unblocking MCP `StdioServerTransport` & `node:readline`), real async `child_process.spawn`
//!   pipe readers, and — when `#[cfg(feature = "net")]` is enabled — the dedicated `tokio`/`hyper`
//!   networking thread.
//! - Rejects `--snapshot` (`IBS0`) capture whenever any live timer/stdin/child/net handle exists.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::io::{self, Read};
#[cfg(not(unix))]
use std::process::Child;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
#[cfg(not(feature = "net"))]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(feature = "net")]
use crate::host::http_server_ops::{HttpServerControl, HttpServerEvent};
#[cfg(feature = "net")]
use crate::host::net_ops::NetEvent;
#[cfg(feature = "net")]
use crate::host::ws_ops::WsEvent;
#[cfg(feature = "net")]
use tokio::sync::mpsc as tokio_mpsc;

/// Unified host-event sender (`tokio::sync::mpsc::UnboundedSender` under `+net` so the
/// single-threaded Tokio reactor parks directly on external events without polling, and
/// `std::sync::mpsc::Sender` under `-net` so `cli`/`crypto` link 0 bytes of Tokio).
#[cfg(feature = "net")]
pub type HostEventSender = tokio_mpsc::UnboundedSender<HostEvent>;
#[cfg(not(feature = "net"))]
pub type HostEventSender = Sender<HostEvent>;

/// Thread-local single-threaded Tokio reactor (`current_thread` + `LocalSet`) owned by the VM
/// thread when `#[cfg(feature = "net")]` is enabled (`LLP 0031` Phase 2A).
///
/// Wrapped in `Rc<LocalNetReactor>` so `poll_ready` / `wait_next` release the TLS `RefCell`
/// borrow before polling futures — allowing tasks to re-entrantly call `spawn_local_net` without
/// `RefCell` borrow panics.
///
/// Lazily constructed on first `fetch()` / `WebSocket` / `Ibex.serve()` call (or first `+net`
/// `wait_next_bounded` park).
#[cfg(feature = "net")]
pub struct LocalNetReactor {
    /// Drop `local` BEFORE `rt`: dropping a `LocalSet` while Tokio's runtime context TLS is
    /// already torn down (during `std::process::exit`) would panic if `rt` dropped first!
    local: std::cell::RefCell<Option<tokio::task::LocalSet>>,
    rt: std::cell::RefCell<Option<tokio::runtime::Runtime>>,
    owner_id: u64,
}

#[cfg(feature = "net")]
impl Drop for LocalNetReactor {
    fn drop(&mut self) {
        self.shutdown_inner(false);
    }
}

#[cfg(feature = "net")]
impl LocalNetReactor {
    fn shutdown_inner(&self, background: bool) {
        if let Some(rt) = self.rt.borrow_mut().take() {
            if let Some(local) = self.local.borrow_mut().take() {
                let _guard = rt.enter();
                drop(local);
            }
            if background {
                // Non-blocking teardown for `process.exit()` so pending Tokio blocking jobs
                // (e.g., DNS resolver threads) cannot stall process termination indefinitely!
                rt.shutdown_background();
            } else {
                drop(rt);
            }
        } else {
            let _ = self.local.borrow_mut().take();
        }
    }

    pub fn new(owner_id: u64) -> Self {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("failed to build ibex-standalone local tokio current_thread runtime");
        Self {
            local: std::cell::RefCell::new(Some(tokio::task::LocalSet::new())),
            rt: std::cell::RefCell::new(Some(rt)),
            owner_id,
        }
    }

    pub fn spawn_local<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + 'static,
    {
        if let Some(local) = self.local.borrow().as_ref() {
            local.spawn_local(fut);
        }
    }

    /// Non-blocking poll of ready Tokio I/O and local tasks (advances accept/read/write/backpressure
    /// tasks on the VM thread without parking). Skips cleanly if already inside an outer Tokio
    /// runtime context (avoiding nested `block_on` panics).
    pub fn poll_ready(&self) {
        if tokio::runtime::Handle::try_current().is_ok() {
            return;
        }
        let rt_guard = self.rt.borrow();
        let local_guard = self.local.borrow();
        if let (Some(rt), Some(local)) = (rt_guard.as_ref(), local_guard.as_ref()) {
            rt.block_on(local.run_until(async {
                // Bounded ready-task pump: up to 8 yields so multi-hop local loopback
                // pipelines (fetch -> dial -> accept -> request -> respond -> flush) advance
                // without starving `pump_once(vm, None)`.
                for _ in 0..8 {
                    tokio::task::yield_now().await;
                }
            }));
        }
    }

    /// Park on BOTH Tokio's OS reactor (epoll/kqueue) AND external `HostEvent`s (`stdin`,
    /// `child_process`, `Signal`, embedder `Wake`) up to `timeout` — zero polling, zero extra OS threads!
    pub fn wait_next(
        &self,
        rx: &mut tokio_mpsc::UnboundedReceiver<HostEvent>,
        timeout: Duration,
    ) -> Option<HostEvent> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return rx.try_recv().ok();
        }
        let rt_guard = self.rt.borrow();
        let local_guard = self.local.borrow();
        let (Some(rt), Some(local)) = (rt_guard.as_ref(), local_guard.as_ref()) else {
            return None;
        };
        if timeout.is_zero() {
            return rt.block_on(local.run_until(async {
                tokio::task::yield_now().await;
                rx.try_recv().ok()
            }));
        }
        rt.block_on(local.run_until(async {
            tokio::select! {
                biased;
                ev = rx.recv() => ev,
                _ = tokio::time::sleep(timeout) => None,
            }
        }))
    }
}

#[cfg(feature = "net")]
impl Default for LocalNetReactor {
    fn default() -> Self {
        Self::new(0)
    }
}

#[cfg(feature = "net")]
thread_local! {
    static LOCAL_NET_REACTOR: std::cell::RefCell<Option<std::rc::Rc<LocalNetReactor>>> =
        const { std::cell::RefCell::new(None) };
    static CURRENT_REACTOR_OWNER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static NEXT_REACTOR_OWNER: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

/// Allocate and activate a fresh per-`CliHostHandle` owner token for this thread's reactor.
#[cfg(feature = "net")]
pub fn begin_reactor_owner() -> u64 {
    let id = NEXT_REACTOR_OWNER.with(|n| {
        let cur = n.get();
        n.set(cur.wrapping_add(1).max(1));
        cur
    });
    CURRENT_REACTOR_OWNER.with(|c| c.set(id));
    id
}

#[cfg(feature = "net")]
fn get_or_init_local_reactor() -> std::rc::Rc<LocalNetReactor> {
    LOCAL_NET_REACTOR.with(|cell| {
        let mut opt = cell.borrow_mut();
        if let Some(rc) = opt.as_ref() {
            return std::rc::Rc::clone(rc);
        }
        let owner = CURRENT_REACTOR_OWNER.with(|c| c.get());
        let rc = std::rc::Rc::new(LocalNetReactor::new(owner));
        *opt = Some(std::rc::Rc::clone(&rc));
        rc
    })
}

/// Spawn a `!Send`-capable async task onto the VM thread's lazy single-threaded Tokio `LocalSet`.
/// Releases the TLS `RefCell` borrow before invoking `spawn_local`, so tasks polled inside
/// `poll_ready`/`wait_next` can safely call `spawn_local_net` re-entrantly.
#[cfg(feature = "net")]
pub fn spawn_local_net<F>(fut: F)
where
    F: std::future::Future<Output = ()> + 'static,
{
    let reactor = get_or_init_local_reactor();
    reactor.spawn_local(fut);
}

/// Poll any ready local Tokio tasks on the VM thread without blocking (no-op if never started).
#[cfg(feature = "net")]
pub fn poll_local_net_ready() {
    let reactor_opt = LOCAL_NET_REACTOR.with(|cell| cell.borrow().clone());
    if let Some(reactor) = reactor_opt {
        reactor.poll_ready();
    }
}

/// Reset the VM thread's local Tokio reactor and HTTP keep-alive pool.
/// If `owner_filter` is `Some(id)`, tears down only if `id` is the active owner (so dropping an
/// older `CliHostHandle` cannot cancel a newer VM's live network tasks on the same thread!).
/// When `background` is `true` (used by `process.exit`), calls `Runtime::shutdown_background()`.
#[cfg(feature = "net")]
pub fn reset_local_net_reactor_for(owner_filter: Option<u64>, background: bool) {
    let taken = LOCAL_NET_REACTOR
        .try_with(|cell| {
            let Ok(mut opt) = cell.try_borrow_mut() else {
                return None;
            };
            if let Some(req_owner) = owner_filter
                && let Some(rc) = opt.as_ref()
                && rc.owner_id != req_owner
            {
                return None;
            }
            opt.take()
        })
        .ok()
        .flatten();
    if let Some(rc) = taken {
        super::net_ops::reset_http_conn_pool();
        rc.shutdown_inner(background);
    } else if owner_filter.is_none() {
        super::net_ops::reset_http_conn_pool();
    }
}

/// Reset the VM thread's local Tokio reactor unconditionally (drops pending tasks cleanly on reset).
#[cfg(feature = "net")]
pub fn reset_local_net_reactor() {
    reset_local_net_reactor_for(None, false);
}

/// Events delivered from background helper threads into the single-threaded VM turn loop.
pub enum HostEvent {
    StdinChunk(Vec<u8>),
    StdinEof,
    ChildStdout(u64, Vec<u8>),
    ChildStderr(u64, Vec<u8>),
    ChildExit(u64, i32),
    ChildError(u64, String),
    Signal(&'static str),
    #[cfg(feature = "net")]
    Net(NetEvent),
    #[cfg(feature = "net")]
    Ws(WsEvent),
    #[cfg(feature = "net")]
    HttpServer(HttpServerEvent),
    /// Embedder wake signal (e.g., inbound Contract `Call` or shutdown request).
    Wake,
}

#[derive(Eq, PartialEq)]
struct TimerHeapEntry {
    deadline: Instant,
    seq: u64,
    id: u64,
}

impl Ord for TimerHeapEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.deadline
            .cmp(&other.deadline)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

impl PartialOrd for TimerHeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

struct TimerMeta {
    interval_ms: Option<u64>,
    refed: bool,
}

pub struct ChildControl {
    pub stdin: Option<ChildStdin>,
    #[cfg(unix)]
    pub pid: u32,
    #[cfg(unix)]
    pub reaped: Arc<Mutex<bool>>,
    #[cfg(not(unix))]
    pub child: Arc<Mutex<Option<Child>>>,
}

pub struct EventLoop {
    tx: HostEventSender,
    #[cfg(feature = "net")]
    rx: tokio_mpsc::UnboundedReceiver<HostEvent>,
    #[cfg(not(feature = "net"))]
    rx: Receiver<HostEvent>,
    next_timer_id: u64,
    next_seq: u64,
    heap: BinaryHeap<Reverse<TimerHeapEntry>>,
    timers: HashMap<u64, TimerMeta>,
    cancelled: HashSet<u64>,
    ref_timers: usize,
    stdin_started: bool,
    stdin_refed: bool,
    stdin_eof: bool,
    next_child_id: u64,
    pub children: HashMap<u64, ChildControl>,
    active_net_handles: usize,
    #[cfg(feature = "net")]
    pub http_servers: HashMap<u64, HttpServerControl>,
    #[cfg(feature = "net")]
    pub in_flight_http_requests: usize,
}

impl EventLoop {
    pub fn new() -> Self {
        #[cfg(feature = "net")]
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        #[cfg(not(feature = "net"))]
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            next_timer_id: 1,
            next_seq: 1,
            heap: BinaryHeap::new(),
            timers: HashMap::new(),
            cancelled: HashSet::new(),
            ref_timers: 0,
            stdin_started: false,
            stdin_refed: false,
            stdin_eof: false,
            next_child_id: 1,
            children: HashMap::new(),
            active_net_handles: 0,
            #[cfg(feature = "net")]
            http_servers: HashMap::new(),
            #[cfg(feature = "net")]
            in_flight_http_requests: 0,
        }
    }

    pub fn shutdown_http_servers(&mut self) {
        #[cfg(feature = "net")]
        {
            for (_, mut ctrl) in self.http_servers.drain() {
                ctrl.trigger_shutdown(true);
            }
            self.in_flight_http_requests = 0;
        }
    }

    pub fn reset(&mut self) {
        self.shutdown_http_servers();
        #[cfg(feature = "net")]
        reset_local_net_reactor();
        *self = Self::new();
    }

    pub fn sender(&self) -> HostEventSender {
        self.tx.clone()
    }

    pub fn schedule_timer(&mut self, delay_ms: u64, repeat: bool) -> u64 {
        const MAX_TIMER_DELAY_MS: u64 = i32::MAX as u64;
        let clamped_ms = delay_ms.min(MAX_TIMER_DELAY_MS);
        let id = self.next_timer_id;
        self.next_timer_id += 1;
        let seq = self.next_seq;
        self.next_seq += 1;
        let now = Instant::now();
        let deadline = now
            .checked_add(Duration::from_millis(clamped_ms))
            .unwrap_or(now);
        self.timers.insert(
            id,
            TimerMeta {
                interval_ms: if repeat { Some(clamped_ms.max(1)) } else { None },
                refed: true,
            },
        );
        self.ref_timers += 1;
        self.heap.push(Reverse(TimerHeapEntry { deadline, seq, id }));
        id
    }

    pub fn cancel_timer(&mut self, id: u64) {
        if let Some(meta) = self.timers.remove(&id) {
            if meta.refed {
                self.ref_timers = self.ref_timers.saturating_sub(1);
            }
            self.cancelled.insert(id);
        }
    }

    pub fn set_timer_ref(&mut self, id: u64, refed: bool) {
        if let Some(meta) = self.timers.get_mut(&id)
            && meta.refed != refed
        {
            meta.refed = refed;
            if refed {
                self.ref_timers += 1;
            } else {
                self.ref_timers = self.ref_timers.saturating_sub(1);
            }
        }
    }

    /// Pop all timers whose deadline is `<= now` (re-arming `setInterval` timers automatically).
    pub fn pop_due_timers(&mut self) -> Vec<u64> {
        let now = Instant::now();
        let mut due = Vec::new();
        while let Some(Reverse(top)) = self.heap.peek() {
            if top.deadline > now {
                break;
            }
            let Reverse(entry) = self.heap.pop().unwrap();
            if self.cancelled.remove(&entry.id) {
                continue;
            }
            let Some(meta) = self.timers.get(&entry.id) else {
                continue;
            };
            if let Some(ms) = meta.interval_ms {
                let seq = self.next_seq;
                self.next_seq += 1;
                let deadline = now
                    .checked_add(Duration::from_millis(ms.min(i32::MAX as u64)))
                    .unwrap_or(now);
                self.heap.push(Reverse(TimerHeapEntry {
                    deadline,
                    seq,
                    id: entry.id,
                }));
            } else {
                if meta.refed {
                    self.ref_timers = self.ref_timers.saturating_sub(1);
                }
                self.timers.remove(&entry.id);
            }
            due.push(entry.id);
        }
        due
    }

    pub fn next_timer_wait(&mut self) -> Option<Duration> {
        while let Some(Reverse(top)) = self.heap.peek() {
            if !self.timers.contains_key(&top.id) {
                let Reverse(e) = self.heap.pop().unwrap();
                self.cancelled.remove(&e.id);
                continue;
            }
            let now = Instant::now();
            return Some(top.deadline.saturating_duration_since(now));
        }
        None
    }

    /// Start the lazy incremental non-EOF `stdin` reader thread (reads chunks, never waits for EOF).
    pub fn start_stdin(&mut self) {
        if self.stdin_started {
            if !self.stdin_eof {
                self.stdin_refed = true;
            }
            return;
        }
        self.stdin_started = true;
        self.stdin_refed = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = [0u8; 8192];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => {
                        let _ = tx.send(HostEvent::StdinEof);
                        break;
                    }
                    Ok(n) => {
                        if tx.send(HostEvent::StdinChunk(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        let _ = tx.send(HostEvent::StdinEof);
                        break;
                    }
                }
            }
        });
    }

    pub fn set_stdin_ref(&mut self, refed: bool) {
        if !self.stdin_eof {
            self.stdin_refed = refed;
        }
    }

    pub fn mark_stdin_eof(&mut self) {
        self.stdin_eof = true;
        self.stdin_refed = false;
    }

    pub fn alloc_child_id(&mut self) -> u64 {
        let id = self.next_child_id;
        self.next_child_id += 1;
        id
    }

    pub fn inc_net(&mut self) {
        self.active_net_handles += 1;
    }

    pub fn dec_net(&mut self) {
        self.active_net_handles = self.active_net_handles.saturating_sub(1);
    }

    pub fn set_signal_watch(&mut self, sig: &str, active: bool) {
        let bit = match sig {
            "SIGINT" => 1usize,
            "SIGTERM" => 2usize,
            "SIGWINCH" => 4usize,
            _ => return,
        };
        let prev = SIGNAL_WATCH_MASK.load(Ordering::Relaxed);
        let next = if active { prev | bit } else { prev & !bit };
        SIGNAL_WATCH_MASK.store(next, Ordering::Relaxed);
    }

    pub fn has_active_work(&self) -> bool {
        // Matching Node.js semantics, `process.on("SIGINT"|"SIGTERM")` does NOT ref the
        // event loop on its own — it intercepts signals while timers, stdin, children,
        // or network handles are active, and exits cleanly once real work finishes.
        #[cfg(feature = "net")]
        let has_http_srv = self.http_servers.values().any(|s| s.refed)
            || self.in_flight_http_requests > 0;
        #[cfg(not(feature = "net"))]
        let has_http_srv = false;
        self.ref_timers > 0
            || self.stdin_refed
            || !self.children.is_empty()
            || self.active_net_handles > 0
            || has_http_srv
    }

    /// Reject `--snapshot` capture if any live timer, stdin stream, child, or net handle is open.
    pub fn check_snapshot_clean(&self) -> Result<(), String> {
        #[cfg(feature = "net")]
        let has_http_srv = !self.http_servers.is_empty() || self.in_flight_http_requests > 0;
        #[cfg(not(feature = "net"))]
        let has_http_srv = false;
        if !self.timers.is_empty()
            || self.stdin_started
            || !self.children.is_empty()
            || self.active_net_handles > 0
            || has_http_srv
        {
            return Err(
                "cannot capture --snapshot while timers, stdin, child processes, HTTP servers, or network requests are active"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Non-blocking pop of one queued `HostEvent`.
    pub fn try_recv_event(&mut self) -> Option<HostEvent> {
        self.rx.try_recv().ok()
    }

    /// Non-blocking drain of all currently queued `HostEvent`s.
    pub fn try_drain_events(&mut self) -> Vec<HostEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Park until the next `HostEvent` arrives or the earliest timer deadline expires.
    pub fn wait_next(&mut self) -> Option<HostEvent> {
        let timeout = self.next_timer_wait().unwrap_or(Duration::from_millis(50));
        self.wait_next_bounded(timeout)
    }

    /// Park up to `min(max_wait, next_timer_wait)` for the next `HostEvent`.
    pub fn wait_next_bounded(&mut self, max_wait: Duration) -> Option<HostEvent> {
        let timeout = match self.next_timer_wait() {
            Some(t) => t.min(max_wait),
            None => max_wait,
        };
        #[cfg(feature = "net")]
        {
            // Fast non-blocking check first so already-queued events never enter Tokio sleep.
            if let Ok(ev) = self.rx.try_recv() {
                return Some(ev);
            }
            // Clone `Rc` and release the TLS `RefCell` borrow BEFORE polling/parking so tasks can
            // safely call `spawn_local_net` re-entrantly without panicking!
            let reactor = get_or_init_local_reactor();
            reactor.wait_next(&mut self.rx, timeout)
        }
        #[cfg(not(feature = "net"))]
        match self.rx.recv_timeout(timeout) {
            Ok(ev) => Some(ev),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.shutdown_http_servers();
        #[cfg(feature = "net")]
        reset_local_net_reactor();
    }
}

impl Default for EventLoop {
    fn default() -> Self {
        Self::new()
    }
}

static SIGPIPE_IGNORED: AtomicBool = AtomicBool::new(false);
static SIGNAL_PIPE_WR: AtomicI32 = AtomicI32::new(-1);
static SIGNAL_WATCH_MASK: AtomicUsize = AtomicUsize::new(0);
static SIGNAL_TX: Mutex<Option<(HostEventSender, ibex_vm::InterruptHandle)>> = Mutex::new(None);

#[cfg(unix)]
extern "C" fn unix_signal_handler(sig: libc::c_int) {
    let fd = SIGNAL_PIPE_WR.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte: u8 = if sig == libc::SIGINT {
            1
        } else if sig == libc::SIGTERM {
            2
        } else if sig == libc::SIGWINCH {
            3
        } else {
            return;
        };
        unsafe {
            let _ = libc::write(fd, &byte as *const u8 as *const libc::c_void, 1);
        }
    }
}

/// Ignore `SIGPIPE` on Unix so piped CLIs (`mycli | head -n 5`) receive `EPIPE` instead of aborting.
pub fn ignore_sigpipe_once() {
    if !SIGPIPE_IGNORED.swap(true, Ordering::Relaxed) {
        #[cfg(unix)]
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        }
    }
}

/// Wire Unix `SIGINT` / `SIGTERM` via an async-signal-safe self-pipe into `EventLoop` and `InterruptHandle`.
pub fn attach_signal_bridge(tx: HostEventSender, interrupt: ibex_vm::InterruptHandle) {
    *SIGNAL_TX.lock().unwrap() = Some((tx, interrupt));
    #[cfg(unix)]
    {
        if SIGNAL_PIPE_WR.load(Ordering::Relaxed) >= 0 {
            return;
        }
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return;
        }
        let (rd, wr) = (fds[0], fds[1]);
        unsafe {
            for fd in [rd, wr] {
                let fd_flags = libc::fcntl(fd, libc::F_GETFD);
                if fd_flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
                }
            }
            let flags = libc::fcntl(wr, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(wr, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        if SIGNAL_PIPE_WR
            .compare_exchange(-1, wr, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            unsafe {
                libc::close(rd);
                libc::close(wr);
            }
            return;
        }
        unsafe {
            libc::signal(libc::SIGINT, unix_signal_handler as *const () as libc::sighandler_t);
            libc::signal(libc::SIGTERM, unix_signal_handler as *const () as libc::sighandler_t);
            libc::signal(libc::SIGWINCH, unix_signal_handler as *const () as libc::sighandler_t);
        }
        thread::spawn(move || {
            let mut buf = [0u8; 16];
            loop {
                let n = unsafe { libc::read(rd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                if n <= 0 {
                    continue;
                }
                for &b in &buf[..n as usize] {
                    if b == 3 {
                        // SIGWINCH is non-fatal by default; deliver only when watched.
                        let watched = (SIGNAL_WATCH_MASK.load(Ordering::Relaxed) & 4usize) != 0;
                        if watched
                            && let Some((ref tx, _)) = *SIGNAL_TX.lock().unwrap()
                        {
                            let _ = tx.send(HostEvent::Signal("SIGWINCH"));
                        }
                        continue;
                    }
                    let (sig_name, bit, exit_code) = if b == 1 {
                        ("SIGINT", 1usize, 130)
                    } else {
                        ("SIGTERM", 2usize, 143)
                    };
                    let watched = (SIGNAL_WATCH_MASK.load(Ordering::Relaxed) & bit) != 0;
                    if let Some((ref tx, ref intr)) = *SIGNAL_TX.lock().unwrap() {
                        if watched {
                            let _ = tx.send(HostEvent::Signal(sig_name));
                        } else {
                            intr.request_abort();
                            crate::host::proc_ops::restore_tty_on_exit();
                            std::process::exit(exit_code);
                        }
                    }
                }
            }
        });
    }
}
