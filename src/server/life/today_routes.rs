//! The Today API (spec §5.1 to §5.4, slice S9). Every path is the person's alone (a bot's token
//! gets 403) and 404 `life_off` while the space has Life off; Today itself says `{"on":false}`.
//!
//! - `GET   /api/life/today?space=` → `{on, prepares, now, tz, hello, live, ready, sending, coming, done_quietly, budget}`;
//!   `sending` has the cards the person said yes to whose email or invite hasn't gone out yet;
//!   `prepares` is always true: this kwant prepares cards by itself, so the page may say "ready by"
//! - `GET   /api/life/moments/:id?space=` → the card, with `steps` ("See every step")
//! - `POST  /api/life/moments/:id/accept` `{version, left_out: [step]}` → the card
//! - `POST  /api/life/moments/:id/not-now` `{until: "tomorrow"|"next_week"|"never_kind"}` → the card
//! - `POST  /api/life/moments/:id/done`, no body → the card, `done`: the person did it themselves
//! - `PATCH /api/life/moments/:id/facts` `{key, value}` → the card
//! - `POST  /api/life/moments/:id/change` `{text, version?}` → the card, `preparing`: the person
//!   says in their own words what to change, and the card is prepared again with them. The answer
//!   doesn't wait for that; the Life event says `ready`. 400 `empty`, 413 `too_long`; 409 `state`
//!   on a closed card, one that isn't prepared yet, and one with a send on its way or gone out
//!
//! An action on a card that has moved on is 409 `{code: "stale", current_version}`. Each one is
//! safe to press twice: the second press answers the same card and does nothing more. What the
//! card looks like is [`crate::life::today`]'s job alone.

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::super::life_runner_routes::{deps, error, gate, internal};
use super::super::spaces::Scope;
use super::super::AppState;
use crate::db::life::{AcceptOutcome, LifeMoment};
use crate::db::life_change::Changed;
use crate::db::life_today::FactPick;
use crate::db::spaces::SpaceId;
use crate::drivers::events::RuntimeEvent;
use crate::life::change::MAX_WORDS;
use crate::life::moments::{Event, State as Moment};
use crate::life::{runner, today as view};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

const REFUSAL: &str = "only the person reads Today and answers its cards";
/// "Not now" comes back at this hour of the person's day.
const MORNING: u32 = 9;
/// A playbook has at most 20 steps, so more left-out keys are not ours.
const MAX_LEFT_OUT: usize = 20;
const MAX_RAW_VALUE: usize = 2000;
const MAX_QUIET: usize = 30;
/// A change waits this long for a pass that is already running on its card; then it is the
/// prepare loop's.
const CHANGE_TRIES: usize = 90;
const CHANGE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/today", get(today))
        .route("/api/life/moments/:id", get(details))
        .route("/api/life/moments/:id/accept", post(accept))
        .route("/api/life/moments/:id/not-now", post(not_now))
        .route("/api/life/moments/:id/done", post(done))
        .route("/api/life/moments/:id/facts", patch(facts))
        .route("/api/life/moments/:id/change", post(change))
}

/// The person's time zone (Settings), or UTC.
pub(in crate::server) async fn zone(state: &AppState) -> String {
    let saved = state.db.get_setting(super::super::bot_actions::TIMEZONE_SETTING).await.ok().flatten();
    saved.filter(|z| !z.trim().is_empty()).unwrap_or_else(|| "UTC".into())
}

/// The first moment of the person's day, `days` from today, at `hour`.
fn local_morning(tz: &str, now: DateTime<Utc>, days: i64, hour: u32) -> DateTime<Utc> {
    let date = view::day(tz, now) + Duration::days(days);
    let time = NaiveTime::from_hms_opt(hour, 0, 0).unwrap_or_default();
    crate::routines::local_instant(tz, date, time).ok().flatten().unwrap_or_else(|| date.and_time(time).and_utc())
}

/// Tells the space's open Todays that a Moment changed.
pub(crate) fn changed(state: &AppState, space: &SpaceId, id: &str, to: &str) {
    let _ = state.event_sender.send(RuntimeEvent::Life {
        space_id: space.as_str().to_string(),
        on: None,
        moment_id: Some(id.to_string()),
        state: Some(to.to_string()),
    });
}

/// Brings back the cards whose "Not now" has run out, before anything reads them.
async fn wake(state: &AppState, space: &SpaceId, now: DateTime<Utc>) -> Result<(), crate::db::DbError> {
    for (id, prepped) in state.db.life_due_snoozes(space, now).await? {
        if let Ok(to) = state.db.life_apply(space, &id, Event::SnoozeEnded { prepped }).await? {
            changed(state, space, &id, to.as_str());
        }
    }
    Ok(())
}

/// How many cards wait for the person in this space; 0 while Life is off. The away row's number
/// is Today's number.
pub(in crate::server) async fn ready_count(state: &AppState, space: &SpaceId, now: DateTime<Utc>) -> Result<usize, crate::db::DbError> {
    if !state.db.life_space_on(space).await? {
        return Ok(0);
    }
    wake(state, space, now).await?;
    Ok(state.db.life_today_moments(space, now).await?.iter().filter(|m| view::is_ready(m, now)).count())
}

/// The Moment's card as JSON, or `None` when it isn't in this space (any more).
pub(in crate::server) async fn card_json(state: &AppState, space: &SpaceId, id: &str, full: bool) -> Result<Option<Value>, crate::db::DbError> {
    let Some(rows) = state.db.life_card_row(space, id).await? else { return Ok(None) };
    let tz = zone(state).await;
    Ok(serde_json::to_value(view::card(&rows, &tz, full)).ok())
}

async fn card_answer(state: &AppState, space: &SpaceId, id: &str, full: bool) -> Response {
    match card_json(state, space, id, full).await {
        Ok(Some(card)) => Json(card).into_response(),
        Ok(None) => not_found(),
        Err(e) => internal(e),
    }
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "not_found", "There's no such Moment here.")
}

/// 409: the card on the screen is not the card any more; the client reads it again.
fn conflict(code: &str, message: &str, current: i64) -> Response {
    (StatusCode::CONFLICT, Json(json!({"error": message, "code": code, "current_version": current}))).into_response()
}

/// The person's Moment, or the answer that refuses: a bot (403), Life off, not here (404).
async fn mine(state: &AppState, headers: &HeaderMap, space: &SpaceId, id: &str) -> Result<LifeMoment, Response> {
    super::super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await?;
    if let Some(r) = gate(state, space, id).await {
        return Err(r);
    }
    wake(state, space, crate::clock::now()).await.map_err(internal)?;
    state.db.life_moment(space, id).await.map_err(internal)?.ok_or_else(not_found)
}

async fn today(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope) -> Response {
    if let Err(r) = super::super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    match read_today(&state, &space, crate::clock::now()).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => internal(e),
    }
}

async fn read_today(state: &AppState, space: &SpaceId, now: DateTime<Utc>) -> Result<Value, crate::db::DbError> {
    let settings = state.db.life_settings(space).await?;
    if !settings.on {
        return Ok(json!({"on": false}));
    }
    wake(state, space, now).await?;
    let tz = zone(state).await;
    let moments = state.db.life_today_moments(space, now).await?;
    let rows = state.db.life_card_rows(space, moments).await?;

    let mut live: Vec<_> = rows.iter().filter_map(|r| Some((r.moment.starts_at, view::live(r, &tz, now)?))).collect();
    live.sort_by_key(|(at, _)| *at);
    let mut ready: Vec<_> = rows.iter().filter(|r| view::is_ready(&r.moment, now)).collect();
    ready.sort_by(|a, b| view::act_by(&a.moment).cmp(&view::act_by(&b.moment)).then_with(|| a.moment.id.cmp(&b.moment.id)));
    let waiting = ready.len();
    // The tap on Send is the yes, so the card leaves `ready` with its Undo still running: it stays
    // here until its send ends, and isn't in Coming up meanwhile
    let mut sending: Vec<_> = rows.iter().filter(|r| view::sending(r, now)).collect();
    sending.sort_by(|a, b| b.moment.updated_at.cmp(&a.moment.updated_at).then_with(|| a.moment.id.cmp(&b.moment.id)));
    sending.truncate(view::MAX_ROWS);
    let in_sending: HashSet<&str> = sending.iter().map(|r| r.moment.id.as_str()).collect();
    let coming = rows.iter().filter(|r| !in_sending.contains(r.moment.id.as_str())).filter_map(|r| view::coming(r, &tz, now));

    let receipts = state.db.life_receipts_since(space, local_morning(&tz, now, 0, 0), 500).await?;
    Ok(json!({
        "on": true,
        // The prepare loop (life::prepare) is in this kwant. An older one doesn't send this, and
        // the page then promises nothing
        "prepares": true,
        "now": now,
        "tz": tz,
        "hello": {
            "ready": waiting,
            "handled_today": receipts.iter().filter(|r| r.undo != "undone").count(),
            "first_time": !state.db.life_has_any(space).await?,
        },
        "live": live.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "ready": ready.into_iter().take(view::MAX_ROWS).map(|r| view::card(r, &tz, false)).collect::<Vec<_>>(),
        "sending": sending.into_iter().map(|r| view::card(r, &tz, false)).collect::<Vec<_>>(),
        "coming": coming.take(view::MAX_ROWS).collect::<Vec<_>>(),
        "done_quietly": receipts.iter().take(MAX_QUIET).map(view::quiet_row).collect::<Vec<_>>(),
        "budget": {"used": state.db.life_nudges_used(space, view::day(&tz, now)).await?, "max": settings.quiet_max},
    }))
}

async fn details(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    match mine(&state, &headers, &space, &id).await {
        Ok(_) => card_answer(&state, &space, &id, true).await,
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptBody {
    version: i64,
    #[serde(default)]
    left_out: Vec<String>,
}

/// "Looks good". The person's yes to this version, then the steps that wait for it, once.
async fn accept(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<AcceptBody>) -> Response {
    let m = match mine(&state, &headers, &space, &id).await {
        Ok(m) => m,
        Err(r) => return r,
    };
    let stale = |current| conflict("stale", "This card changed since you opened it. Look at it again.", current);
    if m.version != body.version {
        return stale(m.version);
    }
    let playbook = runner::playbook_for(&m);
    let mut left_out: Vec<(&str, &str)> = vec![];
    for key in &body.left_out {
        let step = playbook.and_then(|p| p.step(key));
        let Some(step) = step.filter(|_| body.left_out.len() <= MAX_LEFT_OUT) else {
            return error(StatusCode::BAD_REQUEST, "unknown_step", "This card has no such step to leave out.");
        };
        if !left_out.iter().any(|(k, _)| *k == step.key) {
            let mode = if step.mode == crate::life::playbook::Mode::Ask { "ask" } else { "auto" };
            left_out.push((step.key.as_str(), mode));
        }
    }
    // A kept send step goes out only through its Send tap (onboarding spec §5.7.5); one that
    // already went out counts as settled
    if m.state() == Some(Moment::Ready) {
        match state.db.life_send_unsent_steps(&space, &id).await {
            Ok(steps) if steps.iter().any(|k| !left_out.iter().any(|(l, _)| l == k)) => {
                return conflict("tap_send", "This card sends something. Tap Send to check what goes out.", m.version);
            }
            Ok(_) => {}
            Err(e) => return internal(e),
        }
    }
    // Left out before the yes, so nothing the yes starts can run a step the person took out
    if m.state() == Some(Moment::Ready) && !left_out.is_empty() {
        if let Err(e) = state.db.life_leave_out(&space, &id, &left_out, crate::clock::now()).await {
            return internal(e);
        }
    }
    let before = match state.db.life_accept(&space, &id, body.version).await {
        Err(e) => return internal(e),
        Ok(AcceptOutcome::Missing) => return not_found(),
        Ok(AcceptOutcome::Stale { current }) => return stale(current),
        Ok(AcceptOutcome::Accepted) => {
            changed(&state, &space, &id, Moment::Accepted.as_str());
            Moment::Accepted
        }
        // The same yes again: finish what it started if that stopped half way, else just the card
        Ok(AcceptOutcome::Refused(s @ (Moment::Accepted | Moment::Doing))) => s,
        Ok(AcceptOutcome::Refused(Moment::Done)) => return card_answer(&state, &space, &id, false).await,
        Ok(AcceptOutcome::Refused(_)) => return conflict("state", "This card isn't waiting for your yes right now.", m.version),
    };
    // On its own task: closing the phone half way doesn't stop what the yes started
    let (st, sp, mid) = (state.clone(), space.clone(), id.clone());
    let run = tokio::spawn(async move {
        if let Err(e) = runner::after_yes(&st.db, &deps(&st), &sp, &mid, crate::clock::now()).await {
            tracing::warn!("kwant Life: the steps after a yes stopped: {e}");
        }
        match st.db.life_moment(&sp, &mid).await {
            Ok(Some(m)) if m.state() != Some(before) => changed(&st, &sp, &mid, &m.state),
            Ok(_) => {}
            Err(e) => tracing::warn!("kwant Life: {e}"),
        }
    });
    if let Err(e) = run.await {
        return internal(e);
    }
    card_answer(&state, &space, &id, false).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotNowBody {
    until: String,
}

/// "Not now": the card hides until that morning. "Never for this kind" is the person's word about
/// the kind, and only they can say it.
async fn not_now(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<NotNowBody>) -> Response {
    let m = match mine(&state, &headers, &space, &id).await {
        Ok(m) => m,
        Err(r) => return r,
    };
    let tz = zone(&state).await;
    let now = crate::clock::now();
    let (event, settled) = match body.until.as_str() {
        "tomorrow" => (Event::NotNow { until: local_morning(&tz, now, 1, MORNING) }, Moment::Snoozed),
        "next_week" => (Event::NotNow { until: local_morning(&tz, now, 7, MORNING) }, Moment::Snoozed),
        "never_kind" => (Event::NeverForKind, Moment::Never),
        _ => return error(StatusCode::BAD_REQUEST, "bad_until", "Say tomorrow, next_week or never_kind."),
    };
    if m.state() != Some(settled) {
        match state.db.life_apply(&space, &id, event).await {
            Ok(Ok(to)) => changed(&state, &space, &id, to.as_str()),
            Ok(Err(_)) => match state.db.life_moment(&space, &id).await {
                Ok(None) => return not_found(),
                // Two presses at once: the other one did it
                Ok(Some(m)) if m.state() == Some(settled) => {}
                Ok(Some(m)) => return conflict("state", "This card can't wait any more: look at it again.", m.version),
                Err(e) => return internal(e),
            },
            Err(e) => return internal(e),
        }
    }
    card_answer(&state, &space, &id, false).await
}

/// "Done": the person took care of it themselves (spec §13.3). Nothing of the card goes out
/// after it, and it isn't a "Not now".
async fn done(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    let m = match mine(&state, &headers, &space, &id).await {
        Ok(m) => m,
        Err(r) => return r,
    };
    if m.state() != Some(Moment::Done) {
        match state.db.life_apply(&space, &id, Event::PersonDone).await {
            Ok(Ok(to)) => changed(&state, &space, &id, to.as_str()),
            Ok(Err(_)) => match state.db.life_moment(&space, &id).await {
                Ok(None) => return not_found(),
                // Two presses at once: the other one did it
                Ok(Some(m)) if m.state() == Some(Moment::Done) => {}
                Ok(Some(m)) => return conflict("state", "This card can't be marked done right now: look at it again.", m.version),
                Err(e) => return internal(e),
            },
            Err(e) => return internal(e),
        }
    }
    card_answer(&state, &space, &id, false).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactBody {
    key: String,
    value: String,
}

/// The person says which value is right. A yes given before it no longer stands.
async fn facts(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<FactBody>) -> Response {
    if let Err(r) = mine(&state, &headers, &space, &id).await {
        return r;
    }
    let bad = || error(StatusCode::BAD_REQUEST, "bad_value", "Give the right value in a few words, or as a date if it is one.");
    let max = crate::db::life_today::FACT_VALUE_MAX;
    let said = if body.value.len() <= MAX_RAW_VALUE { view::one_line(&body.value, max + 1) } else { String::new() };
    if said.is_empty() || said.chars().count() > max {
        return bad();
    }
    match state.db.life_fact_confirm(&space, &id, &body.key, &said).await {
        Ok(FactPick::Changed(to)) => changed(&state, &space, &id, to.as_str()),
        Ok(FactPick::Settled) => {}
        Ok(FactPick::Missing) => return not_found(),
        Ok(FactPick::Unknown) => return error(StatusCode::NOT_FOUND, "unknown_fact", "This card has no such detail."),
        Ok(FactPick::BadValue) => return bad(),
        Ok(FactPick::Closed(_)) => return error(StatusCode::CONFLICT, "state", "This card is closed."),
        Err(e) => return internal(e),
    }
    card_answer(&state, &space, &id, false).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeBody {
    text: String,
    /// The version on the screen. Without it the words count for the card as it is now.
    #[serde(default)]
    version: Option<i64>,
}

/// "Change": the person's words stay with the card, and it is prepared again with them. A yes
/// given before no longer stands. Nothing goes out here, and the words never pick who gets it.
async fn change(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<ChangeBody>) -> Response {
    if let Err(r) = mine(&state, &headers, &space, &id).await {
        return r;
    }
    let words = crate::mail::safety::clean_text(&body.text).trim().to_string();
    if words.is_empty() {
        return error(StatusCode::BAD_REQUEST, "empty", "Say what to change.");
    }
    if words.chars().count() > MAX_WORDS {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "too_long", &format!("Keep it under {MAX_WORDS} characters."));
    }
    let refuse = |message: &str| error(StatusCode::CONFLICT, "state", message);
    match state.db.life_change_say(&space, &id, &words, body.version).await {
        Ok(Changed::Taken { .. }) => {
            changed(&state, &space, &id, Moment::Preparing.as_str());
            prepare_again(&state, &space, &id);
        }
        Ok(Changed::Settled) => {}
        Ok(Changed::Missing) => return not_found(),
        Ok(Changed::Stale { current }) => return conflict("stale", "This card changed since you opened it. Look at it again.", current),
        Ok(Changed::Closed(_)) => return refuse("This card is closed."),
        Ok(Changed::NotReady(Moment::Snoozed)) => return refuse("You put this card away for later. You can change it when it's back."),
        Ok(Changed::NotReady(_)) => return refuse("I haven't prepared this card yet. You can change it when it's ready."),
        Ok(Changed::SendLive) => return refuse("A message from this card is going out, so I can't change the card. If you still see Undo, tap that first."),
        Ok(Changed::Sent) => return refuse("I already sent a message from this card, so I can't change the card any more."),
        Ok(Changed::SendUnknown) => return refuse("I couldn't tell if a message from this card went out, so I can't change the card any more."),
        Err(e) => return internal(e),
    }
    card_answer(&state, &space, &id, false).await
}

/// Prepares a changed card after the answer went out. A pass already on this card goes first; one
/// that is cut off is finished by the prepare loop.
fn prepare_again(state: &AppState, space: &SpaceId, id: &str) {
    let (state, space, id) = (state.clone(), space.clone(), id.to_string());
    tokio::spawn(async move {
        for _ in 0..CHANGE_TRIES {
            match runner::prepare_changed(&state.db, &deps(&state), &space, &id, crate::clock::now()).await {
                Ok(runner::Prepared::Busy) => tokio::time::sleep(CHANGE_WAIT).await,
                Ok(runner::Prepared::Ready { .. }) => return changed(&state, &space, &id, Moment::Ready.as_str()),
                Ok(_) => return,
                Err(e) => {
                    tracing::warn!("kwant Life: a changed card waits for the prepare loop: {e}");
                    return;
                }
            }
        }
    });
}
