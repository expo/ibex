//! @ref LLP 0019.003#5-http-server — pull Node request frames on Readable
//! demand. The Web listener still validates the entire body before dispatch.
use super::*;
use std::collections::VecDeque;
use std::sync::mpsc::Sender;

// Read this far ahead of the application, so that most reads need no
// network turn. Half the listener's budget stays free for real demand.
const READ_AHEAD: usize = 64 * 1024;
const READ_AHEAD_PARTS: usize = 64;
const READ_AHEAD_RESERVE: usize = MAX_GLOBAL_BODY_PERMITS / 2;

pub(super) struct Reader {
    slot: Arc<Slot>,
    tx: Sender<HostEvent>,
    id: u64,
    // Removing the pending request also cancels a blocked socket read.
    _lifetime: oneshot::Sender<()>,
    pub handoff: Option<oneshot::Sender<Upgrade>>,
}

pub(super) struct Source {
    input: Input,
    cancel: oneshot::Receiver<()>,
}

struct Input {
    capture: Option<Arc<Mutex<pipeline::TrailerCapture>>>,
    slot: Arc<Slot>,
    window: usize,
}

/// Input that Hyper has decoded before the VM asked for it.
#[derive(Default)]
pub struct Slot {
    ahead: Mutex<Ahead>,
    demand: tokio::sync::Notify,
    // The upload task has published the end, failed or been cancelled.
    done: tokio::sync::Notify,
}

#[derive(Default)]
struct Ahead {
    parts: VecDeque<Part>,
    bytes: usize,
    // The VM asked for a part and has not taken one since.
    wanted: bool,
    // An event telling the VM to take parts is in its queue.
    notified: bool,
    // Hyper has decoded the whole body, because the next request has started.
    complete: bool,
    // The network thread needs a wakeup before it can continue.
    parked: bool,
    finish: Option<Finish>,
}

// Publish the end before releasing the last exchange guard. This runs
// where the end is delivered, or when the request is cancelled. A failed
// upload never creates one.
struct Finish {
    conn: Arc<HttpConnection>,
    id: u64,
    tx: Sender<HostEvent>,
    _active: Arc<InFlight>,
}

impl Drop for Finish {
    fn drop(&mut self) {
        self.conn.received(self.id, &self.tx);
    }
}

pub(super) fn channel(
    capture: Option<Arc<Mutex<pipeline::TrailerCapture>>>,
    id: u64,
    tx: Sender<HostEvent>,
    ahead: bool,
) -> (Reader, Source) {
    let slot = Arc::new(Slot::default());
    let (stop, cancel) = oneshot::channel();
    (
        Reader {
            slot: slot.clone(),
            tx,
            id,
            _lifetime: stop,
            handoff: None,
        },
        Source {
            input: Input {
                capture,
                slot,
                window: if ahead { READ_AHEAD } else { 0 },
            },
            cancel,
        },
    )
}

impl Reader {
    pub fn slot(&self) -> std::sync::Weak<Slot> {
        Arc::downgrade(&self.slot)
    }

    pub fn pull(&self) {
        let mut ahead = self.slot.ahead.lock().unwrap();
        ahead.wanted = true;
        if ahead.parts.is_empty() {
            let wake = std::mem::take(&mut ahead.parked);
            drop(ahead);
            if wake {
                self.slot.demand.notify_one();
            }
        } else if let Some(event) = self.slot.event(&mut ahead, self.id) {
            // Once the end is ready, later requests on this connection can
            // already be queued. The few parts left arrived before them.
            if ahead.finish.is_some() {
                EVENT_LOOP.with_borrow(|el| el.run_early(event));
            } else {
                let _ = self.tx.send(event);
            }
        }
    }
}

impl Ahead {
    fn starved(&self) -> bool {
        self.wanted && self.parts.is_empty()
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.slot.done.notify_one();
    }
}

impl Slot {
    // @ref LLP 0019.003#5-http-server — Hyper can parse the next request,
    // and more after it, before the upload task runs again. Let that task
    // publish the end first. Hyper has passed on the whole body, and none of
    // the waits in that task outlast `complete`, so this cannot block.
    pub(super) async fn complete(&self) {
        self.ahead.lock().unwrap().complete = true;
        self.demand.notify_one();
        self.done.notified().await;
    }

    // The parts stay here until the VM handles the event, so that it can
    // take those that arrive in the meantime as well. The event keeps them
    // alive if the connection breaks first.
    fn event(self: &Arc<Self>, ahead: &mut Ahead, id: u64) -> Option<HostEvent> {
        if std::mem::replace(&mut ahead.notified, true) {
            return None;
        }
        let slot = self.clone();
        Some(HostEvent::HttpServer(HttpServerEvent::Upload { id, slot }))
    }

    async fn until(&self, ready: impl Fn(&Ahead) -> bool) {
        loop {
            {
                let mut ahead = self.ahead.lock().unwrap();
                if ready(&ahead) {
                    return;
                }
                ahead.parked = true;
            }
            self.demand.notified().await;
        }
    }

    // Wait for a read that finds no part ready. The rest of a complete body
    // needs no read.
    async fn demanded(&self) {
        self.until(|ahead| ahead.complete || ahead.starved()).await;
    }

    // `finish` accompanies the end of the body.
    fn put(
        self: &Arc<Self>,
        id: u64,
        tx: &Sender<HostEvent>,
        part: Part,
        finish: Option<Finish>,
    ) -> Result<(), StatusCode> {
        let mut ahead = self.ahead.lock().unwrap();
        let starved = ahead.starved();
        if let Part::Data(data, _) = &part {
            ahead.bytes += data.len();
        }
        ahead.parts.push_back(part);
        if ahead.wanted && let Some(event) = self.event(&mut ahead, id) {
            tx.send(event)
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        }
        // The application is already waiting for this end. Stop the
        // request deadline now, even if the VM thread is busy.
        if !starved {
            ahead.finish = finish;
        }
        Ok(())
    }

    // The VM is handling the event. Return how many parts it may take. The
    // network thread can add more meanwhile, and those wait for another
    // event so that a fast peer cannot hold up the event loop.
    fn ready(&self) -> usize {
        let mut ahead = self.ahead.lock().unwrap();
        ahead.notified = false;
        if ahead.wanted { ahead.parts.len() } else { 0 }
    }

    fn take(&self) -> Option<Part> {
        let mut ahead = self.ahead.lock().unwrap();
        let part = ahead.parts.pop_front()?;
        ahead.wanted = false;
        let mut finish = None;
        match &part {
            Part::Data(data, _) => ahead.bytes -= data.len(),
            Part::End(_) => finish = ahead.finish.take(),
        }
        let wake = std::mem::take(&mut ahead.parked);
        drop(ahead);
        drop(finish);
        if wake {
            self.demand.notify_one();
        }
        Some(part)
    }
}

pub enum Part {
    Data(Bytes, OwnedSemaphorePermit),
    End(Vec<(String, String)>),
}

pub(super) fn rejected(status: StatusCode) -> hyper::Response<HyperRespBody> {
    simple_response(
        status,
        match status {
            StatusCode::PAYLOAD_TOO_LARGE => "Payload Too Large",
            StatusCode::REQUEST_TIMEOUT => "Request Timeout",
            StatusCode::SERVICE_UNAVAILABLE => "Server Busy",
            _ => "Bad Request",
        },
    )
}

async fn reserve(
    budget: &Arc<Semaphore>,
    units: usize,
) -> Result<OwnedSemaphorePermit, StatusCode> {
    budget
        .clone()
        .acquire_many_owned(units as u32)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

async fn timed<T>(
    cfg: &ServerConfig,
    read: impl Future<Output = Result<T, StatusCode>>,
) -> Result<T, StatusCode> {
    match cfg.idle_timeout {
        Some(dur) => tokio::time::timeout(dur, read)
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?,
        None => read.await,
    }
}

pub(super) async fn collect(
    cfg: &ServerConfig,
    incoming: &mut Incoming,
) -> Result<(Option<Vec<u8>>, Vec<OwnedSemaphorePermit>), StatusCode> {
    timed(cfg, async {
        let mut bytes = Vec::new();
        let mut permits = Vec::new();
        let mut charged = 0;
        while let Some(frame) = incoming.frame().await {
            let frame = frame.map_err(|_| StatusCode::BAD_REQUEST)?;
            if let Ok(data) = frame.into_data() {
                let len = bytes.len().saturating_add(data.len());
                if len > cfg.max_buffered_body_bytes {
                    return Err(StatusCode::PAYLOAD_TOO_LARGE);
                }
                let units = len.div_ceil(BODY_BUDGET_UNIT);
                if units > charged {
                    permits.push(reserve(&cfg.body_budget, units - charged).await?);
                    charged = units;
                }
                bytes.extend_from_slice(&data);
            }
        }
        Ok(((!bytes.is_empty()).then_some(bytes), permits))
    })
    .await
}

// @ref LLP 0019.003#5-http-server — distinguish a complete upload
// followed by a half-close from a body still waiting for more bytes.
async fn next_frame(
    body: &mut Incoming,
    conn: &HttpConnection,
    id: u64,
    chunked: bool,
) -> Result<Option<hyper::body::Frame<Bytes>>, StatusCode> {
    use futures_util::FutureExt;
    // Hyper can be reading the next head while the previous body
    // channel remains open. Trust its decoded Content-Length.
    if hyper::body::Body::is_end_stream(body) {
        return Ok(None);
    }
    let next = body.frame();
    tokio::pin!(next);
    let frame = tokio::select! {
        biased;
        frame = &mut next => frame,
        _ = conn.upload_eof(id) => {
            // Catch a frame queued between the two polls.
            if let Some(last) = next.as_mut().now_or_never() {
                last
            } else if chunked && conn.release_reader(id) {
                // Hyper 1.13 can retain validated trailers behind the
                // sender's shutdown error after an early response.
                // Require a real trailer frame from Hyper in that case.
                let last = match next.await {
                    Some(Err(e)) if e.is_incomplete_message() => body.frame().now_or_never().flatten(),
                    other => other,
                };
                let trailers = last.and_then(Result::ok).filter(|f| f.is_trailers());
                return trailers.map(Some).ok_or(StatusCode::BAD_REQUEST);
            } else {
                return Err(StatusCode::BAD_REQUEST);
            }
        },
    };
    frame.transpose().map_err(|_| StatusCode::BAD_REQUEST)
}

impl Input {
    // Reading ahead must not act on a peer's half-close or report a failure
    // before the application has asked for that part of the body.
    async fn next(
        &self,
        body: &mut Incoming,
        conn: &HttpConnection,
        id: u64,
    ) -> Result<Option<hyper::body::Frame<Bytes>>, StatusCode> {
        self.slot
            .until(|ahead| {
                ahead.complete
                    || ahead.starved()
                    || ahead.bytes < self.window && ahead.parts.len() < READ_AHEAD_PARTS
            })
            .await;
        if hyper::body::Body::is_end_stream(body) {
            return Ok(None);
        }
        let early = tokio::select! {
            biased;
            frame = body.frame() => Some(frame.transpose()),
            _ = conn.upload_eof(id) => None,
        };
        match early {
            Some(Ok(frame)) => Ok(frame),
            Some(Err(_)) => {
                self.slot.demanded().await;
                Err(StatusCode::BAD_REQUEST)
            }
            None => {
                self.slot.demanded().await;
                next_frame(body, conn, id, self.capture.is_some()).await
            }
        }
    }

    async fn charge(
        &self,
        budget: &Arc<Semaphore>,
        len: usize,
    ) -> Result<OwnedSemaphorePermit, StatusCode> {
        let units = len.div_ceil(BODY_BUDGET_UNIT);
        if budget.available_permits() > READ_AHEAD_RESERVE + units
            && let Ok(permit) = budget.clone().try_acquire_many_owned(units as u32)
        {
            return Ok(permit);
        }
        self.slot.demanded().await;
        // What is left of a complete body is in memory already. Pass it on
        // without using the half of the budget that is kept for reads.
        tokio::select! {
            biased;
            _ = self.slot.until(|ahead| ahead.complete) => reserve(budget, 0).await,
            permit = reserve(budget, units) => permit,
        }
    }

    fn trailers(&self, trailers: &http::HeaderMap) -> Vec<(String, String)> {
        let fields = self
            .capture
            .as_ref()
            .and_then(|c| c.lock().unwrap().fields(trailers));
        match fields {
            Some(fields) => fields.0,
            None => trailers
                .iter()
                .map(|(k, v)| {
                    (
                        k.to_string(),
                        v.as_bytes().iter().copied().map(char::from).collect(),
                    )
                })
                .collect(),
        }
    }

    async fn read(
        &self,
        cfg: &ServerConfig,
        mut body: Incoming,
        id: u64,
        tx: &Sender<HostEvent>,
        conn: &HttpConnection,
    ) -> Result<Part, StatusCode> {
        while let Some(frame) = self.next(&mut body, conn, id).await? {
            match frame.into_data() {
                Ok(data) => {
                    let permit = self.charge(&cfg.body_budget, data.len()).await?;
                    self.slot.put(id, tx, Part::Data(data, permit), None)?;
                }
                Err(frame) => {
                    let trailers = frame.into_trailers().map_err(|_| StatusCode::BAD_REQUEST)?;
                    return Ok(Part::End(self.trailers(&trailers)));
                }
            }
        }
        Ok(Part::End(Vec::new()))
    }
}

impl Source {
    async fn pump(
        self,
        active: Arc<InFlight>,
        body: Incoming,
        id: u64,
        tx: Sender<HostEvent>,
        conn: Arc<HttpConnection>,
    ) -> Result<(), StatusCode> {
        let end = tokio::select! {
            biased;
            _ = self.cancel => None,
            end = self.input.read(&active.config, body, id, &tx, &conn) => Some(end?),
        };
        // A completed response may have released the other reference.
        let finish = Finish {
            conn,
            id,
            tx: tx.clone(),
            _active: active,
        };
        match end {
            Some(end) => self.input.slot.put(id, &tx, end, Some(finish)),
            None => Ok(()),
        }
    }

    pub(super) async fn respond(
        self,
        active: Arc<InFlight>,
        incoming: Incoming,
        id: u64,
        tx: Sender<HostEvent>,
        mut response: oneshot::Receiver<OutboundResponse>,
        conn: Arc<HttpConnection>,
    ) -> Result<Result<OutboundResponse, oneshot::error::RecvError>, StatusCode> {
        let chunked = self.input.capture.is_some();
        let mut pump = Box::pin(self.pump(active, incoming, id, tx.clone(), conn.clone()));
        tokio::select! {
            biased;
            result = &mut pump => {
                result?;
                Ok(response.await)
            }
            head = &mut response => {
                // A handler can pipe the request straight to the response.
                // After sending headers, a read failure must close
                // this connection. No second response can be sent.
                if head.is_ok() {
                    conn.committed(id);
                    tokio::spawn(async move {
                        if pump.await.is_err() {
                            let _ = tx.send(HostEvent::HttpServer(HttpServerEvent::ClientClosed { req_id: id }));
                            conn.close.notify_one();
                        }
                    });
                    // Let Hyper deliver any buffered final frame while
                    // still writing this response. Never wait for the peer.
                    if chunked {
                        tokio::task::yield_now().await;
                    }
                }
                Ok(head)
            }
        }
    }
}

impl PendingReqChannels {
    pub(super) fn handoff(&mut self, conn: &HttpConnection, sender: oneshot::Sender<Upgrade>) {
        if let Some(guard) = &self.guard {
            guard.client_closed_sent.store(true, Ordering::Release);
        }
        *conn.upgrade.lock().unwrap() = Some(sender);
        conn.close.notify_one();
    }
}

// @ref LLP 0019.003#5-http-server — hand over every ready part in one turn
// of the event loop, as long as the stream has room.
pub(super) fn deliver(vm: &mut Vm, root: usize, id: u64, slot: &Slot) -> Result<(), VmError> {
    for _ in 0..slot.ready() {
        let Some(part) = slot.take() else { break };
        if !deliver_part(vm, root, id, part)? {
            break;
        }
    }
    Ok(())
}

// Returns whether the stream has room for another part.
fn deliver_part(vm: &mut Vm, root: usize, id: u64, part: Part) -> Result<bool, VmError> {
    let mut scope = vm.root_scope();
    let arg = match part {
        Part::Data(bytes, _permit) => crate::host::alloc_u8_array(scope.vm(), bytes.to_vec())
            .map_err(|_| VmError::OutOfMemory)?,
        Part::End(trailers) => {
            let pairs = alloc_array(scope.vm(), trailers.len() * 2, ElementsKind::PackedValues)
                .map_err(|_| VmError::OutOfMemory)?;
            let key = scope.root(Value::from_object(pairs));
            for (name, value) in &trailers {
                for field in [name, value] {
                    let s = scope
                        .vm()
                        .alloc_str(field)
                        .map_err(|_| VmError::OutOfMemory)?;
                    let p = scope.get_ptr(key);
                    array_push(scope.vm(), p, Value::from_string(s))
                        .map_err(|_| VmError::OutOfMemory)?;
                }
            }
            // Do not give the raw socket to TCP until Hyper has consumed all
            // framing, including trailers. A failed upload drops the sender.
            let pending = shared_pending_map();
            let mut map = pending.lock().unwrap();
            if let Some(p) = map.get_mut(&id) {
                if let Some(sender) = p.upload.take().and_then(|u| u.handoff)
                    && let Some(conn) = p.upgrade.take()
                {
                    p.handoff(&conn, sender);
                } else if p.head_tx.is_none() && p.stream_tx.is_none() {
                    map.remove(&id);
                }
            }
            scope.get(key)
        }
    };
    let key = scope.root(arg);
    let obj = scope.vm_ref().root_at(root);
    let atom = scope.vm().roots.atoms.intern("onHttpUpload");
    let callback = get_prop_by_atom(scope.vm(), obj, atom);
    let args = [Value::from_f64(id as f64), scope.get(key)];
    let room = scope
        .vm()
        .call_value(callback, Value::UNDEFINED, &args)
        .map_err(|exc| VmError::Thrown(scope.vm().format_value(exc)))?;
    Ok(room == Value::TRUE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    fn input() -> Input {
        Input {
            capture: None,
            slot: Default::default(),
            window: READ_AHEAD,
        }
    }

    // @ref LLP 0019.003#5-http-server — frames that nobody has read stay out
    // of the half of the budget that is kept for reads.
    #[tokio::test]
    async fn unread_frames_leave_the_reserve_alone() {
        let input = input();
        let budget = Arc::new(Semaphore::new(READ_AHEAD_RESERVE));
        assert!(input.charge(&budget, 1).now_or_never().is_none());
        // The next request has started, so the rest of this body passes.
        assert!(input.slot.complete().now_or_never().is_none());
        let permit = input.charge(&budget, 1).now_or_never().unwrap().unwrap();
        assert_eq!(permit.num_permits(), 0);
        assert_eq!(budget.available_permits(), READ_AHEAD_RESERVE);
    }

    // @ref LLP 0019.003#5-http-server — a wakeup from the VM thread is in a
    // queue that Tokio checks last. The next request still waits for the end.
    #[tokio::test]
    async fn next_request_waits_for_the_end() {
        let input = input();
        let slot = input.slot.clone();
        let (tx, _rx) = std::sync::mpsc::channel();
        let permit = reserve(&Arc::new(Semaphore::new(1)), 1).await.unwrap();
        let part = Part::Data(Bytes::from_static(b"x"), permit);
        slot.put(1, &tx, part, None).unwrap();
        tokio::spawn(async move {
            input.slot.until(|ahead| ahead.complete).await;
            input.slot.put(1, &tx, Part::End(Vec::new()), None).unwrap();
        });
        tokio::task::yield_now().await;
        let vm = slot.clone();
        std::thread::spawn(move || drop(vm.take())).join().unwrap();
        let next = tokio::spawn(async move {
            slot.complete().await;
            matches!(slot.take(), Some(Part::End(_)))
        });
        assert!(next.await.unwrap());
    }

    // A read that waits for the budget must not hold the next request. The
    // upload task then stops without an end, as after a failure.
    #[tokio::test]
    async fn next_request_does_not_wait_for_the_budget() {
        let input = input();
        let slot = input.slot.clone();
        slot.ahead.lock().unwrap().wanted = true;
        let task = tokio::spawn(async move {
            let budget = Arc::new(Semaphore::new(0));
            input.charge(&budget, 1).await.unwrap().num_permits()
        });
        tokio::task::yield_now().await;
        slot.complete().await;
        assert_eq!(task.await.unwrap(), 0);
    }
}
