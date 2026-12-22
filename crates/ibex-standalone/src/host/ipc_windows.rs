//! @ref LLP 0019.003#44-child-processes — one private pipe per child, with the
//! same framing as Unix. Sockets cannot travel with a message here, and the
//! other end must be Ibex: Node expects its channel in the C runtime's fd table.
use super::{
    CliHostHandle, EVENT_LOOP, alloc_str_val, alloc_u8_array, event_loop::HostEvent, extract_bytes,
    throw_errno,
};
use ibex_value::Value;
use ibex_vm::{Vm, VmError};
use std::{
    cell::RefCell,
    hash::{BuildHasher, Hasher},
    io::{self, BufRead, BufReader, Read},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    process::{Child, Command},
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};
use windows_sys::{
    Wdk::Storage::FileSystem::{
        FILE_PIPE_CLOSING_STATE, FILE_PIPE_LOCAL_INFORMATION, FilePipeLocalInformation,
        NtQueryInformationFile,
    },
    Win32::{
        Foundation::{
            ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
            SetHandleInformation,
        },
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_TYPE_PIPE, GetFileType,
            PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, IO_STATUS_BLOCK, OVERLAPPED},
            Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE},
            Threading::CreateEventW,
        },
    },
};

pub(super) const IPC: u16 = 130;
const CHANNEL: &str = "IBEX_CHANNEL_HANDLE";
/// JavaScript sees a stable number. The real handle never leaves this file.
const FD: i32 = 3;
static SOURCE_EXECUTABLE: OnceLock<bool> = OnceLock::new();
// A child inherits every inheritable handle. Hold this from marking its
// endpoint until the spawn, or a concurrent child would keep the pipe open.
static SPAWN: Mutex<()> = Mutex::new(());

pub(super) struct Endpoint {
    pipe: OwnedHandle,
    advanced: bool,
}

thread_local! {
    // Only the main CLI thread can claim the parent's endpoint.
    static INHERITED: RefCell<Option<Endpoint>> = const { RefCell::new(None) };
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Take the channel supplied by a parent before starting threads.
///
/// # Safety
/// Called once, at CLI startup, while no other thread can read the
/// environment. An Ibex parent transfers ownership of the handle it names.
pub unsafe fn capture_parent_channel(source: bool) -> io::Result<()> {
    let _ = SOURCE_EXECUTABLE.set(source);
    let Ok(text) = std::env::var(CHANNEL) else {
        return Ok(());
    };
    // Descendants must not mistake a reused handle number for a channel.
    unsafe { std::env::remove_var(CHANNEL) };
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "expected an inherited IPC pipe");
    let (mode, handle) = text.split_once(':').ok_or_else(invalid)?;
    let handle = handle.parse::<usize>().map_err(|_| invalid())? as *mut std::ffi::c_void;
    if handle.is_null()
        || handle == INVALID_HANDLE_VALUE
        || !matches!(mode, "json" | "advanced")
        || unsafe { GetFileType(handle) } != FILE_TYPE_PIPE
    {
        return Err(invalid());
    }
    let pipe = unsafe { OwnedHandle::from_raw_handle(handle) };
    check(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) })?;
    INHERITED.set(Some(Endpoint { pipe, advanced: mode == "advanced" }));
    Ok(())
}

fn pair() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let unique = std::hash::RandomState::new().build_hasher().finish();
    let name = format!(r"\\.\pipe\ibex-{}-{unique:016x}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // The first-instance flag and a limit of one keep other processes from
    // supplying either end. If one connects first, our own open fails.
    // SAFETY: the name is NUL-terminated and outlives the call.
    let server = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            ptr::null(),
        )
    };
    if server == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let server = unsafe { OwnedHandle::from_raw_handle(server) };
    let client = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_OVERLAPPED)
        .open(name)?;
    Ok((server, client.into()))
}

/// Start the child, handing it one end of a new channel if it asked for one.
pub(super) fn spawn(
    command: &mut Command,
    advanced: Option<bool>,
) -> io::Result<(Child, Option<Endpoint>)> {
    let ends = advanced.map(|advanced| pair().map(|ends| (advanced, ends))).transpose()?;
    let _guard = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let Some((advanced, (pipe, peer))) = ends else {
        return Ok((command.spawn()?, None));
    };
    let handle = peer.as_raw_handle();
    check(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    let mode = if advanced { "advanced" } else { "json" };
    command.env(CHANNEL, format!("{mode}:{}", handle as usize));
    let child = command.spawn()?;
    Ok((child, Some(Endpoint { pipe, advanced })))
}

struct Pipe {
    handle: OwnedHandle,
    closed: AtomicBool,
}

impl Pipe {
    /// Cancel pending work and any read that a helper is about to start.
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        unsafe { CancelIoEx(self.handle.as_raw_handle(), ptr::null()) };
    }

    fn hung_up(&self) -> bool {
        let mut status = IO_STATUS_BLOCK::default();
        let mut info = FILE_PIPE_LOCAL_INFORMATION::default();
        // SAFETY: both buffers are live and the size matches the class.
        let code = unsafe {
            NtQueryInformationFile(
                self.handle.as_raw_handle(),
                &mut status,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                FilePipeLocalInformation,
            )
        };
        code < 0 || info.NamedPipeState == FILE_PIPE_CLOSING_STATE
    }
}

fn event() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

struct Reader {
    pipe: Arc<Pipe>,
    event: OwnedHandle,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let handle = self.pipe.handle.as_raw_handle();
        let mut state = OVERLAPPED { hEvent: self.event.as_raw_handle(), ..Default::default() };
        let mut count = 0;
        // SAFETY: this waits for completion, even after a cancellation, so
        // neither the buffer nor the state is released while in use.
        let result = unsafe {
            let size = u32::try_from(buf.len()).unwrap_or(u32::MAX);
            if ReadFile(handle, buf.as_mut_ptr(), size, ptr::null_mut(), &mut state) == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Err(error);
                }
            }
            if self.pipe.closed.load(Ordering::SeqCst) {
                CancelIoEx(handle, &state);
            }
            check(GetOverlappedResult(handle, &state, &mut count, 1))
        };
        result.map(|()| count as usize)
    }
}

/// An outgoing frame. Windows owns the bytes until the write completes.
struct Write {
    pipe: Arc<Pipe>,
    state: Box<OVERLAPPED>,
    _event: OwnedHandle,
    _bytes: Vec<u8>,
    pending: bool,
}

// SAFETY: the raw pointers in OVERLAPPED refer to kernel state and the owned event.
unsafe impl Send for Write {}

impl Write {
    fn start(pipe: Arc<Pipe>, bytes: Vec<u8>) -> io::Result<Self> {
        let event = event()?;
        let size = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut state = Box::new(OVERLAPPED { hEvent: event.as_raw_handle(), ..Default::default() });
        let handle = pipe.handle.as_raw_handle();
        // SAFETY: Self keeps both allocations until completion.
        if unsafe { WriteFile(handle, bytes.as_ptr(), size, ptr::null_mut(), &mut *state) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
        }
        Ok(Self { pipe, state, _event: event, _bytes: bytes, pending: true })
    }

    /// False means the write is still in progress.
    fn finish(&mut self, wait: bool) -> io::Result<bool> {
        let mut count = 0;
        let handle = self.pipe.handle.as_raw_handle();
        match check(unsafe { GetOverlappedResult(handle, &*self.state, &mut count, wait.into()) }) {
            Err(e) if e.raw_os_error() == Some(ERROR_IO_INCOMPLETE as i32) => Ok(false),
            result => {
                self.pending = false;
                result.map(|()| true)
            }
        }
    }
}

impl Drop for Write {
    fn drop(&mut self) {
        if self.pending {
            unsafe { CancelIoEx(self.pipe.handle.as_raw_handle(), &*self.state) };
            let _ = self.finish(true);
        }
    }
}

pub enum Payload {
    Json(String),
    Advanced(Vec<u8>),
}

pub enum Event {
    Read(Option<Payload>),
    Written(Option<io::Error>),
}

fn read_frame(reader: &mut BufReader<Reader>, advanced: bool) -> io::Result<Payload> {
    let mut bytes = Vec::new();
    if advanced {
        let mut header = [0; 4];
        reader.read_exact(&mut header)?;
        // Never reserve memory based on the advertised length alone.
        let length = u32::from_be_bytes(header);
        reader.take(length.into()).read_to_end(&mut bytes)?;
        if bytes.len() != length as usize {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        return Ok(Payload::Advanced(bytes));
    }
    reader.read_until(b'\n', &mut bytes)?;
    if bytes.last() != Some(&b'\n') {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let text = String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(Payload::Json(text))
}

pub struct Channel {
    pipe: Arc<Pipe>,
    advanced: bool,
    next: Sender<()>,
    referenced: bool,
    writing: bool,
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.pipe.close();
    }
}

impl Channel {
    pub(super) fn active(&self) -> bool {
        self.referenced || self.writing
    }

    pub(super) fn start(
        id: u64,
        Endpoint { pipe, advanced }: Endpoint,
        events: Sender<HostEvent>,
    ) -> io::Result<Self> {
        let pipe = Arc::new(Pipe { handle: pipe, closed: AtomicBool::new(false) });
        let mut reader = BufReader::new(Reader { pipe: pipe.clone(), event: event()? });
        let (next, ready) = mpsc::channel();
        thread::Builder::new().name("ibex-ipc-read".into()).spawn(move || {
            // One frame per event-loop turn, so a blocked JS thread never
            // builds up an unbounded queue of messages.
            loop {
                let frame = read_frame(&mut reader, advanced).ok();
                let done = frame.is_none();
                if events.send(HostEvent::Ipc(id, Event::Read(frame))).is_err()
                    || done
                    || ready.recv().is_err()
                {
                    break;
                }
            }
        })?;
        Ok(Self { pipe, advanced, next, referenced: id != 0, writing: false })
    }

    fn send(&mut self, id: u64, mut bytes: Vec<u8>, events: Sender<HostEvent>) -> io::Result<usize> {
        if self.writing {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if self.advanced {
            let size = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
            bytes.splice(..0, size.to_be_bytes());
        } else {
            bytes.push(b'\n');
        }
        // A frame that fits in the pipe is already with the kernel when this
        // returns, so it survives an immediate process.exit().
        let size = bytes.len();
        let mut write = Write::start(self.pipe.clone(), bytes)?;
        if write.finish(false)? {
            return Ok(0);
        }
        thread::Builder::new().name("ibex-ipc-write".into()).spawn(move || {
            let error = write.finish(true).err();
            let _ = events.send(HostEvent::Ipc(id, Event::Written(error)));
        })?;
        self.writing = true;
        Ok(size)
    }
}

pub(super) fn dispatch(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let number = |i: usize| args.get(i).and_then(|v| v.as_f64()).unwrap_or(0.);
    let id = number(0) as u64;
    let action = number(1) as u8;
    // The numbering is shared with cli_ipc.js.
    match action {
        0 => {
            let Some(endpoint) = INHERITED.take() else {
                return Ok(Value::from_f64(-1.));
            };
            let tx = EVENT_LOOP.with_borrow(|el| el.sender());
            let channel =
                Channel::start(0, endpoint, tx).map_err(|e| throw_errno(vm, &e, "open", None))?;
            EVENT_LOOP.with_borrow_mut(|el| el.channels.insert(0, channel));
            return Ok(Value::from_f64(FD.into()));
        }
        5 => return Ok(Value::from_bool(SOURCE_EXECUTABLE.get() == Some(&true))),
        11 | 13 => {
            return Ok(Value::from_bool(EVENT_LOOP.with_borrow(|el| {
                el.channels
                    .get(&id)
                    .is_some_and(|ch| if action == 11 { ch.advanced } else { ch.pipe.hung_up() })
            })));
        }
        12 => return Ok(Value::from_f64(FD.into())),
        _ => {}
    }
    let payload = match action {
        3 => Some(extract_bytes(vm, args.get(2).copied().unwrap_or(Value::UNDEFINED))?),
        _ => None,
    };
    EVENT_LOOP
        .with_borrow_mut(|el| {
            if action == 4 {
                el.channels.remove(&id);
                return Ok(0);
            }
            let tx = el.sender();
            let ch = el.channels.get_mut(&id).ok_or(io::ErrorKind::BrokenPipe)?;
            match (action, payload) {
                (1 | 2, _) => ch.referenced = action == 1,
                (3, Some(bytes)) => return ch.send(id, bytes, tx),
                // Releasing a transfer that was refused below.
                (7 | 9, _) => {}
                _ => return Err(io::Error::from(io::ErrorKind::Unsupported)),
            }
            Ok(0)
        })
        .map(|n| Value::from_f64(n as f64))
        .map_err(|e| throw_errno(vm, &e, "write", None))
}

pub(super) fn deliver(
    handle: &CliHostHandle,
    vm: &mut Vm,
    id: u64,
    event: Event,
) -> Result<(), VmError> {
    let Some(next) = EVENT_LOOP.with_borrow_mut(|el| {
        let ch = el.channels.get_mut(&id)?;
        if matches!(event, Event::Written(_)) {
            ch.writing = false;
        }
        Some(ch.next.clone())
    }) else {
        return Ok(());
    };
    let (kind, value) = match event {
        Event::Read(payload) => {
            let data = match payload {
                Some(Payload::Json(text)) => alloc_str_val(vm, &text),
                Some(Payload::Advanced(bytes)) => alloc_u8_array(vm, bytes),
                None => Ok(Value::NULL),
            };
            (4., data.map_err(|_| VmError::OutOfMemory)?)
        }
        Event::Written(error) => {
            (5., error.map_or(Value::NULL, |e| throw_errno(vm, &e, "write", None)))
        }
    };
    let args = [Value::from_f64(id as f64), Value::from_f64(kind), value];
    let result = handle.call_hook(vm, "onChildEvent", &args);
    if kind == 4. {
        let _ = next.send(());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipes() -> (Arc<Pipe>, Arc<Pipe>) {
        let (a, b) = pair().unwrap();
        let wrap = |handle| Arc::new(Pipe { handle, closed: AtomicBool::new(false) });
        (wrap(a), wrap(b))
    }

    #[test]
    fn unread_frames_survive_the_writer_and_a_hangup_is_visible() {
        let (ours, theirs) = pipes();
        let mut reader = BufReader::new(Reader { pipe: ours.clone(), event: event().unwrap() });
        assert!(Write::start(theirs.clone(), b"{}\n\0\0\0\x02\n\0".into()).unwrap().finish(false).unwrap());
        assert!(!ours.hung_up());
        drop(theirs);
        assert!(ours.hung_up());
        assert!(matches!(read_frame(&mut reader, false), Ok(Payload::Json(s)) if s == "{}\n"));
        assert!(matches!(read_frame(&mut reader, true), Ok(Payload::Advanced(b)) if b == b"\n\0"));
        assert!(read_frame(&mut reader, true).is_err());
    }

    #[test]
    fn a_full_pipe_never_blocks_and_closing_releases_both_helpers() {
        let (ours, theirs) = pipes();
        let mut write = Write::start(ours.clone(), vec![b'x'; 1 << 20]).unwrap();
        assert!(!write.finish(false).unwrap());
        let writer = thread::spawn(move || write.finish(true));
        let mut reader = Reader { pipe: ours.clone(), event: event().unwrap() };
        let reading = thread::spawn(move || reader.read(&mut [0; 8]));
        ours.close();
        assert!(writer.join().unwrap().is_err());
        assert!(reading.join().unwrap().is_err());
        drop(theirs);
    }
}
