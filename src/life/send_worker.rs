//! kwant Life's send worker (onboarding spec §5.7.6, slice G1m part 2): the only caller of
//! [`send::run_approved`]. A tokio task started next to the sources tick; the boot sweep runs
//! before its first tick, so a row held before a restart is never claimed.
//!
//! Every second it expires stale holds (`send_at` more than 60 s ago), claims each due `held`
//! row in the same `BEGIN IMMEDIATE` as its Moment check, makes **one** call with a 15 s
//! timeout and no retry, and writes the end, its receipt and the step in one transaction; then,
//! after that `COMMIT`, `finish_if_settled`. Every 10 minutes it expires drafts past their 24 h
//! and ends the cards that only waited for "Try again" and are over.
//!
//! Logs are only `life send <kind> ok|refused|failed|unknown|cancelled` (§5.7.8): no address,
//! subject, body, id, hash or Composio body.

use crate::db::life_sends::{
    self, BootSwept, Claim, LifeSendRow, SendEnd, SendReceipt, LINE_RECONNECT, LINE_REFUSED, LINE_REJECTED, LINE_SCOPE,
};
use crate::db::spaces::SpaceId;
use crate::drivers::events::RuntimeEvent;
use crate::life::composio::{self as lc, Life, SendFail};
use crate::life::moments::Event;
use crate::life::send::{self, Payload, SendError};
use crate::life::{runner, sources, today};
use crate::server::AppState;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::time::Duration;

/// The worker's beat.
pub const TICK: Duration = Duration::from_secs(1);
/// The one call's bound: past it the send is `unknown`, never retried.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(15);
/// How often drafts past their 24 h are expired.
pub const DRAFT_SWEEP_EVERY: Duration = Duration::from_secs(600);

/// A send that wrote nothing: the store was unreachable before the call.
const LINE_NOT_SENT: &str = "Not sent. Check the card and try again.";

/// The only log line (§5.7.8).
fn log(kind: &str, end: &str) {
    let kind = send::SendKind::parse(kind).map(send::SendKind::as_str).unwrap_or("send");
    tracing::info!("life send {kind} {end}");
}

/// What a receipt says, in the person's time zone; it never holds an address or subject.
pub fn receipt_for(row: &LifeSendRow, end: &SendEnd, tz: &str, now: DateTime<Utc>) -> SendReceipt {
    let calendar = row.kind == "calendar.invite";
    let at = today::hm(tz, now);
    let guests = serde_json::from_str::<Payload>(&row.payload).ok().and_then(|p| p.event).map(|e| e.guests.len()).unwrap_or(0);
    let summary = match (end, calendar) {
        (SendEnd::Sent { .. }, false) => format!("Sent from your Gmail · {at}"),
        (SendEnd::Sent { .. }, true) if guests == 1 => "Added to your Google Calendar · invites sent to 1 guest".to_string(),
        (SendEnd::Sent { .. }, true) if guests > 1 => format!("Added to your Google Calendar · invites sent to {guests} guests"),
        (SendEnd::Sent { .. }, true) => format!("Added to your Google Calendar · {at}"),
        (SendEnd::Failed(_), false) => format!("Not sent from your Gmail · {at}"),
        (SendEnd::Failed(_), true) => format!("Not added to your Google Calendar · {at}"),
        (SendEnd::Unknown, false) => format!("Maybe sent from your Gmail · {at}: check your Sent folder"),
        (SendEnd::Unknown, true) => format!("Maybe added to your Google Calendar · {at}: check your calendar"),
    };
    SendReceipt { action: if calendar { "calendar.invite" } else { "email.send" }, summary }
}

/// The provider's message or event id from a 2xx answer, when it is a plain string.
fn provider_id(data: &Value) -> Option<String> {
    ["/id", "/response_data/id", "/data/id"]
        .iter()
        .find_map(|p| data.pointer(p).and_then(Value::as_str))
        .filter(|s| !s.is_empty() && s.len() <= 200)
        .map(str::to_string)
}

/// The end of a call, and its log word.
fn end_of(out: Result<Result<Value, SendError>, tokio::time::error::Elapsed>) -> (SendEnd, &'static str) {
    match out {
        Err(_elapsed) => (SendEnd::Unknown, "unknown"),
        Ok(Ok(data)) => (SendEnd::Sent { provider_id: provider_id(&data) }, "ok"),
        Ok(Err(e)) => match e {
            SendError::NotApproved => (SendEnd::Failed(life_sends::LINE_CHANGED), "failed"),
            SendError::Reconnect | SendError::Send(SendFail::Reconnect) => (SendEnd::Failed(LINE_RECONNECT), "failed"),
            SendError::Send(SendFail::Refused) => (SendEnd::Failed(LINE_REFUSED), "refused"),
            SendError::Send(SendFail::Scope) => (SendEnd::Failed(LINE_SCOPE), "failed"),
            SendError::Send(SendFail::Rejected) => (SendEnd::Failed(LINE_REJECTED), "failed"),
            SendError::Send(SendFail::Unknown) => (SendEnd::Unknown, "unknown"),
            SendError::Db(_) => (SendEnd::Failed(LINE_NOT_SENT), "failed"),
        },
    }
}

/// After a `COMMIT` that moved a send step on (S9): the Moment's `AfterYesFinished` when
/// nothing is left to wait for, and Today refetches.
async fn settle(state: &AppState, space: &str, moment_id: &str) {
    let sp = SpaceId::new(space);
    if let Err(e) = runner::finish_if_settled(&state.db, &sp, moment_id).await {
        tracing::warn!("kwant Life: a send's card couldn't settle: {e}");
    }
    changed(state, &sp, moment_id).await;
}

async fn changed(state: &AppState, space: &SpaceId, moment_id: &str) {
    let now = state.db.life_moment(space, moment_id).await.ok().flatten().map(|m| m.state);
    let _ = state.event_sender.send(RuntimeEvent::Life {
        space_id: space.as_str().to_string(),
        on: None,
        moment_id: Some(moment_id.to_string()),
        state: now,
    });
}

/// One send, from its claim to its end. Nothing is retried.
async fn send_one(state: &AppState, row: &LifeSendRow, tz: &str, now: DateTime<Utc>, limit: Duration) {
    let started = tokio::time::Instant::now();
    let row = match state.db.life_send_claim(&row.space_id, &row.id, now).await {
        Ok(Claim::Go(row)) => *row,
        Ok(Claim::Cancelled { moment_id, .. }) => {
            log(&row.kind, "cancelled");
            settle(state, &row.space_id, &moment_id).await;
            return;
        }
        Ok(Claim::Lost) => return,
        Err(e) => {
            tracing::warn!("kwant Life: a send couldn't be claimed: {e}");
            return;
        }
    };
    let key = lc::key(state).await;
    let out = match (key.secret(), lc::install_id(&state.db).await) {
        (Some(secret), Ok(install)) => {
            let user = lc::life_user(&install, &row.space_id);
            let life = Life {
                api: state.composio_api.as_ref(),
                db: &state.db,
                key: secret,
                user: &user,
                space: &row.space_id,
                reads_cap: lc::reads_cap(&state.config),
                now,
            };
            tokio::time::timeout(limit, send::run_approved(&life, &row.id)).await
        }
        // No key: nothing can go out, and nothing did
        _ => Ok(Err(SendError::Reconnect)),
    };
    let (end, word) = end_of(out);
    let ended = now + chrono::Duration::from_std(started.elapsed()).unwrap_or_default();
    let receipt = receipt_for(&row, &end, tz, ended);
    match state.db.life_send_finish(&row, &end, &receipt, ended).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            // The row stays `sending`; the boot sweep ends it `unknown` with its receipt
            tracing::warn!("kwant Life: a send's end couldn't be written: {e}");
            return;
        }
    }
    log(&row.kind, word);
    if end == SendEnd::Failed(LINE_SCOPE) {
        if let Some(source) = row.source_id.as_deref() {
            if let Err(e) = state.db.life_source_cannot_write(&row.space_id, source).await {
                tracing::warn!("kwant Life: the calendar's write flag couldn't be saved: {e}");
            }
        }
    }
    settle(state, &row.space_id, &row.moment_id).await;
}

/// One beat at `now`: stale holds expire, then each due row is claimed and sent, one call
/// each, the call bounded by `limit` (15 s in the loop; tests pass less).
pub async fn tick(state: &AppState, now: DateTime<Utc>, limit: Duration) {
    match state.db.life_send_expire_stale(now).await {
        Ok(stale) => {
            for (space, moment, kind) in stale {
                log(&kind, "cancelled");
                settle(state, &space, &moment).await;
            }
        }
        Err(e) => tracing::warn!("kwant Life: stale sends couldn't be expired: {e}"),
    }
    let due = match state.db.life_sends_due(now).await {
        Ok(due) => due,
        Err(e) => {
            tracing::warn!("kwant Life: due sends couldn't be read: {e}");
            return;
        }
    };
    if due.is_empty() {
        return;
    }
    let tz = sources::person_tz(state).await;
    for row in due {
        send_one(state, &row, &tz, now, limit).await;
    }
}

/// The 10-minute draft sweep: drafts past `expires_at` go `expired`; a card with its yes gets
/// the step `failed` and settles. Then a card that is open only for a send that didn't go out
/// ends (`gone`) once its Moment is over, so it never stays open for good (rev 7).
pub async fn sweep_drafts(state: &AppState, now: DateTime<Utc>) {
    match state.db.life_send_expire_drafts(now).await {
        Ok(ended) => {
            for (space, moment) in ended {
                settle(state, &space, &moment).await;
            }
        }
        Err(e) => tracing::warn!("kwant Life: expired drafts couldn't be swept: {e}"),
    }
    let open = match state.db.life_send_open_for_retry().await {
        Ok(open) => open,
        Err(e) => {
            tracing::warn!("kwant Life: cards with a send that didn't go out couldn't be read: {e}");
            return;
        }
    };
    for m in open.iter().filter(|m| today::over(m, now)) {
        let space = SpaceId::new(m.space_id.clone());
        match state.db.life_apply(&space, &m.id, Event::Ended).await {
            Ok(Ok(_)) => changed(state, &space, &m.id).await,
            // It ended another way meanwhile
            Ok(Err(_)) => {}
            Err(e) => tracing::warn!("kwant Life: a card that is over couldn't end: {e}"),
        }
    }
}

/// The restart rule (§5.7.6): `held` → `expired` and `sending` → `unknown` (with its
/// receipt), each step `failed`; then every `doing` send step with no live row is moved on from
/// its newest row (S4, Q18), and each Moment settles. A restart never sends on its own.
pub async fn boot_sweep(state: &AppState, now: DateTime<Utc>) {
    let tz = sources::person_tz(state).await;
    let receipt = |row: &LifeSendRow| receipt_for(row, &SendEnd::Unknown, &tz, now);
    let BootSwept { ended, doing } = match state.db.life_send_boot_sweep(&receipt, now).await {
        Ok(swept) => swept,
        Err(e) => {
            tracing::warn!("kwant Life: the send boot sweep failed: {e}");
            return;
        }
    };
    for (space, moment, kind, to) in ended {
        log(&kind, if to == "unknown" { "unknown" } else { "cancelled" });
        settle(state, &space, &moment).await;
    }
    for (space, moment, step) in doing {
        let sp = SpaceId::new(space);
        if let Err(e) = runner::settle_send_step(&state.db, &sp, &moment, &step, now).await {
            tracing::warn!("kwant Life: a send step couldn't settle at boot: {e}");
        }
        changed(state, &sp, &moment).await;
    }
}

/// Awaits the boot sweep, then starts the loop: no tick can run before the sweep ends.
pub async fn start(state: AppState, shutdown: tokio_util::sync::CancellationToken) -> tokio::task::JoinHandle<()> {
    boot_sweep(&state, crate::clock::now()).await;
    tokio::spawn(async move {
        let mut last_drafts: Option<tokio::time::Instant> = None;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(TICK) => {}
            }
            tick(&state, crate::clock::now(), SEND_TIMEOUT).await;
            if last_drafts.is_none_or(|at| at.elapsed() >= DRAFT_SWEEP_EVERY) {
                sweep_drafts(&state, crate::clock::now()).await;
                last_drafts = Some(tokio::time::Instant::now());
            }
        }
    })
}

/// Started next to the sources tick from `spawn_background`.
pub fn spawn(state: AppState, shutdown: tokio_util::sync::CancellationToken) {
    tokio::spawn(async move {
        let _loop = start(state, shutdown).await;
    });
}
