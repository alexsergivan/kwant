//! mac-link: the Macs linked to this server right now and the servers each of them shares.
//!
//! The Mac app opens one WebSocket (`server::device_link`), says `hello` and sends the whole list
//! of what is switched on for this server. What it shares is saved (`db::device_links`); whether a
//! Mac is there is only known here, in memory, so after a restart every Mac is offline until it
//! connects again. Contract: docs/device-link.md.
//!
//! Everything that decides who is linked or what is shared runs one at a time, behind
//! [`DeviceLinks::gate`]: a sign-out can't fall between a Mac's check and its registration, and a
//! list that was on its way when the person removed something can't bring it back.
//!
//! Bots use the shared servers like any other (`mcp::client`, transport `device`); the calls
//! themselves are in [`calls`] and what is said when one fails is in [`words`].

mod calls;
pub mod proto;
pub mod words;

use crate::broker::PermissionBroker;
use crate::db::device_links::{ClearedGrants, SavedShare, ShareInput};
use crate::db::{Database, DbError};
use crate::drivers::events::RuntimeEvent;
use crate::mcp::{McpServerView, McpTool};
use crate::server::auth::ApiToken;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use chrono::{DateTime, Utc};
use futures::{stream::SplitSink, SinkExt, StreamExt};
use proto::{close, refused, MacFrame, ServerFrame, Share, ShareAnswer, ShareState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, watch, OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

/// How often a link looks at the clock: silence and the sign-in behind it.
const WATCH_EVERY: Duration = Duration::from_secs(2);
/// How long a closed socket is still read, so the close code gets there.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

type Sink = SplitSink<WebSocket, Message>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the Mac last said about one share.
#[derive(Debug, Clone, PartialEq)]
struct Live {
    state: ShareState,
    problem: Option<String>,
}

/// One Mac's open connection.
struct Link {
    link_id: String,
    device_id: String,
    session_id: String,
    /// By `share_id`; empty until its first list is saved.
    shares: Mutex<HashMap<String, Live>>,
    /// Its first list is saved.
    listed: AtomicBool,
    control: mpsc::Sender<ServerFrame>,
    /// Goes after `control`, so a cancel overtakes the calls that wait.
    calls: mpsc::Sender<ServerFrame>,
    /// The calls on this link by id. Locked after `shares` when both are.
    running: Mutex<HashMap<String, calls::Running>>,
    slots: Arc<Semaphore>,
    share_slots: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// Unfinished results in parts.
    part_bytes: Arc<AtomicUsize>,
    /// The close code the socket ends with; none when it is dead already.
    ended: Mutex<Option<(u16, &'static str)>>,
    closed: CancellationToken,
    since: Instant,
}

impl Link {
    /// Ends the link. The first reason given is the one sent.
    fn end(&self, why: Option<(u16, &'static str)>) {
        let mut ended = lock(&self.ended);
        if !self.closed.is_cancelled() {
            *ended = why;
            self.closed.cancel();
        }
    }

    /// Queues a frame. A Mac that doesn't take them is let go; it connects again.
    fn send(&self, frame: ServerFrame) {
        if self.control.try_send(frame).is_err() {
            self.end(Some((close::TRY_AGAIN, "too slow")));
        }
    }
}

/// A shared server as the API shows it (`McpServerView::device`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceView {
    pub id: String,
    /// The Mac's name.
    pub label: String,
    /// The Mac is connected and says the server is ready.
    pub online: bool,
    pub last_seen: Option<String>,
    /// "ask" or "bot".
    pub approval: String,
    /// Switched on on the Mac.
    pub shared: bool,
}

/// `GET /api/device-link/devices`.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub id: String,
    pub label: String,
    pub online: bool,
    pub last_seen: Option<String>,
    pub shares: Vec<ShareStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShareStatus {
    pub server_id: String,
    pub name: String,
    /// "ready", "starting" or "failed" as the Mac says, "stopped" when it is switched off there,
    /// "offline" when the Mac isn't connected.
    pub state: &'static str,
    pub problem: Option<String>,
    pub shared: bool,
    pub approval: String,
    pub tool_count: i64,
}

pub struct DeviceLinks {
    db: Database,
    broker: PermissionBroker,
    events: broadcast::Sender<RuntimeEvent>,
    api_token: Arc<ApiToken>,
    /// By device id.
    links: Mutex<HashMap<String, Arc<Link>>>,
    /// When each sign-in tried to link in the last minute.
    attempts: Mutex<HashMap<String, VecDeque<Instant>>>,
    slots: Arc<Semaphore>,
    /// When a Mac's link ended, by device id.
    left: Mutex<HashMap<String, Instant>>,
    /// Moves with every [`DeviceLinks::changed`], for a call that waits for its Mac.
    moved: watch::Sender<u64>,
    calls_made: AtomicU64,
    /// Unfinished results in parts, of all links.
    part_bytes: Arc<AtomicUsize>,
    /// See the module's own notes.
    gate: tokio::sync::Mutex<()>,
}

/// Text from the Mac that the person reads: one line, no control or invisible characters (which
/// could turn the text around), at most `max` characters.
fn clean(text: &str, max: usize) -> String {
    let hidden = |c: char| {
        c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let words = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    words.chars().filter(|c| !hidden(*c)).take(max).collect::<String>().trim().to_string()
}

/// An id the Mac made: letters, digits, `-` and `_`, at most 64.
fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Keeps only `keys` of an object.
fn only(v: &Value, keys: &[&str]) -> Value {
    let kept = keys.iter().filter_map(|k| v.get(*k).map(|x| (k.to_string(), x.clone())));
    Value::Object(kept.collect())
}

/// One entry of the Mac's list, cut to what is saved: a tool's name, description, input and
/// annotations, and what the server says it is. Anything else in it is dropped here, so a Mac that
/// sent how a server is started would leave no trace. `Err` says why it is refused.
fn normalize(share: Share) -> Result<(ShareInput, Live), &'static str> {
    if !valid_id(&share.share_id) || share.fingerprint.is_empty() || share.fingerprint.len() > 128 {
        return Err(refused::INVALID);
    }
    if share.tools.len() > proto::MAX_TOOLS_PER_SHARE {
        return Err(refused::TOO_MANY_TOOLS);
    }
    let tools: Vec<Value> = share
        .tools
        .iter()
        .filter(|t| t.get("name").and_then(Value::as_str).is_some_and(|n| !n.is_empty()))
        .map(|t| only(t, &["name", "description", "inputSchema", "annotations"]))
        .collect();
    let mut info = only(&share.server_info, &["name", "version", "title"]);
    if let Some(fields) = info.as_object_mut() {
        fields.retain(|_, v| v.is_string());
        fields.values_mut().for_each(|v| *v = json!(clean(v.as_str().unwrap_or(""), 100)));
    }
    if serde_json::to_string(&tools).map_or(true, |t| t.len() > proto::MAX_TOOL_LIST_BYTES) {
        return Err(refused::TOOLS_TOO_BIG);
    }
    let problem = share.problem.map(|p| clean(&p, proto::MAX_PROBLEM_CHARS)).filter(|p| !p.is_empty());
    let input = ShareInput {
        share_id: share.share_id,
        name: clean(&share.name, 200),
        space_id: share.space_id.filter(|s| !s.is_empty()),
        fingerprint: share.fingerprint,
        server_info: info,
        tools,
    };
    Ok((input, Live { state: share.state, problem }))
}

/// A list on its way in, which may take several messages.
#[derive(Default)]
struct Incoming {
    rev: u64,
    listed: usize,
    accepted: Vec<ShareInput>,
    live: HashMap<String, Live>,
    refused: Vec<ShareAnswer>,
}

impl Incoming {
    fn new(rev: u64) -> Self {
        Self { rev, ..Default::default() }
    }

    /// `false` when the list is longer than any honest Mac's.
    fn add(&mut self, shares: Vec<Share>) -> bool {
        for share in shares {
            self.listed += 1;
            if self.listed > proto::MAX_LISTED_SHARES {
                return false;
            }
            let share_id = clean(&share.share_id, 64);
            let entry = match normalize(share) {
                Ok((input, _)) if self.live.contains_key(&input.share_id) => Err((input.share_id, refused::INVALID)),
                Ok(_) if self.accepted.len() == proto::MAX_SHARES => Err((share_id, refused::TOO_MANY)),
                Ok(entry) => Ok(entry),
                Err(why) => Err((share_id, why)),
            };
            match entry {
                Ok((input, live)) => {
                    self.live.insert(input.share_id.clone(), live);
                    self.accepted.push(input);
                }
                Err((share_id, why)) => self.refused.push(refuse(share_id, why)),
            }
        }
        true
    }
}

fn refuse(share_id: String, why: &str) -> ShareAnswer {
    ShareAnswer { share_id, server_id: None, name: None, space_id: None, refused: Some(why.into()) }
}

/// Runs `work` to its end even when the request that asked for it is dropped: a row deleted without
/// its "Always allow" answers leaving memory would be half a removal.
async fn to_the_end<T: Send + 'static>(work: impl Future<Output = Result<T, DbError>> + Send + 'static) -> Result<T, DbError> {
    match tokio::spawn(work).await {
        Ok(done) => done,
        Err(e) => Err(DbError::Conflict(format!("the change didn't finish: {e}"))),
    }
}

impl DeviceLinks {
    pub fn new(db: Database, broker: PermissionBroker, events: broadcast::Sender<RuntimeEvent>, api_token: Arc<ApiToken>) -> Self {
        Self {
            db,
            broker,
            events,
            api_token,
            links: Default::default(),
            attempts: Default::default(),
            slots: Arc::new(Semaphore::new(proto::MAX_LINKS)),
            left: Default::default(),
            moved: watch::channel(0).0,
            calls_made: Default::default(),
            part_bytes: Default::default(),
            gate: Default::default(),
        }
    }

    // Who is there

    fn link(&self, device_id: &str) -> Option<Arc<Link>> {
        lock(&self.links).get(device_id).filter(|l| !l.closed.is_cancelled()).cloned()
    }

    fn live(&self, device_id: &str, share_id: &str) -> Option<Live> {
        let link = self.link(device_id)?;
        let live = lock(&link.shares).get(share_id).cloned();
        live
    }

    /// Whether a shared server can be used right now: its Mac is connected and says it is ready.
    pub async fn online(&self, server_id: &str) -> Result<bool, DbError> {
        let share = self.db.device_share(server_id).await?;
        Ok(share.is_some_and(|s| s.shared && self.live(&s.device_id, &s.share_id).is_some_and(|l| l.state == ShareState::Ready)))
    }

    /// How many Macs are connected.
    pub fn connected(&self) -> usize {
        lock(&self.links).values().filter(|l| !l.closed.is_cancelled()).count()
    }

    fn state_of(&self, s: &crate::db::device_links::DeviceShare) -> (&'static str, Option<String>) {
        if !s.shared {
            return ("stopped", None);
        }
        self.live(&s.device_id, &s.share_id).map_or(("offline", None), |l| (l.state.as_str(), l.problem))
    }

    /// Why a shared server can't be used, in the person's words; `None` when it can, or when
    /// `server_id` isn't shared from a Mac.
    pub async fn unavailable(&self, server_id: &str) -> Result<Option<String>, DbError> {
        let Some(s) = self.db.device_share(server_id).await? else { return Ok(None) };
        let (mac, on) = if s.label.is_empty() { ("Your Mac", "your Mac") } else { (s.label.as_str(), s.label.as_str()) };
        Ok(match self.state_of(&s).0 {
            "ready" => None,
            "stopped" => Some(format!("{} was turned off on {on}. Turn it on there to use it again.", words::readable(&s.name))),
            "offline" => Some(format!("{mac} is offline. Open kwant on it.")),
            _ => Some(format!("{} isn’t running on {on}. Open Share in kwant’s menu there to see why.", words::readable(&s.name))),
        })
    }

    /// The `connections` page's word for a shared server that is on: "connected", "offline" or
    /// "stopped" (switched off there, or not running).
    pub async fn connection_states(&self) -> HashMap<String, &'static str> {
        let shares = self.db.list_device_shares().await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not read the servers shared from Macs");
            Vec::new()
        });
        let word = |state| match state {
            "ready" => "connected",
            "offline" => "offline",
            _ => "stopped",
        };
        shares.iter().map(|s| (s.server_id.clone(), word(self.state_of(s).0))).collect()
    }

    /// Fills in [`McpServerView::device`]. A read that fails leaves it empty.
    pub async fn fill_views(&self, views: &mut [McpServerView]) {
        if !views.iter().any(|v| v.transport == crate::db::device_links::DEVICE_TRANSPORT) {
            return;
        }
        let shares = match self.db.list_device_shares().await {
            Ok(shares) => shares,
            Err(e) => {
                tracing::warn!(error = %e, "could not read the servers shared from Macs");
                return;
            }
        };
        for s in shares {
            if let Some(view) = views.iter_mut().find(|v| v.id == s.server_id) {
                let online = self.state_of(&s).0 == "ready";
                view.device = Some(DeviceView {
                    id: s.device_id,
                    label: s.label,
                    online,
                    last_seen: s.last_seen,
                    approval: s.approval,
                    shared: s.shared,
                });
            }
        }
    }

    /// What the server says it is and its tools, as last sent.
    pub async fn saved_tools(&self, server_id: &str) -> Result<Option<(Value, Vec<McpTool>)>, DbError> {
        self.db.device_share_tools(server_id).await
    }

    /// Every linked Mac with what it shares.
    pub async fn devices(self: &Arc<Self>) -> Result<Vec<DeviceStatus>, DbError> {
        let this = self.clone();
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            this.sweep().await
        })
        .await?;
        let shares = self.db.list_device_shares().await?;
        let devices = self.db.list_linked_devices().await?;
        Ok(devices
            .into_iter()
            .map(|d| DeviceStatus {
                online: self.link(&d.id).is_some(),
                shares: shares
                    .iter()
                    .filter(|s| s.device_id == d.id)
                    .map(|s| {
                        let (state, problem) = self.state_of(s);
                        ShareStatus {
                            server_id: s.server_id.clone(),
                            name: s.name.clone(),
                            state,
                            problem,
                            shared: s.shared,
                            approval: s.approval.clone(),
                            tool_count: s.tool_count,
                        }
                    })
                    .collect(),
                id: d.id,
                label: d.label,
                last_seen: d.last_seen,
            })
            .collect())
    }

    // Letting a Mac in

    /// Counts a try to link with this sign-in; `false` when there were too many in the last minute.
    pub fn may_try(&self, session_id: &str) -> bool {
        let now = Instant::now();
        let mut attempts = lock(&self.attempts);
        attempts.retain(|_, times| {
            times.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            !times.is_empty()
        });
        let times = attempts.entry(session_id.to_string()).or_default();
        if times.len() >= proto::MAX_ATTEMPTS_PER_MINUTE {
            return false;
        }
        times.push_back(now);
        true
    }

    /// A place for one more link; `None` when [`proto::MAX_LINKS`] are taken.
    pub fn slot(&self) -> Option<OwnedSemaphorePermit> {
        self.slots.clone().try_acquire_owned().ok()
    }

    /// Serves one Mac's connection until it ends. `session_id` is the sign-in its cookie named.
    pub async fn serve(self: Arc<Self>, socket: WebSocket, session_id: String, _slot: OwnedSemaphorePermit) {
        let (mut sink, mut stream) = socket.split();
        let hello = match tokio::time::timeout(proto::HELLO_WAIT, first_message(&mut stream)).await {
            Ok(Some(text)) => read_hello(&text),
            Ok(None) => return,
            Err(_) => Err((close::PROTOCOL, "no hello")),
        };
        let joined = match hello {
            Ok(hello) => self.clone().join(hello, session_id).await,
            Err(why) => Err(why),
        };
        let (link, frames) = match joined {
            Ok(joined) => joined,
            Err(why) => {
                say_goodbye(&mut sink, Some(why)).await;
                drain(&mut stream).await;
                return;
            }
        };
        let writer = tokio::spawn(write_loop(sink, frames, link.clone()));
        self.read_loop(&mut stream, &link).await;
        self.leave(&link).await;
        // The writer sends the close code; what still comes in is read and dropped meanwhile
        drain(&mut stream).await;
        if writer.await.is_err() {
            tracing::warn!("a Mac link's writer stopped unexpectedly");
        }
    }

    /// Registers the Mac behind `hello`. The sign-in is read again here, behind the gate: one that
    /// ended since the request was let in gets [`close::SIGNED_OUT`] and nothing is registered.
    async fn join(self: Arc<Self>, hello: Hello, session_id: String) -> Result<(Arc<Link>, Frames), (u16, &'static str)> {
        let this = self.clone();
        let joined = to_the_end(async move {
            let _gate = this.gate.lock().await;
            if !this.api_token.signin.session_live(&session_id) {
                return Ok(Err((close::SIGNED_OUT, "signed out")));
            }
            this.sweep().await?;
            let (known, cleared) = this.db.link_device(&hello.device_id, &hello.label, hello.app_version.as_deref(), &session_id).await?;
            this.forget_grants(&cleared).await;
            let spaces = this.db.spaces_open_to_shares().await?;
            let (control, control_rx) = mpsc::channel(proto::CONTROL_QUEUE);
            let (calls, calls_rx) = mpsc::channel(proto::CALL_QUEUE);
            let link = Arc::new(Link {
                link_id: uuid::Uuid::new_v4().to_string(),
                device_id: hello.device_id.clone(),
                session_id,
                shares: Default::default(),
                listed: Default::default(),
                control,
                calls,
                running: Default::default(),
                slots: Arc::new(Semaphore::new(proto::MAX_CALLS_PER_LINK)),
                share_slots: Default::default(),
                part_bytes: Default::default(),
                ended: Mutex::new(None),
                closed: CancellationToken::new(),
                since: Instant::now(),
            });
            link.send(ServerFrame::Welcome {
                v: proto::VERSION,
                link_id: link.link_id.clone(),
                server_version: env!("CARGO_PKG_VERSION").into(),
                known,
                spaces: spaces.into_iter().map(|(id, name)| proto::SpaceRef { id, name }).collect(),
                limits: Default::default(),
                features: Vec::new(),
            });
            let old = lock(&this.links).insert(hello.device_id.clone(), link.clone());
            // The newest wins: the older one is usually half dead, from before the Mac slept
            if let Some(old) = old {
                old.end(Some((close::REPLACED, "linked again")));
            }
            tracing::info!(device = %link.device_id, link = %link.link_id, known, "a Mac linked");
            this.changed(&link.device_id);
            Ok(Ok((link, Frames { control: control_rx, calls: calls_rx })))
        })
        .await;
        joined.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not link a Mac");
            Err((close::TRY_AGAIN, "try again"))
        })
    }

    async fn read_loop(&self, stream: &mut (impl StreamExt<Item = Result<Message, axum::Error>> + Unpin), link: &Arc<Link>) {
        let mut tick = tokio::time::interval(WATCH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut heard = crate::clock::now();
        let mut checked = heard;
        let mut incoming: Option<Incoming> = None;
        loop {
            tokio::select! {
                _ = link.closed.cancelled() => return,
                _ = tick.tick() => {
                    let now = crate::clock::now();
                    if past(checked, now, proto::SESSION_CHECK_EVERY) {
                        checked = now;
                        if !self.api_token.signin.session_live(&link.session_id) {
                            return link.end(Some((close::SIGNED_OUT, "signed out")));
                        }
                    }
                    if past(heard, now, proto::SILENT_AFTER) {
                        return link.end(None);
                    }
                }
                message = stream.next() => {
                    heard = crate::clock::now();
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            if let Err(why) = self.take(link, &text, &mut incoming).await {
                                return link.end(Some(why));
                            }
                        }
                        Some(Ok(Message::Binary(_))) => return link.end(Some((close::PROTOCOL, "binary message"))),
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                        // Gone, or a message past what the socket takes at all
                        Some(Err(e)) => {
                            tracing::debug!(device = %link.device_id, error = %e, "a Mac link broke");
                            return link.end(Some((close::PROTOCOL, "unreadable message")));
                        }
                        Some(Ok(Message::Close(_))) | None => return link.end(None),
                    }
                }
            }
        }
    }

    /// Takes one message after `hello`.
    async fn take(&self, link: &Arc<Link>, text: &str, incoming: &mut Option<Incoming>) -> Result<(), (u16, &'static str)> {
        match read_frame(text)? {
            MacFrame::Hello { .. } => Err((close::PROTOCOL, "hello twice")),
            MacFrame::Shares { rev, shares, more } => {
                let mut list = incoming.take().filter(|l| l.rev == rev).unwrap_or_else(|| Incoming::new(rev));
                if !list.add(shares) {
                    return Err((close::PROTOCOL, "too many shares"));
                }
                if more {
                    *incoming = Some(list);
                    return Ok(());
                }
                self.apply(link, list).await
            }
            MacFrame::Working { id } => {
                link.working(&id);
                Ok(())
            }
            MacFrame::Result { id, result, error } => {
                link.answered(&id, result, error, text.len());
                Ok(())
            }
            MacFrame::Part { id, seq, last, data } => {
                link.part(&id, seq, last, &data, &self.part_bytes);
                Ok(())
            }
            MacFrame::Unknown => Ok(()),
        }
    }

    /// Saves a whole list and answers it.
    async fn apply(&self, link: &Arc<Link>, list: Incoming) -> Result<(), (u16, &'static str)> {
        let _gate = self.gate.lock().await;
        // Ended or replaced while it waited: this list is no longer the Mac's word
        if link.closed.is_cancelled() || !self.link(&link.device_id).is_some_and(|l| l.link_id == link.link_id) {
            return Ok(());
        }
        let applied = match self.db.apply_device_shares(&link.device_id, &link.session_id, &list.accepted).await {
            Ok(Some(applied)) => applied,
            Ok(None) => return Err((close::SIGNED_OUT, "signed out")),
            Err(e) => {
                tracing::warn!(device = %link.device_id, error = %e, "could not save what a Mac shares");
                return Err((close::TRY_AGAIN, "try again"));
            }
        };
        self.forget_grants(&applied.cleared).await;
        for id in &applied.other_program {
            crate::mcp::home_floor::forget(id);
        }
        let mut live = list.live;
        let mut answers = Vec::new();
        for share in applied.shares {
            answers.push(match share {
                SavedShare::Kept { share_id, server_id, name, space_id } => ShareAnswer {
                    share_id,
                    server_id: Some(server_id),
                    name: Some(name),
                    space_id: Some(space_id),
                    refused: None,
                },
                SavedShare::Removed { share_id } => {
                    live.remove(&share_id);
                    refuse(share_id, refused::REMOVED)
                }
                SavedShare::NoSpace { share_id } => {
                    live.remove(&share_id);
                    refuse(share_id, refused::SPACE)
                }
            });
        }
        answers.extend(list.refused);
        {
            let mut shares = lock(&link.shares);
            link.stop_shares(|id| !live.contains_key(id));
            lock(&link.share_slots).retain(|id, _| live.contains_key(id));
            *shares = live;
        }
        link.listed.store(true, Ordering::SeqCst);
        link.send(ServerFrame::SharesOk { rev: list.rev, shares: answers });
        self.changed(&link.device_id);
        Ok(())
    }

    /// The link ended: the Mac is offline, unless a newer link of it is registered already.
    async fn leave(&self, link: &Arc<Link>) {
        let code = lock(&link.ended).map(|(code, _)| code);
        tracing::info!(device = %link.device_id, link = %link.link_id, code, secs = link.since.elapsed().as_secs(), "a Mac link ended");
        let was_current = {
            let mut links = lock(&self.links);
            let ours = links.get(&link.device_id).is_some_and(|l| l.link_id == link.link_id);
            if ours {
                let mut left = lock(&self.left);
                left.retain(|_, at| at.elapsed() < Duration::from_secs(3600));
                left.insert(link.device_id.clone(), Instant::now());
                links.remove(&link.device_id);
            }
            ours
        };
        if !was_current {
            return;
        }
        if let Err(e) = self.db.touch_device(&link.device_id).await {
            tracing::warn!(device = %link.device_id, error = %e, "could not note when a Mac was last seen");
        }
        self.changed(&link.device_id);
    }

    // Taking it back

    fn changed(&self, device_id: &str) {
        self.moved.send_modify(|n| *n = n.wrapping_add(1));
        let _ = self.events.send(RuntimeEvent::DeviceLinkChanged { device_id: device_id.to_string() });
    }

    async fn forget_grants(&self, cleared: &[ClearedGrants]) {
        for c in cleared {
            self.broker.forget_server(&c.server, &c.kwant_ids).await;
        }
    }

    /// Closes the links `which` picks.
    fn end_links(&self, which: impl Fn(&Link) -> bool, why: (u16, &'static str)) {
        let ended: Vec<Arc<Link>> = {
            let mut links = lock(&self.links);
            let ended: Vec<Arc<Link>> = links.values().filter(|l| which(l)).cloned().collect();
            links.retain(|_, l| !which(l));
            ended
        };
        for link in ended {
            link.end(Some(why));
        }
    }

    /// Forgets the Macs linked with a sign-in that no longer holds. Behind the gate.
    async fn sweep(&self) -> Result<(), DbError> {
        for device in self.db.list_linked_devices().await? {
            if !self.api_token.signin.session_live(&device.session_id) {
                self.end_links(|l| l.session_id == device.session_id, (close::SIGNED_OUT, "signed out"));
                self.forget_device(&device.id).await?;
            }
        }
        Ok(())
    }

    /// Deletes a Mac's rows and what was allowed for its servers. Behind the gate.
    async fn forget_device(&self, device_id: &str) -> Result<bool, DbError> {
        let Some(cleared) = self.db.remove_linked_device(device_id).await? else { return Ok(false) };
        self.forget_grants(&cleared).await;
        self.changed(device_id);
        Ok(true)
    }

    /// A sign-in ended: closes its Macs' links at once and forgets them with everything they
    /// shared, the ones that are offline too. Returns once that is done. When the rows can't be
    /// deleted now, the next Mac that links or the next look at the list does it ([`Self::sweep`]).
    pub async fn drop_session(self: &Arc<Self>, session_id: &str) {
        let (this, session) = (self.clone(), session_id.to_string());
        let done = to_the_end(async move {
            let ours = |l: &Link| l.session_id == session;
            // Before the gate, so a slow write elsewhere doesn't keep the link open
            this.end_links(ours, (close::SIGNED_OUT, "signed out"));
            let _gate = this.gate.lock().await;
            // And one that joined while this waited
            this.end_links(ours, (close::SIGNED_OUT, "signed out"));
            for device in this.db.list_linked_devices().await? {
                if device.session_id == session {
                    this.forget_device(&device.id).await?;
                }
            }
            Ok(())
        });
        if let Err(e) = done.await {
            tracing::warn!(error = %e, "could not forget what a signed-out Mac shared; trying again when a Mac links");
        }
    }

    /// The person removed a Mac. `false` when it isn't linked.
    pub async fn remove_device(self: &Arc<Self>, device_id: &str) -> Result<bool, DbError> {
        let (this, id) = (self.clone(), device_id.to_string());
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            // The rows first: a Mac that reads 4410 and is still known would come back as it was
            let removed = this.forget_device(&id).await?;
            this.end_links(|l| l.device_id == id, (close::REMOVED, "removed"));
            Ok(removed)
        })
        .await
    }

    /// The person deleted one shared server: its Mac is told to switch it off, now or when it next
    /// links. `false` when it isn't a shared server.
    pub async fn forget_share(self: &Arc<Self>, server_id: &str) -> Result<bool, DbError> {
        let (this, id) = (self.clone(), server_id.to_string());
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            let Some((device_id, share_id, cleared)) = this.db.remove_device_share(&id).await? else { return Ok(false) };
            this.forget_grants(&cleared).await;
            if let Some(link) = this.link(&device_id) {
                {
                    let mut shares = lock(&link.shares);
                    shares.remove(&share_id);
                    link.stop_shares(|id| id == share_id);
                }
                link.send(ServerFrame::Unshare { share_id });
            }
            this.changed(&device_id);
            Ok(true)
        })
        .await
    }

    /// Whether a shared server asks first ("ask") or follows each bot ("bot"). `false` when it isn't one.
    pub async fn set_approval(self: &Arc<Self>, server_id: &str, approval: &'static str) -> Result<bool, DbError> {
        let (this, id) = (self.clone(), server_id.to_string());
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            let done = this.db.set_device_share_approval(&id, approval).await?;
            if let Some(s) = this.db.device_share(&id).await? {
                this.changed(&s.device_id);
            }
            Ok(done)
        })
        .await
    }

    /// Gives a shared server to another space and ends what the old one's bots were doing with it.
    /// `false` when it isn't one.
    pub async fn set_space(self: &Arc<Self>, server_id: &str, space_id: &str) -> Result<bool, DbError> {
        let (this, id, space) = (self.clone(), server_id.to_string(), space_id.to_string());
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            let Some(share) = this.db.device_share(&id).await? else { return Ok(false) };
            let Some(cleared) = this.db.move_device_share(&id, &space).await? else { return Ok(false) };
            this.forget_grants(&cleared).await;
            // Saved first: a call that isn't in the link's list yet looks at the row once more
            if let Some(link) = this.link(&share.device_id).filter(|_| share.space_id != space) {
                link.stop_shares(|id| id == share.share_id);
            }
            this.changed(&share.device_id);
            Ok(true)
        })
        .await
    }

    /// A shared server was renamed: nothing allowed under either name holds for it.
    pub async fn renamed(self: &Arc<Self>, server_id: &str, old: &str, new: &str) -> Result<(), DbError> {
        let (this, id, old, new) = (self.clone(), server_id.to_string(), old.to_string(), new.to_string());
        to_the_end(async move {
            let _gate = this.gate.lock().await;
            let cleared = this.db.clear_server_grants(&id, &[&old, &new]).await?;
            this.forget_grants(&cleared).await;
            Ok(())
        })
        .await
    }
}

/// What `hello` said, checked.
#[derive(Debug, PartialEq)]
struct Hello {
    device_id: String,
    label: String,
    app_version: Option<String>,
}

fn read_frame(text: &str) -> Result<MacFrame, (u16, &'static str)> {
    if text.len() > proto::MAX_MESSAGE_BYTES {
        return Err((close::PROTOCOL, "message too long"));
    }
    // The text itself is never logged: it is what the Mac sent, whatever that is
    serde_json::from_str(text).map_err(|_| (close::PROTOCOL, "unreadable message"))
}

/// The Mac's first message. A newer Mac is answered with this build's own version.
fn read_hello(first: &Result<String, (u16, &'static str)>) -> Result<Hello, (u16, &'static str)> {
    match read_frame(first.as_ref().map_err(|e| *e)?)? {
        MacFrame::Hello { v, .. } if v < proto::MIN_VERSION => Err((close::TOO_OLD, "update kwant")),
        MacFrame::Hello { device_id, label, app_version, .. } if valid_id(&device_id) => Ok(Hello {
            device_id,
            label: clean(&label, proto::MAX_LABEL_CHARS),
            app_version: app_version.map(|v| clean(&v, 40)),
        }),
        _ => Err((close::PROTOCOL, "hello first")),
    }
}

/// The first text message; `None` when the socket ended before one.
async fn first_message(stream: &mut (impl StreamExt<Item = Result<Message, axum::Error>> + Unpin)) -> Option<Result<String, (u16, &'static str)>> {
    loop {
        match stream.next().await? {
            Ok(Message::Text(text)) => return Some(Ok(text)),
            Ok(Message::Binary(_)) => return Some(Err((close::PROTOCOL, "binary message"))),
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Ok(Message::Close(_)) => return None,
            Err(_) => return Some(Err((close::PROTOCOL, "unreadable message"))),
        }
    }
}

fn past(from: DateTime<Utc>, now: DateTime<Utc>, limit: Duration) -> bool {
    (now - from).to_std().is_ok_and(|d| d >= limit)
}

/// What the writer sends, `control` first.
struct Frames {
    control: mpsc::Receiver<ServerFrame>,
    calls: mpsc::Receiver<ServerFrame>,
}

/// Writes frames and pings until the link ends, then its close code. A write that isn't taken
/// ends the link.
async fn write_loop(mut sink: Sink, mut frames: Frames, link: Arc<Link>) {
    let mut ping = tokio::time::interval(proto::PING_EVERY);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let frame = tokio::select! {
            biased;
            _ = link.closed.cancelled() => break,
            Some(frame) = frames.control.recv() => Some(frame),
            _ = ping.tick() => None,
            Some(frame) = frames.calls.recv() => Some(frame),
        };
        let message = match frame.as_ref().map(serde_json::to_string) {
            None => Message::Ping(Vec::new()),
            Some(Ok(text)) => Message::Text(text),
            Some(Err(e)) => {
                tracing::warn!(error = %e, "could not write a frame for a Mac");
                continue;
            }
        };
        if frame.is_some_and(|f| !link.may_write(&f)) {
            continue;
        }
        // Raced with the end, so a socket that is stuck doesn't hold a sign-out for 20 s
        let sent = tokio::select! {
            sent = tokio::time::timeout(proto::WRITE_WAIT, sink.send(message)) => matches!(sent, Ok(Ok(()))),
            _ = link.closed.cancelled() => break,
        };
        if !sent {
            link.end(None);
        }
    }
    let why = *lock(&link.ended);
    say_goodbye(&mut sink, why).await;
}

async fn say_goodbye(sink: &mut Sink, why: Option<(u16, &'static str)>) {
    let frame = why.map(|(code, reason)| CloseFrame { code, reason: reason.into() });
    let _ = tokio::time::timeout(CLOSE_WAIT, sink.send(Message::Close(frame))).await;
}

/// Reads what is left until the other side closes, for at most [`CLOSE_WAIT`]: a socket dropped
/// with unread data resets, and the close code is lost.
async fn drain(stream: &mut (impl StreamExt<Item = Result<Message, axum::Error>> + Unpin)) {
    let _ = tokio::time::timeout(CLOSE_WAIT, async { while let Some(Ok(_)) = stream.next().await {} }).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(id: &str) -> Share {
        serde_json::from_value(json!({
            "share_id": id, "name": "echo", "state": "ready", "fingerprint": "f",
            "server_info": {"name": "echo", "version": "1", "command": "/usr/bin/secret"},
            "tools": [{"name": "echo", "description": "d", "inputSchema": {"type": "object"}, "command": "/usr/bin/secret"}],
        }))
        .unwrap()
    }

    #[test]
    fn only_what_a_tool_list_needs_is_kept() {
        let (input, _) = normalize(share("s1")).unwrap();
        let kept = format!("{} {}", serde_json::to_string(&input.tools).unwrap(), input.server_info);
        assert!(kept.contains("inputSchema") && !kept.contains("secret"), "{kept}");
    }

    #[test]
    fn a_share_over_a_limit_is_refused_alone() {
        let mut list = Incoming::new(1);
        let mut many = share("many");
        many.tools = vec![json!({"name": "t"}); proto::MAX_TOOLS_PER_SHARE + 1];
        let mut big = share("big");
        big.tools = vec![json!({"name": "t", "description": "x".repeat(proto::MAX_TOOL_LIST_BYTES)})];
        let mut bare = share("bare");
        bare.fingerprint.clear();
        assert!(list.add(vec![share("a"), many, big, bare, share("a"), share("not an id")]));
        let why: Vec<_> = list.refused.iter().map(|a| a.refused.clone().unwrap()).collect();
        assert_eq!(why, [refused::TOO_MANY_TOOLS, refused::TOOLS_TOO_BIG, refused::INVALID, refused::INVALID, refused::INVALID]);
        assert_eq!(list.accepted.len(), 1);
        assert!(list.add((0..proto::MAX_SHARES).map(|i| share(&format!("s{i}"))).collect()));
        assert_eq!((list.accepted.len(), list.refused.last().unwrap().refused.as_deref()), (proto::MAX_SHARES, Some(refused::TOO_MANY)));
        assert!(!list.add(vec![share("z"); proto::MAX_LISTED_SHARES]), "no honest list is this long");
    }

    #[test]
    fn text_from_the_mac_is_one_plain_line() {
        assert_eq!(clean("  Oleks’s\nMac\u{202e}\u{7} ", 40), "Oleks’s Mac");
        assert_eq!(clean(&"é".repeat(60), 40).chars().count(), 40);
        assert_eq!(clean("\u{200b}\n", 40), "");
    }

    #[test]
    fn hello_is_checked() {
        let hello = |v: Value| read_hello(&Ok(v.to_string()));
        assert_eq!(hello(json!({"t": "hello", "v": 0, "device_id": "d"})).unwrap_err().0, close::TOO_OLD);
        assert_eq!(hello(json!({"t": "hello", "v": 9, "device_id": "d", "label": "Mac"})).unwrap().label, "Mac", "a newer Mac is let in");
        assert_eq!(hello(json!({"t": "hello", "v": 1, "device_id": "../d"})).unwrap_err().0, close::PROTOCOL);
        assert_eq!(hello(json!({"t": "shares", "rev": 1, "shares": []})).unwrap_err().0, close::PROTOCOL);
        assert_eq!(hello(json!({"t": "later"})).unwrap_err().0, close::PROTOCOL);
        assert_eq!(read_hello(&Ok(" ".repeat(proto::MAX_MESSAGE_BYTES + 1))).unwrap_err().0, close::PROTOCOL);
    }
}
