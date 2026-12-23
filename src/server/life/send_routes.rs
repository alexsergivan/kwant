//! kwant Life's send door over HTTP (onboarding spec §5.7.5, slice G1m). Every path is the
//! person's alone: `/api/life/…` is `person_only` by path, and each handler refuses a bot's or an
//! MCP turn token again. 404 `life_off` while the space has Life off.
//!
//! - `GET   /api/life/sends/:id` → the draft as the card shows it; `remember_for` is the name of
//!   the person the Moment is about, absent when there is none
//! - `PATCH /api/life/sends/:id` `{to?, cc?, subject?, body?, event?, remember?}`, only in `draft`
//!   → the new draft (new `hash`, new `expires_at`); an edit always needs a new tap. `remember`
//!   also keeps the one address the person typed as that person's email, or is 422 `remember`
//!   with nothing written
//! - `POST  /api/life/sends/:id/approve` `{hash}` + header `X-Life-Version` → `{state:"held", send_at}`
//! - `POST  /api/life/sends/:id/undo` → `{state:"cancelled", draft_id}` while held, 409 `too_late` after;
//!   `draft_id` is null when the card has nothing to send any more, so no new draft was made
//! - `POST  /api/life/sends/:id/again` → `{draft_id, state}`
//! - `GET   /api/life/sends/:id/mailto` → `{href}`, the stored email as a `mailto:` link
//! - `GET   /api/life/sends/:id/event.ics` → the stored invite as an .ics with no ATTENDEE line
//!   (no route connected, or Calendar answered 403 for scope)
//!
//! Nothing here sends: approve only holds, and the worker sends the stored payload.

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::super::life_runner_routes::{deps, error, gate, internal};
use super::super::spaces::Scope;
use super::super::AppState;
use super::today_routes::{changed, zone};
use crate::db::life_sends::{Again, Approve, LifeSendRow, Patched, UndoSend};
use crate::db::spaces::SpaceId;
use crate::life::moments::State as Moment;
use crate::life::people;
use crate::life::runner;
use crate::life::send::{self, EventPart, Payload};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

const REFUSAL: &str = "only the person reads, edits and sends what kwant Life drafted";
/// The Moment version the card showed, sent with the Send tap.
pub const VERSION_HEADER: &str = "x-life-version";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/sends/:id", get(read).patch(edit))
        .route("/api/life/sends/:id/approve", post(approve))
        .route("/api/life/sends/:id/undo", post(undo))
        .route("/api/life/sends/:id/again", post(again))
        .route("/api/life/sends/:id/mailto", get(mailto))
        .route("/api/life/sends/:id/event.ics", get(event_ics))
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "not_found", "There's no such draft here.")
}

fn conflict(code: &str, message: &str) -> Response {
    error(StatusCode::CONFLICT, code, message)
}

/// Refuses a bot, Life off or an id that isn't kwant's.
async fn guard(state: &AppState, headers: &HeaderMap, space: &SpaceId, id: &str) -> Option<Response> {
    if let Err(r) = super::super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await {
        return Some(r);
    }
    gate(state, space, id).await
}

async fn row_of(state: &AppState, space: &SpaceId, id: &str) -> Result<LifeSendRow, Response> {
    state.db.life_send(space.as_str(), id).await.map_err(internal)?.ok_or_else(not_found)
}

/// The draft as the card shows it. Addresses are shown in full, never as a name alone.
async fn answer(state: &AppState, row: &LifeSendRow) -> Response {
    let Ok(p) = serde_json::from_str::<Payload>(&row.payload) else { return internal("a stored send payload didn't parse") };
    let check_sent_first = match state.db.life_send_check_sent_first(row).await {
        Ok(b) => b,
        Err(e) => return internal(e),
    };
    let person = match state.db.life_person_of_moment(&row.space_id, &row.moment_id).await {
        Ok(p) => p,
        Err(e) => return internal(e),
    };
    let route = match (row.source_id.as_ref(), send::SendKind::parse(&row.kind)) {
        (Some(_), Some(send::SendKind::CalendarInvite)) => "calendar",
        (Some(_), Some(_)) => "gmail",
        _ => "none",
    };
    let recipients: Value = serde_json::from_str(&row.recipients).unwrap_or_else(|_| json!([]));
    let mut out = send::view(&p);
    let extra = json!({
        "id": row.id,
        "kind": row.kind,
        "state": row.state,
        "hash": row.hash,
        "recipients": recipients,
        "dropped": row.dropped,
        "route": route,
        "expires_at": row.expires_at,
        "send_at": row.send_at,
        "result": row.result,
        "check_sent_first": check_sent_first,
    });
    if let (Some(o), Some(e)) = (out.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
        if let Some(p) = person {
            o.insert("remember_for".into(), json!(p.name));
        }
    }
    Json(out).into_response()
}

async fn read(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = guard(&state, &headers, &space, &id).await {
        return r;
    }
    match row_of(&state, &space, &id).await {
        Ok(row) => answer(&state, &row).await,
        Err(r) => r,
    }
}

/// The person's edit. `remember` keeps the new address for the person the Moment is about.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditBody {
    to: Option<Vec<String>>,
    cc: Option<Vec<String>>,
    subject: Option<String>,
    body: Option<String>,
    event: Option<EventPart>,
    #[serde(default)]
    remember: bool,
}

#[derive(Debug, Clone, serde::Serialize, Deserialize)]
struct Recipient {
    addr: String,
    origin: String,
    new_to_you: bool,
}

/// The one address `remember` may keep: the draft's only `to`, which the person typed.
fn typed_address(p: &Payload, recipients: &[Recipient]) -> Option<String> {
    let [to] = p.to.as_slice() else { return None };
    let typed = recipients.iter().any(|r| &r.addr == to && r.origin == "typed");
    people::check_email(to).ok().filter(|_| typed)
}

fn cannot_remember() -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "remember", "kwant can keep one address you typed, for the person this card is about.")
}

async fn edit(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<EditBody>) -> Response {
    if let Some(r) = guard(&state, &headers, &space, &id).await {
        return r;
    }
    let row = match row_of(&state, &space, &id).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    if row.state != "draft" {
        return conflict("already", "This draft can't be changed any more.");
    }
    let Ok(mut p) = serde_json::from_str::<Payload>(&row.payload) else { return internal("a stored send payload didn't parse") };
    if let Some(to) = body.to {
        p.to = to;
    }
    if let Some(cc) = body.cc {
        p.cc = cc;
    }
    if let Some(subject) = body.subject {
        p.subject = subject;
    }
    if let Some(text) = body.body {
        p.body = text;
    }
    if let Some(event) = body.event {
        p.event = Some(event);
    }
    let payload = match send::canonical(&p) {
        Ok(c) => c,
        Err(bad) => return error(StatusCode::UNPROCESSABLE_ENTITY, bad.code(), bad.message()),
    };
    let Ok(p) = serde_json::from_str::<Payload>(&payload) else { return internal("a canonical send payload didn't parse") };
    // Kept addresses keep where they came from; an address the person typed is theirs
    let before: Vec<Recipient> = serde_json::from_str(&row.recipients).unwrap_or_default();
    let guests = p.event.as_ref().map(|e| e.guests.clone()).unwrap_or_default();
    let mut recipients: Vec<Recipient> = Vec::new();
    for addr in p.to.iter().chain(&p.cc).chain(&guests) {
        if recipients.iter().any(|r| &r.addr == addr) {
            continue;
        }
        if let Some(kept) = before.iter().find(|r| &r.addr == addr) {
            recipients.push(kept.clone());
            continue;
        }
        let known = match state.db.life_addr_known(space.as_str(), addr).await {
            Ok(k) => k,
            Err(e) => return internal(e),
        };
        recipients.push(Recipient { addr: addr.clone(), origin: "typed".into(), new_to_you: !known });
    }
    let remember = if body.remember {
        let Some(address) = typed_address(&p, &recipients) else { return cannot_remember() };
        Some(address)
    } else {
        None
    };
    let recipients = serde_json::to_string(&recipients).unwrap_or_else(|_| "[]".into());
    match state.db.life_send_patch(space.as_str(), &id, &payload, &recipients, remember.as_deref(), crate::clock::now()).await {
        Ok(Patched::Draft(row)) => answer(&state, &row).await,
        Ok(Patched::NotDraft) => conflict("already", "This draft can't be changed any more."),
        Ok(Patched::NoPerson) => cannot_remember(),
        Err(e) => internal(e),
    }
}

/// The Send tap carries the hash of the draft the card showed, and nothing else: what goes
/// out is the stored draft.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveBody {
    hash: String,
}

async fn approve(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<ApproveBody>) -> Response {
    if let Some(r) = guard(&state, &headers, &space, &id).await {
        return r;
    }
    let Some(version) = headers.get(VERSION_HEADER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok()) else {
        return error(StatusCode::BAD_REQUEST, "version", "Send the card's version with the tap.");
    };
    let now = crate::clock::now();
    let day_start = send::day_start(&zone(&state).await, now);
    let outcome = match state.db.life_send_approve(&space, &id, &body.hash, version, day_start, now).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };
    let (send_at, moment_id) = match outcome {
        Approve::Held { send_at, moment_id } => (send_at, moment_id),
        Approve::Missing => return not_found(),
        Approve::Already => return conflict("already", "This draft was already sent, undone or replaced."),
        Approve::Expired => return error(StatusCode::GONE, "expired", "This draft is more than a day old. Look at it again before sending."),
        Approve::Changed => return conflict("changed", "This draft changed since you opened it. Look at it again."),
        Approve::NoRoute => return conflict("no_route", "kwant can't send this itself. Send it from your own mail or calendar."),
        Approve::Reconnect => return conflict("reconnect", "Reconnect your Google account, then tap Send again."),
        Approve::DailyCap => return error(StatusCode::TOO_MANY_REQUESTS, "daily_cap", "kwant Life sends at most 20 things a day. Send this one yourself, or tomorrow."),
        Approve::Stale { current } => {
            return (
                StatusCode::CONFLICT,
                Json(json!({"error": "This card changed since you opened it. Look at it again.", "code": "stale", "current_version": current})),
            )
                .into_response()
        }
        Approve::State { .. } => return conflict("state", "This card isn't waiting for your yes right now."),
    };
    // The card's other kept steps run once, on their own task, as the accept route does
    let before = state.db.life_moment(&space, &moment_id).await.ok().flatten().and_then(|m| m.state());
    if before == Some(Moment::Accepted) {
        changed(&state, &space, &moment_id, Moment::Accepted.as_str());
    }
    let (st, sp, mid) = (state.clone(), space.clone(), moment_id.clone());
    let run = tokio::spawn(async move {
        if let Err(e) = runner::after_yes(&st.db, &deps(&st), &sp, &mid, crate::clock::now()).await {
            tracing::warn!("kwant Life: the steps after a yes stopped: {e}");
        }
        match st.db.life_moment(&sp, &mid).await {
            Ok(Some(m)) if m.state() != before => changed(&st, &sp, &mid, &m.state),
            Ok(_) => {}
            Err(e) => tracing::warn!("kwant Life: {e}"),
        }
    });
    if let Err(e) = run.await {
        return internal(e);
    }
    Json(json!({"state": "held", "send_at": send_at})).into_response()
}

/// After an Undo that left nothing to tap: a card that only waited for that send is done now.
async fn settle(state: &AppState, space: &SpaceId, moment_id: &str) {
    match runner::finish_if_settled(&state.db, space, moment_id).await {
        Ok(runner::Settled::Finished) => changed(state, space, moment_id, "done"),
        Ok(_) => {}
        Err(e) => tracing::warn!("kwant Life: a card couldn't be finished after an undo: {e}"),
    }
}

async fn undo(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = guard(&state, &headers, &space, &id).await {
        return r;
    }
    match state.db.life_send_undo(&space, &id, crate::clock::now()).await {
        Ok(UndoSend::Undone { draft_id, moment_id }) => {
            if draft_id.is_none() {
                settle(&state, &space, &moment_id).await;
            }
            Json(json!({"state": "cancelled", "draft_id": draft_id})).into_response()
        }
        Ok(UndoSend::TooLate) => conflict("too_late", "It already went out, or it wasn't waiting to."),
        Ok(UndoSend::Missing) => not_found(),
        Err(e) => internal(e),
    }
}

async fn again(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = guard(&state, &headers, &space, &id).await {
        return r;
    }
    match state.db.life_send_again(&space, &id, crate::clock::now()).await {
        Ok(Again::Draft { id, state }) => Json(json!({"draft_id": id, "state": state})).into_response(),
        Ok(Again::State) => conflict("state", "This card isn't waiting for anything to be sent."),
        Ok(Again::AlreadySent) => conflict("already_sent", "This already went out."),
        Ok(Again::Missing) => not_found(),
        Err(e) => internal(e),
    }
}

/// The stored payload of an email (or, with `calendar`, an invite) row, for the person's own mail or calendar app. Nothing
/// is sent and nothing is written.
async fn payload_of(state: &AppState, headers: &HeaderMap, space: &SpaceId, id: &str, calendar: bool) -> Result<(LifeSendRow, Payload), Response> {
    if let Some(r) = guard(state, headers, space, id).await {
        return Err(r);
    }
    let row = row_of(state, space, id).await?;
    if (row.kind == "calendar.invite") != calendar {
        let what = if calendar { "This draft isn't a calendar invite." } else { "This draft isn't an email." };
        return Err(conflict("kind", what));
    }
    let p = serde_json::from_str::<Payload>(&row.payload).map_err(|_| internal("a stored send payload didn't parse"))?;
    Ok((row, p))
}

async fn mailto(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    match payload_of(&state, &headers, &space, &id, false).await {
        Ok((_, p)) => Json(json!({"href": send::mailto(&p)})).into_response(),
        Err(r) => r,
    }
}

async fn event_ics(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    let (row, p) = match payload_of(&state, &headers, &space, &id, true).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    match send::ics(&row.id, &p, crate::clock::now()) {
        Some(body) => (
            [
                (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
                (header::CONTENT_DISPOSITION, "attachment; filename=\"kwant-invite.ics\""),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        None => internal("a stored invite has no event"),
    }
}
