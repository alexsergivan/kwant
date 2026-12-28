//! mac-link: tool calls over a link.
//!
//! A call waits for a place ([`proto::MAX_CALLS_PER_LINK`], [`proto::MAX_CALLS_PER_SHARE`]), is
//! written once, and ends with the first of: its result, a link that ends, 45 s without a sign of
//! life, the ceiling, or its waiter going away (a turn that ended, Stop), which cancels it on the
//! Mac. It is never sent a second time and never kept for later: a step that runs after the bot
//! gave up on it is worse than one that failed.
//!
//! [`Link::running`] decides every race: whoever takes a call out of it has the last word, and the
//! writer only sends what is still in it.

use super::words::{CallFail, Why};
use super::{clean, lock, past, proto, DeviceLinks, Link};
use crate::db::device_links::{DeviceCall, DeviceShare};
use crate::db::{Database, DbError};
use crate::mcp::device::{DeviceCalls, ToCall};
use crate::mcp::McpTool;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use proto::{call_error, CallError, ServerFrame, ShareState};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};

/// A Mac that was here this recently is probably on its way back (another Wi-Fi, a lid opened).
const BLIP: Duration = Duration::from_secs(60);
/// How long a call waits for such a Mac.
const BLIP_WAIT: Duration = Duration::from_secs(5);
/// How often a waiting call looks at the clock.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// How a call ended, as the reader hands it to its waiter.
enum Ending {
    Result(Value),
    /// The JSON text of a result that came in parts.
    Text(Parts),
    Fail(Why),
}

/// One call on a link.
pub(super) struct Running {
    share_id: String,
    /// Higher is newer.
    order: u64,
    /// The writer took it: from here on the Mac may have it.
    sent: bool,
    /// The last sign of life, once it is sent.
    heard: DateTime<Utc>,
    timeout_secs: u64,
    parts: Option<Parts>,
    done: oneshot::Sender<(Ending, usize)>,
}

/// What has come in of a result sent in parts.
struct Parts {
    text: String,
    next: u32,
    held: Held,
}

/// Bytes counted against the limits for unfinished results, until they are dropped or read.
struct Held {
    bytes: usize,
    link: Arc<AtomicUsize>,
    server: Arc<AtomicUsize>,
}

impl Held {
    fn add(&mut self, bytes: usize) {
        self.bytes += bytes;
        self.link.fetch_add(bytes, Ordering::SeqCst);
        self.server.fetch_add(bytes, Ordering::SeqCst);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.link.fetch_sub(self.bytes, Ordering::SeqCst);
        self.server.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

impl Link {
    /// Whether the writer may send this frame. A call that ended while it waited in the queue is
    /// left out; one that is still wanted counts as sent from now on.
    pub(super) fn may_write(&self, frame: &ServerFrame) -> bool {
        let ServerFrame::Call { id, .. } = frame else { return true };
        match lock(&self.running).get_mut(id) {
            Some(call) => {
                call.sent = true;
                call.heard = crate::clock::now();
                true
            }
            None => false,
        }
    }

    /// The Mac is still at it.
    pub(super) fn working(&self, id: &str) {
        if let Some(call) = lock(&self.running).get_mut(id) {
            call.heard = crate::clock::now();
        }
    }

    /// Ends a call with what the Mac said. A call nobody waits for any more changes nothing.
    pub(super) fn answered(&self, id: &str, result: Option<Value>, error: Option<CallError>, bytes: usize) {
        let Some(call) = lock(&self.running).remove(id) else { return };
        let ending = match (result, error) {
            (_, Some(e)) => Ending::Fail(why(&e, call.timeout_secs)),
            (Some(result), None) => Ending::Result(result),
            (None, None) => Ending::Fail(Why::Failed(String::new())),
        };
        let _ = call.done.send((ending, bytes));
    }

    /// Takes one piece of a big result.
    pub(super) fn part(&self, id: &str, seq: u32, last: bool, data: &str, server: &Arc<AtomicUsize>) {
        let mut running = lock(&self.running);
        let Some(call) = running.get_mut(id) else { return };
        call.heard = crate::clock::now();
        let so_far = call.parts.as_ref().map_or((0, 0), |p| (p.next, p.text.len()));
        if seq != so_far.0 {
            return self.stop_in(&mut running, id, Why::Failed(String::new()));
        }
        if so_far.1 + data.len() > proto::MAX_RESULT_BYTES {
            return self.stop_in(&mut running, id, Why::ResultTooLarge);
        }
        // Too much at once: the newest big result gives way, so the older ones can finish
        let over = |held: &AtomicUsize, max: usize| held.load(Ordering::SeqCst) + data.len() > max;
        while over(&self.part_bytes, proto::MAX_PARTS_PER_LINK_BYTES) || over(server, proto::MAX_PARTS_BYTES) {
            let newest = running.iter().filter(|(i, c)| c.parts.is_some() || *i == id).max_by_key(|(_, c)| c.order).map(|(i, _)| i.clone());
            let newest = newest.unwrap_or_else(|| id.to_string());
            self.stop_in(&mut running, &newest, Why::ResultTooLarge);
            if newest == id {
                return;
            }
        }
        let Some(call) = running.get_mut(id) else { return };
        let parts = call.parts.get_or_insert_with(|| Parts {
            text: String::new(),
            next: 0,
            held: Held { bytes: 0, link: self.part_bytes.clone(), server: server.clone() },
        });
        parts.held.add(data.len());
        parts.text.push_str(data);
        parts.next += 1;
        if last {
            if let Some(call) = running.remove(id) {
                if let Some(parts) = call.parts {
                    let bytes = parts.text.len();
                    let _ = call.done.send((Ending::Text(parts), bytes));
                }
            }
        }
    }

    /// Ends a call from this side and tells the Mac when it has it.
    fn stop_in(&self, running: &mut std::collections::HashMap<String, Running>, id: &str, why: Why) {
        let Some(call) = running.remove(id) else { return };
        if call.sent {
            self.send(ServerFrame::Cancel { id: id.to_string(), reason: why.as_str().into() });
        }
        let _ = call.done.send((Ending::Fail(why), 0));
    }

    /// Ends the calls of every share `gone` picks: it was switched off or removed while they ran.
    pub(super) fn stop_shares(&self, gone: impl Fn(&str) -> bool) {
        let mut running = lock(&self.running);
        let ids: Vec<(String, bool)> = running.iter().filter(|(_, c)| gone(&c.share_id)).map(|(id, c)| (id.clone(), c.sent)).collect();
        for (id, sent) in ids {
            self.stop_in(&mut running, &id, if sent { Why::Stopped } else { Why::Off });
        }
    }

    /// The places for calls of one shared server.
    fn share_slots(&self, share_id: &str) -> Arc<Semaphore> {
        let mut slots = lock(&self.share_slots);
        slots.entry(share_id.to_string()).or_insert_with(|| Arc::new(Semaphore::new(proto::MAX_CALLS_PER_SHARE))).clone()
    }
}

fn why(e: &CallError, timeout_secs: u64) -> Why {
    match e.code.as_str() {
        call_error::NOT_SHARED => Why::Off,
        call_error::NOT_RUNNING => Why::NotRunning,
        call_error::TIMEOUT => Why::TooSlow(timeout_secs),
        call_error::BUSY => Why::Busy,
        call_error::TOO_LARGE => Why::ResultTooLarge,
        call_error::CANCELLED => Why::Stopped,
        _ => Why::Failed(clean(&e.message, proto::MAX_PROBLEM_CHARS)),
    }
}

/// One call that is registered on its link. Dropping it, however the wait ends, takes it out, and
/// cancels it on the Mac when the Mac has it and hasn't answered.
struct Entry {
    link: Arc<Link>,
    id: String,
    _slots: (OwnedSemaphorePermit, OwnedSemaphorePermit),
}

impl Entry {
    /// Takes the call out; whether the Mac had it. `None` when its ending is on the way already.
    fn take(&self) -> Option<bool> {
        lock(&self.link.running).remove(&self.id).map(|c| c.sent)
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if self.take() == Some(true) {
            self.link.send(ServerFrame::Cancel { id: self.id.clone(), reason: "stopped".into() });
        }
    }
}

/// The log's row for one call, written when it ends in any way. Names and numbers only: never the
/// arguments, the result or an error's words.
struct Logged {
    db: Database,
    row: DeviceCall,
    started: Instant,
}

impl Logged {
    fn end(&mut self, outcome: &str, bytes: Option<usize>) {
        self.row.outcome = outcome.into();
        self.row.bytes = bytes.map(|b| b as i64);
    }
}

impl Drop for Logged {
    fn drop(&mut self) {
        let mut row = self.row.clone();
        let ms = self.started.elapsed().as_millis() as i64;
        row.ms = Some(ms);
        tracing::info!(call = %row.id, device = %row.device_id, server = %row.server_name, tool = %row.tool, outcome = %row.outcome, ms, "a call to a Mac's shared server ended");
        let db = self.db.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Err(e) = db.log_device_call(&row).await {
                    tracing::warn!(error = %e, "could not log a call to a Mac's shared server");
                }
            });
        }
    }
}

fn not_read(e: DbError, name: &str) -> CallFail {
    tracing::warn!(error = %e, "could not read a server shared from a Mac");
    CallFail::new(Why::Failed("kwant couldn't look it up".into()), name, "")
}

impl DeviceLinks {
    /// Whether the Mac was linked within the last minute and isn't now.
    fn just_left(&self, device_id: &str) -> bool {
        lock(&self.left).get(device_id).is_some_and(|at| at.elapsed() < BLIP)
    }

    /// The share and the link the bot `kwant_id` can reach its server over now, else why not.
    async fn reach(&self, server_id: &str, name: &str, kwant_id: &str) -> Result<(DeviceShare, Arc<Link>), CallFail> {
        let until = tokio::time::Instant::now() + BLIP_WAIT;
        let mut moved = self.moved.subscribe();
        loop {
            moved.borrow_and_update();
            let share = match self.db.device_share(server_id).await {
                Ok(Some(share)) => share,
                Ok(None) => return Err(CallFail::new(Why::Off, name, "")),
                Err(e) => return Err(not_read(e, name)),
            };
            // Its space may have changed since the turn began
            if !self.db.share_is_for(&share, kwant_id).await.map_err(|e| not_read(e, name))? {
                return Err(CallFail::new(Why::Off, name, &share.label));
            }
            let fail = |why| Err(CallFail::new(why, &share.name, &share.label));
            if !share.shared {
                return fail(Why::Off);
            }
            let link = self.link(&share.device_id);
            let state = link.as_ref().and_then(|l| lock(&l.shares).get(&share.share_id).map(|s| s.state));
            // Worth a short wait: a Mac on its way back, or one that hasn't said yet what it shares
            let (why, soon) = match (link, state) {
                (Some(link), Some(ShareState::Ready)) => return Ok((share, link)),
                (Some(link), None) if !link.listed.load(Ordering::SeqCst) => (Why::Offline, true),
                (Some(_), Some(ShareState::Starting)) => (Why::NotRunning, self.just_left(&share.device_id)),
                (Some(_), Some(_)) => (Why::NotRunning, false),
                (Some(_), None) => (Why::Off, false),
                (None, _) => (Why::Offline, self.just_left(&share.device_id)),
            };
            if !soon || !matches!(tokio::time::timeout_at(until, moved.changed()).await, Ok(Ok(()))) {
                return fail(why);
            }
        }
    }

    /// Sends the call and waits for its end.
    async fn run(&self, call: &ToCall<'_>, id: &str, log: &mut Logged) -> Result<Value, CallFail> {
        let (share, link) = self.reach(call.server_id, call.server_name, &call.caller.kwant_id).await?;
        log.row.device_id = share.device_id.clone();
        let fail = |why| CallFail::new(why, &share.name, &share.label);
        // Allowed for another program, or another share, than the one that is there now
        if call.mark.is_some_and(|allowed| allowed != share.mark()) {
            return Err(fail(Why::Busy));
        }
        if serde_json::to_string(call.arguments).map_or(true, |a| a.len() > proto::MAX_ARGUMENTS_BYTES) {
            return Err(fail(Why::InputTooLarge));
        }

        // The share's place first: waiting for one there mustn't hold up the Mac's other servers
        let (of_share, of_link) = (link.share_slots(&share.share_id), link.slots.clone());
        let places = async { Ok::<_, tokio::sync::AcquireError>((of_share.acquire_owned().await?, of_link.acquire_owned().await?)) };
        let places = tokio::select! {
            got = tokio::time::timeout(proto::CALL_SLOT_WAIT, places) => match got {
                Ok(Ok(places)) => places,
                _ => return Err(fail(Why::Busy)),
            },
            _ = link.closed.cancelled() => return Err(fail(Why::Offline)),
        };

        let timeout_secs = call.timeout.as_secs().max(1);
        let (done, mut ended) = oneshot::channel();
        let entry = {
            // Under the list's lock: a share that is taken back either stops this call or isn't there
            let shares = lock(&link.shares);
            match shares.get(&share.share_id).map(|s| s.state) {
                Some(ShareState::Ready) => {}
                Some(_) => return Err(fail(Why::NotRunning)),
                None => return Err(fail(Why::Off)),
            }
            let running = Running {
                share_id: share.share_id.clone(),
                order: self.calls_made.fetch_add(1, Ordering::SeqCst),
                sent: false,
                heard: crate::clock::now(),
                timeout_secs,
                parts: None,
                done,
            };
            lock(&link.running).insert(id.to_string(), running);
            Entry { link: link.clone(), id: id.to_string(), _slots: places }
        };
        // What changed while this waited is in the rows by now. A move or a switch-off from here on
        // finds the call in the list above and stops it
        match self.db.device_share(call.server_id).await {
            Ok(Some(now)) if !now.shared || now.space_id != share.space_id => return Err(CallFail::new(Why::Off, call.server_name, &share.label)),
            Ok(Some(now)) if now.mark() != share.mark() => return Err(fail(Why::Busy)),
            Ok(Some(_)) => {}
            Ok(None) => return Err(fail(Why::Off)),
            Err(e) => return Err(not_read(e, &share.name)),
        }
        let frame = ServerFrame::Call {
            id: id.to_string(),
            share_id: share.share_id.clone(),
            tool: call.tool.to_string(),
            arguments: call.arguments.clone(),
            timeout_secs: timeout_secs as i64,
            bot: call.caller.bot.clone(),
            avatar: call.caller.avatar.clone(),
        };
        if link.calls.try_send(frame).is_err() {
            return Err(fail(Why::Offline));
        }

        let lost = |sent: Option<bool>| fail(if sent == Some(false) { Why::Offline } else { Why::Lost });
        let ceiling = tokio::time::Instant::now() + Duration::from_secs(crate::mcp::MAX_TIMEOUT_SECS as u64);
        let mut look = tokio::time::interval(LOOK_EVERY);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let (ending, bytes) = loop {
            tokio::select! {
                biased;
                ending = &mut ended => match ending {
                    Ok(ending) => break ending,
                    Err(_) => return Err(fail(Why::Lost)),
                },
                _ = link.closed.cancelled() => return Err(lost(entry.take())),
                _ = tokio::time::sleep_until(ceiling) => return Err(fail(Why::TooSlow(crate::mcp::MAX_TIMEOUT_SECS as u64))),
                _ = look.tick() => {
                    let silent = lock(&link.running).get(id).is_some_and(|c| c.sent && past(c.heard, crate::clock::now(), proto::SILENT_AFTER));
                    if silent {
                        return Err(fail(Why::Lost));
                    }
                }
            }
        };
        let result = match ending {
            Ending::Fail(why) => return Err(fail(why)),
            Ending::Result(result) => result,
            Ending::Text(parts) => {
                // Up to 32 MB: not on the thread the other calls run on
                let read = tokio::task::spawn_blocking(move || serde_json::from_str::<Value>(&parts.text));
                read.await.ok().and_then(Result::ok).unwrap_or(Value::Null)
            }
        };
        if !result.is_object() {
            return Err(fail(Why::Failed(String::new())));
        }
        log.end(if result["isError"] == true { "error" } else { "ok" }, Some(bytes));
        Ok(result)
    }
}

#[async_trait]
impl DeviceCalls for DeviceLinks {
    async fn saved(&self, server_id: &str) -> Result<Option<(Value, Vec<McpTool>)>, String> {
        self.db.device_share_tools(server_id).await.map_err(|e| e.to_string())
    }

    async fn ready(&self, server_id: &str, server_name: &str, kwant_id: &str) -> Result<String, CallFail> {
        self.reach(server_id, server_name, kwant_id).await.map(|(share, _)| share.mark())
    }

    async fn call(&self, call: ToCall<'_>) -> Result<Value, CallFail> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let filled = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
        let row = DeviceCall {
            id: id.clone(),
            at: Utc::now().to_rfc3339(),
            device_id: String::new(),
            server_name: call.server_name.to_string(),
            tool: call.tool.to_string(),
            kwant_id: filled(&call.caller.kwant_id),
            turn_id: filled(&call.caller.turn_id),
            // What stands when the wait is dropped
            outcome: "stopped".into(),
            ms: None,
            bytes: None,
        };
        let mut log = Logged { db: self.db.clone(), row, started: Instant::now() };
        let done = self.run(&call, &id, &mut log).await;
        if let Err(fail) = &done {
            log.end(fail.why.as_str(), None);
        }
        done
    }
}
