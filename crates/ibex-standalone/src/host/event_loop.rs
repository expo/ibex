//! Unified single-threaded `EventLoop` for `ibex-standalone` (`LLP 0019`).
//!
//! No Tokio runtime in the default `cli` stub. The optional filesystem activity
//! on Linux uses mio inside notify's inotify backend.
//! - Monotonic timer min-heap (`setTimeout`/`setInterval`/`setImmediate`, `.ref()`/`.unref()`).
//! - Channel (`std::sync::mpsc`) fed by lazy helper threads: live non-EOF `process.stdin` chunks
//!   (unblocking MCP `StdioServerTransport` & `node:readline`), real async `child_process.spawn`
//!   pipe readers, and — when `#[cfg(feature = "net")]` is enabled — the dedicated `tokio`/`hyper`
//!   networking thread.
//! - Rejects `--snapshot` (`IBS0`) capture whenever any live timer/stdin/child/net handle exists.

#[cfg(feature = "net")]
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
#[cfg(feature = "net")]
use std::collections::VecDeque;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::io::{self, Read};
pub use super::child_ops::ChildControl;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(feature = "net")]
use crate::host::http_server_ops::{HttpServerControl, HttpServerEvent};
#[cfg(feature = "net")]
use crate::host::net_ops::NetEvent;
#[cfg(feature = "net")]
use crate::host::ws_ops::WsEvent;

/// Events delivered from background helper threads into the single-threaded VM turn loop.
pub enum HostEvent {
    #[cfg(all(feature = "node-api", any(target_os = "macos", target_os = "linux")))]
    NativeWork(usize),
    #[cfg(feature = "workers")]
    Worker(super::workers::Event),
    MessagePort(u64),
    Broadcast,
    Fs(Box<super::fs_ops::FsEvent>),
    #[cfg(feature = "crypto")]
    Crypto(u64, Result<Vec<u8>, &'static str>),
    FsWatch(Box<super::fs_watch::Event>),
    StdinChunk(Vec<u8>),
    StdinEof,
    ChildRead(u64, usize, Vec<u8>),
    ChildWritten(u64, u8, Option<io::ErrorKind>),
    ChildExit(u64, i32),
    #[cfg(any(unix, windows))]
    Ipc(u64, super::ipc::Event),
    Signal(&'static str),
    #[cfg(feature = "net")]
    Net(NetEvent),
    #[cfg(all(feature = "net", unix))]
    Dns(super::dns_ops::Completion),
    #[cfg(feature = "net")]
    Tcp(super::tcp_ops::TcpEvent),
    #[cfg(feature = "net")]
    Datagram(super::dgram_ops::Event),
    #[cfg(feature = "net")]
    Http2(super::http2_ops::Event),
    #[cfg(feature = "net")]
    Ws(WsEvent),
    #[cfg(feature = "net")]
    HttpServer(HttpServerEvent),
    #[cfg(feature = "net")]
    HttpResponseFlushed,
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

pub struct EventLoop {
    tx: Sender<HostEvent>,
    rx: Receiver<HostEvent>,
    // @ref LLP 0019.003#49-performance-timeline — cumulative time blocked on the event queue.
    pub(super) idle: Duration,
    pub(super) loop_start_ms: Option<f64>,
    next_timer_id: u64,
    next_seq: u64,
    heap: BinaryHeap<Reverse<TimerHeapEntry>>,
    timers: HashMap<u64, TimerMeta>,
    cancelled: HashSet<u64>,
    ref_timers: usize,
    #[cfg(windows)]
    pub(super) console: super::windows_console::Console,
    stdin_demand: Option<mpsc::SyncSender<()>>,
    stdin_refed: bool,
    stdin_eof: bool,
    next_child_id: u64,
    pub children: HashMap<u64, ChildControl>,
    #[cfg(any(unix, windows))]
    pub(super) channels: HashMap<u64, super::ipc::Channel>,
    pub(super) ports: HashMap<u64, super::ports::Port>,
    pub(super) broadcasts: super::ports::Broadcasts,
    #[cfg(feature = "workers")]
    pub(super) rules: super::ports::SharedRules,
    #[cfg(all(feature = "node-api", any(target_os = "macos", target_os = "linux")))]
    pub(super) uv_deadline: Option<Instant>,
    pub(super) pending_work: usize,
    pub(super) watches: super::fs_watch::Watches,
    active_net_handles: usize,
    #[cfg(feature = "net")]
    pub(super) tcp: super::tcp_ops::TcpHandles,
    #[cfg(feature = "net")]
    pub(super) udp: super::dgram_ops::Handles,
    #[cfg(feature = "net")]
    pub(super) http2: super::http2_ops::Handles,
    #[cfg(feature = "net")]
    pub http_servers: HashMap<u64, HttpServerControl>,
    /// Requests whose responses this loop still waits for. `flushes` holds the
    /// ones that have finished and are not subtracted yet.
    #[cfg(feature = "net")]
    in_flight_http_requests: Cell<usize>,
    /// Events to run before those in `rx`, such as the last frames of an
    /// upload before the next request on its connection.
    #[cfg(feature = "net")]
    early: RefCell<VecDeque<HostEvent>>,
    #[cfg(feature = "net")]
    pub(super) flushes: Arc<Flushes>,
}

/// Finished HTTP responses, counted by the network thread.
// @ref LLP 0019.003#4-scheduling — count a flush without waking the loop.
#[cfg(feature = "net")]
#[derive(Default)]
pub(super) struct Flushes {
    finished: AtomicUsize,
    wanted: AtomicBool,
}

#[cfg(feature = "net")]
impl Flushes {
    /// Whether the loop is parked for this response and needs an event. The
    /// loop sets `wanted` before it reads `finished`, so one side sees the other.
    pub fn finish(&self) -> bool {
        self.finished.fetch_add(1, Ordering::SeqCst);
        self.wanted.load(Ordering::SeqCst)
    }
}

// @ref LLP 0019.003#41-file-io — the four workers share a receiver, but
// each job replies to its submitting loop, even after a host reset.
type Job = Box<dyn FnOnce() + Send>;

fn start_pool() -> io::Result<Sender<Job>> {
    let (tx, rx) = mpsc::channel::<Job>();
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..4 {
        let rx = Arc::clone(&rx);
        thread::Builder::new()
            .name("ibex-work".into())
            .spawn(move || {
                loop {
                    // Release the receiver lock before running a blocking job.
                    let job = rx.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    job();
                }
            })?;
    }
    Ok(tx)
}

pub(super) fn submit(job: impl FnOnce() -> HostEvent + Send + 'static) -> io::Result<()> {
    static POOL: OnceLock<io::Result<Sender<Job>>> = OnceLock::new();
    let tx = POOL
        .get_or_init(start_pool)
        .as_ref()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let reply = super::EVENT_LOOP.with(|el| el.borrow().sender());
    tx.send(Box::new(move || {
        let _ = reply.send(job());
    }))
    .map_err(|_| io::Error::other("Worker pool stopped"))?;
    super::EVENT_LOOP.with(|el| el.borrow_mut().pending_work += 1);
    Ok(())
}

impl EventLoop {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            idle: Duration::ZERO,
            loop_start_ms: None,
            next_timer_id: 1,
            next_seq: 1,
            heap: BinaryHeap::new(),
            timers: HashMap::new(),
            cancelled: HashSet::new(),
            ref_timers: 0,
            #[cfg(windows)]
            console:Default::default(),
            stdin_demand: None,
            stdin_refed: false,
            stdin_eof: false,
            next_child_id: 1,
            children: HashMap::new(),
            #[cfg(any(unix, windows))]
            channels: HashMap::new(),
            ports: HashMap::new(),
            broadcasts: Default::default(),
            #[cfg(feature = "workers")]
            rules: Default::default(),
            #[cfg(all(feature = "node-api", any(target_os = "macos", target_os = "linux")))]
            uv_deadline: None,
            pending_work: 0,
            watches: Default::default(),
            active_net_handles: 0,
            #[cfg(feature = "net")]
            tcp: Default::default(),
            #[cfg(feature = "net")]
            udp: Default::default(),
            #[cfg(feature = "net")]
            http2: Default::default(),
            #[cfg(feature = "net")]
            http_servers: HashMap::new(),
            #[cfg(feature = "net")]
            in_flight_http_requests: Cell::new(0),
            #[cfg(feature = "net")]
            early: Default::default(),
            #[cfg(feature = "net")]
            flushes: Default::default(),
        }
    }

    pub(super) fn shutdown_network(&mut self) {
        #[cfg(feature = "net")]
        {
            self.tcp.clear();
            self.udp.clear();
            self.http2.clear();
            self.early.get_mut().clear();
        }
        self.shutdown_http_servers();
    }

    pub fn shutdown_http_servers(&mut self) {
        #[cfg(feature = "net")]
        {
            for (_, mut ctrl) in self.http_servers.drain() {
                ctrl.trigger_shutdown(true);
            }
            self.in_flight_http_requests.set(0);
        }
    }

    // @ref LLP 0019.003#4-scheduling — free queued events before teardown.
    /// Close the event queue for good. Drop the result before the thread
    /// ends: a queued connection wakes its network task, which needs state
    /// that the thread may already have destroyed.
    #[must_use]
    pub(super) fn close(&mut self) -> Receiver<HostEvent> {
        self.shutdown_network();
        let (tx, rx) = mpsc::channel();
        self.tx = tx;
        std::mem::replace(&mut self.rx, rx)
    }

    pub fn reset(&mut self) {
        self.shutdown_network();
        *self = Self::new();
    }

    pub fn sender(&self) -> Sender<HostEvent> {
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

    /// @ref LLP 0019.003#4-scheduling — one read per Readable request. A paused
    /// consumer cannot fill the event queue with the rest of a large pipe.
    pub fn start_stdin(&mut self) {
        if self.stdin_eof {
            return;
        }
        if let Some(demand) = &self.stdin_demand {
            #[cfg(windows)]
            self.console.resume_reader();
            let _ = demand.try_send(());
            return;
        }
        let (demand, requests) = mpsc::sync_channel(1);
        self.stdin_demand = Some(demand);
        self.stdin_refed = true;
        let tx = self.tx.clone();
        #[cfg(windows)]
        if self.console.start_reader(&tx) {return;}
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
                        if tx.send(HostEvent::StdinChunk(buf[..n].to_vec())).is_err()
                            || requests.recv().is_err()
                        {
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
        if self.stdin_demand.is_some() && !self.stdin_eof {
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
        #[cfg(windows)]
        self.console.watch_signal(sig,active);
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
        #[cfg(feature = "net")]
        if self.in_flight_http_requests.get() > 0 {
            return true;
        }
        self.has_active_handles()
    }

    #[cfg(feature = "net")]
    pub(super) fn begin_http_request(&self) {
        self.in_flight_http_requests.update(|n| n + 1);
    }

    fn has_active_handles(&self) -> bool {
        // Matching Node.js semantics, `process.on("SIGINT"|"SIGTERM")` does NOT ref the
        // event loop on its own — it intercepts signals while timers, stdin, children,
        // or network handles are active, and exits cleanly once real work finishes.
        #[cfg(feature = "net")]
        let has_net_server = self.tcp.is_active()
            || self.udp.is_active()
            || self.http2.is_active()
            || self.http_servers.values().any(|s| s.refed);
        #[cfg(not(feature = "net"))]
        let has_net_server = false;
        #[cfg(any(unix, windows))]
        if self.channels.values().any(super::ipc::Channel::active) {
            return true;
        }
        self.ref_timers > 0
            || self.stdin_refed
            || self.children.values().any(ChildControl::active)
            || self.pending_work > 0
            || self.ports.values().any(|port| port.referenced)
            || self.broadcasts.active()
            || self.watches.active()
            || self.active_net_handles > 0
            || has_net_server
    }

    /// Reject `--snapshot` capture if any live timer, stdin stream, child, or net handle is open.
    pub fn check_snapshot_clean(&self) -> Result<(), String> {
        #[cfg(feature = "net")]
        let has_net_server = !self.tcp.is_empty()
            || !self.udp.is_empty()
            || !self.http2.is_empty()
            || !self.http_servers.is_empty()
            || self.in_flight_http_requests.get() > 0;
        #[cfg(not(feature = "net"))]
        let has_net_server = false;
        #[cfg(feature = "crypto")]
        if super::crypto_ops::has_live_state() {
            return Err("cannot capture --snapshot with an active digest or cipher".to_string());
        }
        if self.pending_work > 0 || super::fs_ops::has_open_files() || !self.watches.is_empty() {
            return Err("cannot capture --snapshot with pending filesystem operations or open files, watchers or crypto jobs".to_string());
        }
        #[cfg(unix)]
        if !self.channels.is_empty() {
            return Err("cannot capture --snapshot with an open IPC channel".to_string());
        }
        // @ref LLP 0019.003#45-worker-threads — an unreferenced port can still own queued transfers.
        if !self.ports.is_empty() || !self.broadcasts.is_empty() {
            return Err("cannot capture --snapshot with an open MessagePort".to_string());
        }
        if !self.timers.is_empty()
            || self.stdin_demand.is_some()
            || !self.children.is_empty()
            || self.active_net_handles > 0
            || has_net_server
        {
            return Err(
                "cannot capture --snapshot while timers, stdin, child processes, HTTP servers, TCP sockets, UDP sockets, or network requests are active"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Run `event` before the queued ones. Callers bound how often they do this.
    #[cfg(feature = "net")]
    pub(super) fn run_early(&self, event: HostEvent) {
        self.early.borrow_mut().push_back(event);
    }

    /// Non-blocking pop of one queued `HostEvent`.
    pub fn try_recv_event(&self) -> Option<HostEvent> {
        #[cfg(windows)]
        if self.console.resized(){return Some(HostEvent::Signal("SIGWINCH"));}
        #[cfg(feature = "net")]
        if let Some(event) = self.early.borrow_mut().pop_front() {
            return Some(event);
        }
        #[cfg(feature = "net")]
        let finished = self.flushes.finished.load(Ordering::SeqCst);
        let event = self.rx.try_recv().ok();
        // An empty queue means that every event sent before those responses
        // finished has had its turn, so they no longer keep the loop alive.
        #[cfg(feature = "net")]
        if event.is_none() && finished > 0 {
            self.flushes.finished.fetch_sub(finished, Ordering::SeqCst);
            self.in_flight_http_requests.update(|n| n.saturating_sub(finished));
        }
        event
    }

    /// Non-blocking drain of all currently queued `HostEvent`s.
    pub fn try_drain_events(&self) -> Vec<HostEvent> {
        let mut out = Vec::new();
        while let Some(ev) = self.try_recv_event() {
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
        #[cfg(feature = "net")]
        if let Some(event) = self.early.get_mut().pop_front() {
            return Some(event);
        }
        #[cfg(feature = "workers")]
        let max_wait = super::workers::bound_wait(max_wait);
        let timeout = match self.next_timer_wait() {
            Some(t) => t.min(max_wait),
            None => max_wait,
        };
        #[cfg(all(feature = "node-api", any(target_os = "macos", target_os = "linux")))]
        let timeout = self.uv_deadline.map_or(timeout, |t| {
            timeout.min(t.saturating_duration_since(Instant::now()))
        });
        #[cfg(windows)]
        let timeout=self.console.limit_wait(timeout);
        #[cfg(feature = "net")]
        {
            let wanted = self.in_flight_http_requests.get() > 0 && !self.has_active_handles();
            self.flushes.wanted.store(wanted, Ordering::SeqCst);
            if wanted {
                let event = self.try_recv_event();
                if event.is_some() || self.in_flight_http_requests.get() == 0 {
                    return event;
                }
            }
        }
        let before = Instant::now();
        let result = self.rx.recv_timeout(timeout);
        self.idle += before.elapsed();
        match result {
            Ok(ev) => Some(ev),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.shutdown_network();
    }
}

impl Default for EventLoop {
    fn default() -> Self {
        Self::new()
    }
}

static SIGPIPE_IGNORED: AtomicBool = AtomicBool::new(false);
#[cfg(unix)]
static SIGNAL_PIPE_WR: AtomicI32 = AtomicI32::new(-1);
static SIGNAL_WATCH_MASK: AtomicUsize = AtomicUsize::new(0);
static SIGNAL_TX: Mutex<Option<(Sender<HostEvent>, ibex_vm::InterruptHandle)>> = Mutex::new(None);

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
pub fn attach_signal_bridge(tx: Sender<HostEvent>, interrupt: ibex_vm::InterruptHandle) {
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
                    let (sig_name, bit, signal) = if b == 1 {
                        ("SIGINT", 1usize, libc::SIGINT)
                    } else {
                        ("SIGTERM", 2usize, libc::SIGTERM)
                    };
                    let watched = (SIGNAL_WATCH_MASK.load(Ordering::Relaxed) & bit) != 0;
                    if let Some((ref tx, ref intr)) = *SIGNAL_TX.lock().unwrap() {
                        if watched {
                            let _ = tx.send(HostEvent::Signal(sig_name));
                        } else {
                            // @ref LLP 0019.003#44-child-processes — preserve signal
                            // status for waitpid. A numeric exit is a different event.
                            crate::host::proc_ops::restore_tty_on_exit();
                            unsafe {
                                libc::signal(signal, libc::SIG_DFL);
                                libc::raise(signal);
                            }
                            intr.request_abort();
                            std::process::exit(128 + signal);
                        }
                    }
                }
            }
        });
    }
}

#[test]
fn a_closed_queue_keeps_no_events() {
    let mut el = EventLoop::new();
    let sender = el.sender();
    sender.send(HostEvent::Broadcast).unwrap();
    let old = el.close();
    assert!(matches!(old.try_recv(), Ok(HostEvent::Broadcast)));
    assert!(el.try_recv_event().is_none());
    drop(old);
    // The network thread frees what it sends from now on.
    assert!(sender.send(HostEvent::Broadcast).is_err());
}
