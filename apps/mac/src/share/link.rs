//! The connection to one kwant server: `GET /api/device-link/ws`, the frames of
//! `kwnt::device_link::proto`. One task per server with something shared; it connects again by
//! itself and stops when nothing is on or the server says to stop.
//!
//! The server is not trusted: a call runs only for a share that is switched on here, that it has
//! acknowledged, and a tool in the list this Mac last sent.

use super::log::Line;
use super::run::{self, Fail, State};
use super::store::{self, Cleared};
use super::{strip, trimmed_info, trimmed_tool, DropCall, Hub, Inner, Running, Status};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use kwnt::device_link::proto::{self, call_error, close, MacFrame, ServerFrame, ShareState};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, Notify, Semaphore};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{header, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const PATH: &str = "/api/device-link/ws";
/// How long opening the connection may take.
const CONNECT_WAIT: Duration = Duration::from_secs(30);
/// Without a sign-in cookie, how long before looking again.
const NO_COOKIE_AGAIN: Duration = Duration::from_secs(5);
/// A link that held this long starts the waits from the beginning.
const STEADY: Duration = Duration::from_secs(60);
/// How long the last messages get to leave before the socket is dropped.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// The wall clock running this far ahead of the monotonic one between two ticks: the Mac slept
/// (the monotonic clock stands still during sleep on macOS and Linux). A stall moves both.
const SLEPT: Duration = Duration::from_secs(10);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

enum Ended {
    /// Try again, after a wait that grows.
    Again,
    /// Nothing is shared any more and the server has heard.
    Idle,
    /// Don't try again until the person does something.
    Stop,
}

/// Waits `limit`, or until the person did something.
async fn pause(limit: Duration, kick: &Notify) {
    tokio::select! {
        _ = kick.notified() => {}
        _ = tokio::time::sleep(limit) => {}
    }
}

pub(super) async fn run(hub: Arc<Hub>, origin: String, kick: Arc<Notify>) {
    let mut failures = 0u32;
    loop {
        {
            let mut inner = hub.lock();
            let wanted = inner.saved.servers.get(&origin).is_some_and(|s| s.any_on() || s.announced);
            if !wanted {
                // decided and removed under one lock, so `ensure_link` can't kick a task that left
                inner.tasks.remove(&origin);
                if let Some(link) = inner.links.get_mut(&origin) {
                    if matches!(link.status, Status::Connecting | Status::Connected | Status::Unreachable) {
                        link.status = Status::Idle;
                    }
                }
                drop(inner);
                hub.around.changed();
                return;
            }
        }
        let cookie = {
            let (around, origin) = (hub.around.clone(), origin.clone());
            tokio::task::spawn_blocking(move || around.cookie(&origin)).await.ok().flatten()
        };
        // kept before the server can turn it away
        hub.lock().links.entry(origin.clone()).or_default().sign_in = cookie.clone();
        let Some(cookie) = cookie else {
            hub.set_status(&origin, Status::SignedOut);
            pause(NO_COOKIE_AGAIN, &kick).await;
            continue;
        };
        if hub.status(&origin) != Status::Unreachable {
            hub.set_status(&origin, Status::Connecting);
        }
        let started = Instant::now();
        match session(&hub, &origin, cookie).await {
            Ended::Idle => continue,
            Ended::Stop => return,
            Ended::Again => {}
        }
        if started.elapsed() >= STEADY {
            failures = 0;
        }
        let cap = Duration::from_secs((1u64 << failures.min(6)).min(60));
        failures += 1;
        // anywhere up to the cap, so many Macs don't come back to a restarted server at once
        let wait = Duration::from_millis((uuid::Uuid::new_v4().as_u128() % cap.as_millis()) as u64);
        pause(wait, &kick).await;
    }
}

fn request(origin: &str, cookie: HeaderValue) -> Option<tokio_tungstenite::tungstenite::handshake::client::Request> {
    let mut url = crate::target::parse_address(origin).ok()?.origin.page(PATH);
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    url.set_scheme(scheme).ok()?;
    let mut request = url.as_str().into_client_request().ok()?;
    let headers = request.headers_mut();
    let mut cookie = cookie;
    cookie.set_sensitive(true);
    headers.insert(header::COOKIE, cookie);
    headers.insert(header::SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static(proto::SUBPROTOCOL));
    Some(request)
}

/// The writer: what answers and holds the link goes before what carries results.
async fn write(
    mut sink: SplitSink<Socket, Message>,
    mut control: mpsc::Receiver<Message>,
    mut data: mpsc::Receiver<Message>,
) {
    loop {
        let message = tokio::select! {
            biased;
            Some(m) = control.recv() => m,
            Some(m) = data.recv() => m,
            else => break,
        };
        if !matches!(tokio::time::timeout(proto::WRITE_WAIT, sink.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
    let _ = sink.close().await;
}

/// The two queues into the writer.
#[derive(Clone)]
struct Out {
    control: mpsc::Sender<Message>,
    data: mpsc::Sender<Message>,
}

fn text(frame: &MacFrame) -> Message {
    Message::Text(serde_json::to_string(frame).expect("a frame is plain JSON"))
}

impl Out {
    /// False once the writer has given up.
    async fn send(&self, frame: &MacFrame) -> bool {
        self.control.send(text(frame)).await.is_ok()
    }
}

/// Stops the writer, and with it the socket, however the session ends: also when it is dropped
/// because the server was signed out of or removed.
struct Writer(tokio::task::JoinHandle<()>);

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Drops every running call of this server without answering: nobody is waiting.
pub(super) fn drop_calls(inner: &mut Inner, origin: &str) {
    for call in inner.calls.values_mut().filter(|c| c.origin == origin) {
        if let Some(cancel) = call.cancel.take() {
            let _ = cancel.send(DropCall::Server);
        }
    }
}

async fn session(hub: &Arc<Hub>, origin: &str, cookie: HeaderValue) -> Ended {
    let Some(request) = request(origin, cookie) else {
        tracing::warn!("a shared server's address can't be used");
        return Ended::Stop;
    };
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(proto::MAX_SOCKET_MESSAGE_BYTES);
    config.max_frame_size = Some(proto::MAX_SOCKET_MESSAGE_BYTES);
    let connect = tokio_tungstenite::connect_async_with_config(request, Some(config), false);
    let socket = match tokio::time::timeout(CONNECT_WAIT, connect).await {
        Ok(Ok((socket, _))) => socket,
        Ok(Err(WsError::Http(response))) => {
            let status = response.status().as_u16();
            let body = response.body().as_deref().map(String::from_utf8_lossy).unwrap_or_default();
            if status == 401 && body.contains("session_required") {
                hub.server_dropped_us(origin, None, Status::SignedOut);
                return Ended::Stop;
            }
            // a server from before device links answers with a page, or has no such address
            let old = matches!(status, 200 | 404 | 405);
            tracing::info!(status, "the server didn't open a device link");
            hub.set_status(origin, if old { Status::ServerTooOld } else { Status::Unreachable });
            return Ended::Again;
        }
        Ok(Err(_)) | Err(_) => {
            hub.set_status(origin, Status::Unreachable);
            return Ended::Again;
        }
    };

    let (sink, mut stream) = socket.split();
    let (control, control_queue) = mpsc::channel(proto::CONTROL_QUEUE);
    let (data, data_queue) = mpsc::channel(4);
    let out = Out { control, data };
    let mut writer = Writer(tokio::spawn(write(sink, control_queue, data_queue)));

    let device_id = {
        let mut inner = hub.lock();
        inner.saved.server(origin).device_id.clone()
    };
    let hello = MacFrame::Hello {
        v: proto::VERSION,
        device_id,
        label: hub.around.label(),
        app_version: Some(hub.around.version()),
        features: Vec::new(),
    };
    let mut link = Session {
        hub: hub.clone(),
        origin: origin.to_string(),
        host: crate::target::parse_address(origin).map(|a| a.origin.host()).unwrap_or_default(),
        out: out.clone(),
        welcomed: false,
        rev: 0,
        last: None,
        seen: HashSet::new(),
        slots: Arc::new(Semaphore::new(proto::MAX_CALLS_PER_LINK)),
        share_slots: HashMap::new(),
    };
    if !out.send(&hello).await {
        return Ended::Again;
    }

    let mut changes = hub.rev.subscribe();
    let mut ping = tokio::time::interval(proto::PING_EVERY);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut clocks = (SystemTime::now(), Instant::now());
    let mut heard = Instant::now();
    let connected = Instant::now();
    let ended = loop {
        tokio::select! {
            message = stream.next() => match message {
                Some(Ok(Message::Text(body))) => {
                    heard = Instant::now();
                    match serde_json::from_str::<ServerFrame>(&body) {
                        Ok(frame) => if let Some(ended) = link.frame(frame).await { break ended },
                        Err(e) => {
                            tracing::warn!(error = %e, "the server sent a message this Mac can't read");
                            break Ended::Again;
                        }
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    break link.closed(frame.map(|f| u16::from(f.code)));
                }
                Some(Ok(_)) => heard = Instant::now(),
                Some(Err(_)) | None => break Ended::Again,
            },
            changed = changes.changed() => {
                if changed.is_err() || !link.send_shares().await {
                    break Ended::Again;
                }
            }
            _ = ping.tick() => {
                if out.control.send(Message::Ping(Vec::new())).await.is_err() {
                    break Ended::Again;
                }
            }
            _ = tick.tick() => {
                let now = (SystemTime::now(), Instant::now());
                let slept = now.0.duration_since(clocks.0).is_ok_and(|wall| wall.saturating_sub(now.1 - clocks.1) > SLEPT);
                clocks = now;
                let silent = heard.elapsed() > proto::SILENT_AFTER;
                let no_welcome = !link.welcomed && connected.elapsed() > proto::HELLO_WAIT;
                if slept || silent || no_welcome {
                    break Ended::Again;
                }
            }
        }
    };

    {
        let mut inner = hub.lock();
        drop_calls(&mut inner, origin);
        if let Some(state) = inner.links.get_mut(origin) {
            state.acked.clear();
            state.sent.clear();
            if matches!(ended, Ended::Again) && matches!(state.status, Status::Connected | Status::Connecting) {
                state.status = Status::Unreachable;
            }
        }
    }
    hub.around.changed();
    // we end it: what is queued (an empty list, "stopped on the Mac") still goes out
    if !matches!(ended, Ended::Again) {
        drop((link, out));
        let _ = tokio::time::timeout(LAST_WORDS, &mut writer.0).await;
    }
    ended
}

struct Session {
    hub: Arc<Hub>,
    origin: String,
    host: String,
    out: Out,
    welcomed: bool,
    rev: u64,
    /// The list last sent, as JSON, and whether it was empty.
    last: Option<(String, bool)>,
    /// Call ids seen on this link: none runs twice.
    seen: HashSet<String>,
    slots: Arc<Semaphore>,
    share_slots: HashMap<String, Arc<Semaphore>>,
}

impl Session {
    async fn frame(&mut self, frame: ServerFrame) -> Option<Ended> {
        match frame {
            ServerFrame::Welcome { known, spaces, .. } => return self.welcome(known, spaces).await,
            _ if !self.welcomed => {}
            ServerFrame::SharesOk { rev, shares } => return self.answered(rev, shares),
            ServerFrame::Unshare { share_id } => self.unshared(&share_id),
            ServerFrame::Call { id, share_id, tool, arguments, timeout_secs, bot, avatar } => {
                self.call(Call { id, share_id, tool, arguments, timeout_secs, bot, avatar }).await;
            }
            ServerFrame::Cancel { id, .. } => {
                let mut inner = self.hub.lock();
                if let Some(cancel) = inner.calls.get_mut(&(self.origin.clone(), id)).and_then(|c| c.cancel.take()) {
                    let _ = cancel.send(DropCall::Server);
                }
                self.hub.note(&mut inner, &self.origin);
                drop(inner);
                self.hub.around.changed();
            }
            ServerFrame::Unknown => {}
        }
        None
    }

    async fn welcome(&mut self, known: bool, spaces: Vec<proto::SpaceRef>) -> Option<Ended> {
        let forgot = {
            let mut inner = self.hub.lock();
            !known && inner.saved.server(&self.origin).linked
        };
        if forgot {
            // signed out or removed while this Mac was away
            self.hub.server_dropped_us(&self.origin, Some(Cleared::Removed), Status::Idle);
            let empty = MacFrame::Shares { rev: 1, shares: Vec::new(), more: false };
            self.out.send(&empty).await;
            return Some(Ended::Stop);
        }
        {
            let mut inner = self.hub.lock();
            inner.saved.server(&self.origin).linked = true;
            self.hub.save(&inner);
            let link = inner.links.entry(self.origin.clone()).or_default();
            link.status = Status::Connected;
            link.spaces = spaces;
        }
        self.welcomed = true;
        self.hub.around.changed();
        (!self.send_shares().await).then_some(Ended::Again)
    }

    /// Sends the whole list when it differs from the last one sent. False: the link is gone.
    async fn send_shares(&mut self) -> bool {
        if !self.welcomed {
            return true;
        }
        let (list, frames) = {
            let mut inner = self.hub.lock();
            let list = self.hub.shares(&mut inner, &self.origin);
            let json = serde_json::to_string(&list).expect("plain JSON");
            if self.last.as_ref().is_some_and(|(sent, _)| *sent == json) {
                return true;
            }
            self.rev += 1;
            self.last = Some((json.clone(), list.is_empty()));
            let names = list
                .iter()
                .map(|s| {
                    (s.share_id.clone(), s.tools.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect())
                })
                .collect();
            if let Some(link) = inner.links.get_mut(&self.origin) {
                link.sent = names;
                link.acked.retain(|id| list.iter().any(|s| &s.share_id == id));
            }
            let server = inner.saved.server(&self.origin);
            if !list.is_empty() && !server.announced {
                server.announced = true;
                self.hub.save(&inner);
            }
            let split = json.len() > proto::SPLIT_SHARES_ABOVE_BYTES && list.len() > 1;
            (list, split)
        };
        let rev = self.rev;
        if !frames {
            return self.out.send(&MacFrame::Shares { rev, shares: list, more: false }).await;
        }
        let count = list.len();
        for (i, share) in list.into_iter().enumerate() {
            let frame = MacFrame::Shares { rev, shares: vec![share], more: i + 1 < count };
            if !self.out.send(&frame).await {
                return false;
            }
        }
        true
    }

    fn answered(&mut self, rev: u64, answers: Vec<proto::ShareAnswer>) -> Option<Ended> {
        if rev != self.rev {
            return None;
        }
        let mut inner = self.hub.lock();
        let mut acked = HashSet::new();
        for answer in answers {
            match answer.refused {
                Some(code) => self.hub.refuse(&mut inner, &self.origin, &answer.share_id, &code),
                None => {
                    if let Some(share) = inner.saved.server(&self.origin).share_mut(&answer.share_id) {
                        share.accepted = true;
                        share.space_id = answer.space_id.clone().or(share.space_id.take());
                    }
                    if let (Some(id), Some(link)) = (answer.server_id, inner.links.get_mut(&self.origin)) {
                        link.ids.insert(answer.share_id.clone(), id);
                    }
                    acked.insert(answer.share_id);
                }
            }
        }
        if let Some(link) = inner.links.get_mut(&self.origin) {
            link.acked = acked;
        }
        let empty = self.last.as_ref().is_some_and(|(_, empty)| *empty);
        let server = inner.saved.server(&self.origin);
        let idle = empty && !server.any_on();
        if empty {
            server.announced = false;
        }
        self.hub.save(&inner);
        drop(inner);
        self.hub.changed();
        idle.then_some(Ended::Idle)
    }

    fn unshared(&mut self, share_id: &str) {
        let mut inner = self.hub.lock();
        self.hub.refuse(&mut inner, &self.origin, share_id, proto::refused::REMOVED);
        // the person did this on the server: there is nothing to explain
        if let Some(link) = inner.links.get_mut(&self.origin) {
            link.refused.clear();
        }
        self.hub.save(&inner);
        drop(inner);
        self.hub.changed();
    }

    fn closed(&mut self, code: Option<u16>) -> Ended {
        match code {
            Some(close::PROTOCOL | close::TOO_OLD) => {
                self.hub.set_status(&self.origin, Status::AppTooOld);
                Ended::Stop
            }
            Some(close::SIGNED_OUT) => {
                self.hub.server_dropped_us(&self.origin, None, Status::SignedOut);
                Ended::Stop
            }
            Some(close::REPLACED) => {
                self.hub.set_status(&self.origin, Status::Replaced);
                Ended::Stop
            }
            Some(close::REMOVED) => {
                self.hub.server_dropped_us(&self.origin, Some(Cleared::Removed), Status::Idle);
                Ended::Stop
            }
            _ => Ended::Again,
        }
    }

    async fn answer_error(&self, id: String, code: &str, message: &str) {
        let error = proto::CallError { code: code.into(), message: message.into() };
        self.out.send(&MacFrame::Result { id, result: None, error: Some(error) }).await;
    }

    async fn call(&mut self, call: Call) {
        if self.seen.len() > 10_000 {
            self.seen.clear();
        }
        if !self.seen.insert(call.id.clone()) {
            return;
        }
        let registered = {
            let mut inner = self.hub.lock();
            let link = inner.links.get(&self.origin);
            let listed = link.is_some_and(|l| {
                l.acked.contains(&call.share_id) && l.sent.get(&call.share_id).is_some_and(|t| t.contains(&call.tool))
            });
            let share = inner.saved.servers.get(&self.origin).and_then(|s| s.share(&call.share_id));
            let name = share.map(|s| s.name.clone()).unwrap_or_default();
            let program = share.filter(|s| s.on && listed).map(|s| s.program.clone());
            match program {
                Some(program) => {
                    let (cancel, cancelled) = oneshot::channel();
                    inner.next_seq += 1;
                    let running = Running {
                        origin: self.origin.clone(),
                        share_id: call.share_id.clone(),
                        bot: call.bot.clone(),
                        avatar: call.avatar.clone(),
                        tool: call.tool.clone(),
                        cancel: Some(cancel),
                        seq: inner.next_seq,
                    };
                    inner.calls.insert((self.origin.clone(), call.id.clone()), running);
                    self.hub.note(&mut inner, &self.origin);
                    Ok((name, program, cancelled))
                }
                None => Err(name),
            }
        };
        match registered {
            Ok((name, program, cancelled)) => {
                let share_slots = self
                    .share_slots
                    .entry(call.share_id.clone())
                    .or_insert_with(|| Arc::new(Semaphore::new(proto::MAX_CALLS_PER_SHARE)))
                    .clone();
                let task = CallTask {
                    hub: self.hub.clone(),
                    origin: self.origin.clone(),
                    host: self.host.clone(),
                    out: self.out.clone(),
                    slots: self.slots.clone(),
                    share_slots,
                    name,
                    program,
                };
                self.hub.around.changed();
                tokio::spawn(task.run(call, cancelled));
            }
            Err(name) => {
                self.hub.log.write(&Line {
                    host: &self.host,
                    bot: &call.bot,
                    server: &name,
                    tool: &call.tool,
                    outcome: call_error::NOT_SHARED,
                    millis: 0,
                    call: &call.id,
                });
                self.answer_error(call.id, call_error::NOT_SHARED, "That isn't shared from this Mac.").await;
            }
        }
    }
}

struct Call {
    id: String,
    share_id: String,
    tool: String,
    arguments: Value,
    timeout_secs: i64,
    bot: String,
    avatar: Option<String>,
}

struct CallTask {
    hub: Arc<Hub>,
    origin: String,
    host: String,
    out: Out,
    slots: Arc<Semaphore>,
    share_slots: Arc<Semaphore>,
    name: String,
    program: store::Program,
}

impl CallTask {
    async fn run(self, call: Call, mut cancelled: oneshot::Receiver<DropCall>) {
        let started = Instant::now();
        let mut dropped = None;
        let outcome = self.outcome(&call, &mut cancelled, &mut dropped).await;
        let (word, frames) = match dropped {
            // nobody waits for it
            Some(DropCall::Server) => (call_error::CANCELLED, Vec::new()),
            _ => answer(&call.id, outcome, &self.program),
        };
        self.hub.log.write(&Line {
            host: &self.host,
            bot: &call.bot,
            server: &self.name,
            tool: &call.tool,
            outcome: word,
            millis: started.elapsed().as_millis(),
            call: &call.id,
        });
        {
            let mut inner = self.hub.lock();
            inner.calls.remove(&(self.origin.clone(), call.id.clone()));
            self.hub.note(&mut inner, &self.origin);
        }
        self.hub.around.changed();
        // results wait behind nothing that keeps the link alive
        for frame in frames {
            let queue = match &frame {
                MacFrame::Result { error: Some(_), .. } => &self.out.control,
                _ => &self.out.data,
            };
            if queue.send(text(&frame)).await.is_err() {
                break;
            }
        }
    }

    /// Waits for a free place, then for the server, saying "working" while it does.
    async fn outcome(
        &self,
        call: &Call,
        cancelled: &mut oneshot::Receiver<DropCall>,
        dropped: &mut Option<DropCall>,
    ) -> Result<Value, (&'static str, String)> {
        let gone = |why: Result<DropCall, _>| why.unwrap_or(DropCall::Server);
        let cancel_error = || (call_error::CANCELLED, "Stopped on the Mac.".to_string());
        let permits = async {
            let link = self.slots.clone().acquire_owned().await.ok()?;
            let share = self.share_slots.clone().acquire_owned().await.ok()?;
            Some((link, share))
        };
        let _permits = tokio::select! {
            biased;
            why = &mut *cancelled => {
                *dropped = Some(gone(why));
                return Err(cancel_error());
            }
            permits = tokio::time::timeout(proto::CALL_SLOT_WAIT, permits) => match permits {
                Ok(Some(permits)) => permits,
                _ => return Err((call_error::BUSY, "Too many calls are running on the Mac.".into())),
            },
        };
        let seconds = if call.timeout_secs > 0 { call.timeout_secs.min(3600) } else { proto::DEFAULT_TIMEOUT_SECS };
        let (stop, stopped) = oneshot::channel::<()>();
        let running = {
            let inner = self.hub.lock();
            let runner = inner.runners.get(&(self.origin.clone(), call.share_id.clone()));
            // the call was allowed for one command: it never runs on another
            if runner.is_some_and(|r| *r.program() != self.program) {
                return Err(cancel_error());
            }
            runner.map(|r| {
                r.call(call.tool.clone(), call.arguments.clone(), Duration::from_secs(seconds as u64), async move {
                    // a sender dropped without a word is not a reason to stop
                    if stopped.await.is_err() {
                        std::future::pending::<()>().await;
                    }
                })
            })
        };
        let Some(running) = running else {
            return Err((call_error::NOT_RUNNING, "It isn't running on the Mac.".into()));
        };
        tokio::pin!(running);
        let mut working =
            tokio::time::interval_at(tokio::time::Instant::now() + proto::WORKING_EVERY, proto::WORKING_EVERY);
        let done = loop {
            tokio::select! {
                biased;
                why = &mut *cancelled => {
                    *dropped = Some(gone(why));
                    let _ = stop.send(());
                    let _ = running.await;
                    return Err(cancel_error());
                }
                done = &mut running => break done,
                _ = working.tick() => {
                    self.out.send(&MacFrame::Working { id: call.id.clone() }).await;
                }
            }
        };
        match done {
            Ok(result) => Ok(result.raw),
            Err(Fail::NotRunning) => Err((call_error::NOT_RUNNING, "It isn't running on the Mac.".into())),
            Err(Fail::Timeout) => Err((call_error::TIMEOUT, format!("No answer in {seconds} seconds."))),
            Err(Fail::Cancelled) => Err(cancel_error()),
            Err(Fail::Failed(message)) => Err((call_error::FAILED, message)),
        }
    }
}

/// The frames that carry a call's outcome, and the word the Mac's log gets for it.
fn answer(
    id: &str,
    outcome: Result<Value, (&'static str, String)>,
    program: &store::Program,
) -> (&'static str, Vec<MacFrame>) {
    let id = id.to_string();
    let failed = |code: &'static str, message: String| {
        let error = proto::CallError { code: code.into(), message };
        (code, vec![MacFrame::Result { id: id.clone(), result: None, error: Some(error) }])
    };
    let result = match outcome {
        Ok(result) => result,
        // what the program says can name its keys
        Err((code, message)) => return failed(code, strip::one_line(&run::details(&message, program), 500)),
    };
    let word = if result["isError"].as_bool() == Some(true) { "tool_error" } else { "ok" };
    let json = result.to_string();
    if json.len() > proto::MAX_RESULT_BYTES {
        return failed(call_error::TOO_LARGE, "The result is bigger than 32 MB.".into());
    }
    if json.len() <= proto::SPLIT_RESULT_ABOVE_BYTES {
        return (word, vec![MacFrame::Result { id, result: Some(result), error: None }]);
    }
    let mut frames = Vec::new();
    let mut rest = json.as_str();
    while !rest.is_empty() {
        let mut end = proto::PART_BYTES.min(rest.len());
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (part, left) = rest.split_at(end);
        rest = left;
        frames.push(MacFrame::Part {
            id: id.clone(),
            seq: frames.len() as u32,
            last: rest.is_empty(),
            data: part.into(),
        });
    }
    (word, frames)
}

impl Hub {
    /// The strip's memory follows the running calls.
    pub(super) fn note(&self, inner: &mut Inner, origin: &str) {
        let using = strip::using(inner, origin);
        inner.strips.entry(origin.to_string()).or_default().note(using, Instant::now());
    }

    /// The list to send: every share that is on, has its space, and fits.
    fn shares(&self, inner: &mut Inner, origin: &str) -> Vec<proto::Share> {
        let spaces = inner.links.get(origin).map_or(0, |l| l.spaces.len());
        let on: Vec<store::Share> = inner.saved.server(origin).shares.iter().filter(|s| s.on).cloned().collect();
        let mut list = Vec::new();
        for share in on {
            // held back until the person has said which space gets it
            if share.space_id.is_none() && !share.accepted && spaces > 1 {
                continue;
            }
            let state = inner.runners.get(&(origin.to_string(), share.share_id.clone())).map(|r| r.state());
            let (state, problem, info, tools) = match state {
                Some(State::Ready { tools, server_info }) => {
                    let tools: Vec<Value> = tools.iter().filter_map(trimmed_tool).collect();
                    if let Some(code) = super::too_big(&tools) {
                        self.refuse(inner, origin, &share.share_id, code);
                        continue;
                    }
                    (ShareState::Ready, None, trimmed_info(&server_info), tools)
                }
                Some(State::Failed { .. }) => {
                    let problem = Some("It didn’t start on the Mac.".to_string());
                    (ShareState::Failed, problem, Value::Null, Vec::new())
                }
                Some(State::Starting) | None => (ShareState::Starting, None, Value::Null, Vec::new()),
            };
            let fingerprint = inner.saved.fingerprint(&share.program);
            list.push(proto::Share {
                share_id: share.share_id,
                name: strip::one_line(&share.name, 60),
                space_id: share.space_id,
                state,
                problem,
                fingerprint,
                server_info: info,
                tools,
            });
        }
        list
    }

    /// The server didn't take a share, or removed it: switched off here too.
    fn refuse(&self, inner: &mut Inner, origin: &str, share_id: &str, code: &str) {
        let Some(share) = inner.saved.server(origin).share_mut(share_id) else {
            return;
        };
        share.on = false;
        let mut now = share_id.to_string();
        if code == proto::refused::REMOVED {
            // switched on again it is a new server there
            now = store::new_id();
            share.share_id = now.clone();
            share.accepted = false;
            share.space_id = None;
        }
        if code == proto::refused::SPACE {
            share.space_id = None;
        }
        self.drop_share(inner, origin, share_id);
        if let Some(link) = inner.links.get_mut(origin) {
            link.ids.remove(share_id);
            link.refused.insert(now, code.to_string());
        }
        self.save(inner);
    }
}
