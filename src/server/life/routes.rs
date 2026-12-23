//! The per-space Life switch (S2, spec §9).
//!
//! - `GET /api/spaces/:id/life` → [`LifeSettings`]; the defaults (off) for a space that never saved any.
//! - `PUT /api/spaces/:id/life` `{on?, quiet_max?, quiet_from?, quiet_to?, geo_on?, prep_bot?, kinds?,
//!   my_birthday?}`: a missing field keeps its value, `prep_bot: null` clears it, `kinds` changes
//!   only the kinds it names. Checked before anything is saved (400), an unknown field is refused
//!   (422). Answers the saved settings. Flipping `on` sends `life {space_id, on}` on the space's
//!   event stream; nothing else does.
//! - `DELETE /api/spaces/:id/life/data` → `{forgot: {sources, signals, …, secrets, composio_left},
//!   on: false}`: "Forget my Life data". The sources' vault secrets go first (423 while the vault is
//!   locked, and then nothing is deleted), then the sign-ins Life made at Composio (best effort,
//!   within [`crate::life::sources::FORGET_COMPOSIO_WITHIN`]; `composio_left` names the apps that
//!   stayed), then every `life_*` row of the space, the switch's too. Life's Composio key is kept.
//!
//! Today itself and the card actions are in [`super::today_routes`].

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::super::spaces::active_space;
use super::super::AppState;
use crate::db::life_switch::{Forgot, LifeSettings, QUIET_MAX_LIMIT};
use crate::db::DbError;
use crate::db::spaces::SpaceId;
use crate::drivers::events::RuntimeEvent;
use crate::life::moments::MomentKind;
use crate::life::sources::forget_composio;
use crate::sandbox::credentials::{CredentialStore, StoreError};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer};
use serde_json::json;
use std::collections::BTreeMap;

const REFUSAL: &str = "only the person turns kwant Life on or off, reads it or forgets its data";
/// A bot id is at most this long (they are uuids); anything longer is not one.
const MAX_BOT_ID_CHARS: usize = 128;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spaces/:id/life", get(get_settings).put(put_settings))
        .route("/api/spaces/:id/life/data", delete(forget))
        .merge(super::today_routes::router())
        .merge(super::about::router())
        .merge(super::send_routes::router())
        .merge(super::onboarding_routes::router())
        .merge(super::people_routes::router())
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": message, "code": code}))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!("life api: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "kwant could not read or save its Life settings")
}

/// 409 `sending`: a send the person approved is held or going out (onboarding spec §1.2).
fn sending() -> Response {
    error(StatusCode::CONFLICT, "sending", "A message is going out. Undo it or wait a few seconds, then try again.")
}

fn vault_error(e: StoreError) -> Response {
    match e {
        StoreError::Locked => {
            (StatusCode::LOCKED, Json(json!({"error": "the password vault is locked: unlock it first", "code": "vault_locked", "locked": true}))).into_response()
        }
        e => {
            tracing::warn!("life api: vault error: {e}");
            error(StatusCode::SERVICE_UNAVAILABLE, "vault", "the password vault is unavailable right now")
        }
    }
}

async fn guard(state: &AppState, headers: &HeaderMap, id: &str) -> Result<SpaceId, Response> {
    super::super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await?;
    active_space(state, id).await
}

pub(super) fn notify(state: &AppState, space: &SpaceId, on: bool) {
    let _ = state.event_sender.send(RuntimeEvent::Life { space_id: space.as_str().to_string(), on: Some(on), moment_id: None, state: None });
}

pub async fn get_settings(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match state.db.life_settings(&space).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => internal(e),
    }
}

/// `Some(None)` is an explicit `null` (clear it); a missing field is `None` (keep it).
fn double_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PutBody {
    #[serde(default)]
    pub on: Option<bool>,
    #[serde(default)]
    pub quiet_max: Option<i64>,
    #[serde(default)]
    pub quiet_from: Option<String>,
    #[serde(default)]
    pub quiet_to: Option<String>,
    #[serde(default)]
    pub geo_on: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub prep_bot: Option<Option<String>>,
    /// Only the kinds to change, by name: true prepares it, false is never.
    #[serde(default)]
    pub kinds: Option<BTreeMap<String, bool>>,
    /// "MM-DD" or "YYYY-MM-DD" (the year is dropped); `null` or "" clears it.
    #[serde(default, deserialize_with = "double_option")]
    pub my_birthday: Option<Option<String>>,
}

/// "HH:MM", 00:00 to 23:59, exactly five characters.
pub fn valid_hhmm(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let (h, m) = ((b[0] - b'0') * 10 + (b[1] - b'0'), (b[3] - b'0') * 10 + (b[4] - b'0'));
    h < 24 && m < 60
}

/// A birthday as "MM-DD": from "MM-DD" (Feb 29 allowed) or a real "YYYY-MM-DD", whose year
/// is dropped because nothing needs it.
pub fn birthday_mm_dd(s: &str) -> Option<String> {
    let (year, md) = match s.len() {
        5 => (2000, s),
        10 if s.as_bytes()[4] == b'-' => (s[..4].parse::<i32>().ok().filter(|y| *y >= 1)?, &s[5..]),
        _ => return None,
    };
    let b = md.as_bytes();
    if b.len() != 5 || b[2] != b'-' || ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let (m, d) = (md[..2].parse::<u32>().ok()?, md[3..].parse::<u32>().ok()?);
    chrono::NaiveDate::from_ymd_opt(year, m, d)?;
    Some(md.to_string())
}

/// The settings the body asks for on top of `before` and the kinds it changes, or the 400
/// that says what is wrong.
async fn checked(state: &AppState, space: &SpaceId, before: &LifeSettings, body: PutBody) -> Result<(LifeSettings, Vec<(MomentKind, bool)>), Response> {
    let bad = |code: &str, message: &str| Err(error(StatusCode::BAD_REQUEST, code, message));
    let mut s = before.clone();
    if let Some(on) = body.on {
        s.on = on;
    }
    if let Some(n) = body.quiet_max {
        if !(0..=QUIET_MAX_LIMIT).contains(&n) {
            return bad("bad_quiet_max", "quiet_max is a number of pushes a day, from 0 to 10");
        }
        s.quiet_max = n;
    }
    for (asked, slot) in [(body.quiet_from, &mut s.quiet_from), (body.quiet_to, &mut s.quiet_to)] {
        if let Some(t) = asked {
            if !valid_hhmm(&t) {
                return bad("bad_quiet_hours", "quiet hours are a time like 22:00");
            }
            *slot = t;
        }
    }
    if let Some(geo) = body.geo_on {
        s.geo_on = geo;
    }
    match body.prep_bot {
        None => {}
        Some(None) => s.prep_bot = None,
        Some(Some(id)) => {
            let id = id.trim();
            if id.is_empty() {
                s.prep_bot = None;
            } else {
                let found = if id.chars().count() > MAX_BOT_ID_CHARS { None } else { state.db.get_kwant(id).await.map_err(internal)? };
                match found {
                    Some(k) if k.space_id == space.as_str() => s.prep_bot = Some(k.id),
                    _ => return bad("unknown_bot", "no bot of this space has that id"),
                }
            }
        }
    }
    let mut kinds = Vec::new();
    for (name, on) in body.kinds.unwrap_or_default() {
        let Some(kind) = MomentKind::parse(&name) else {
            return bad("unknown_kind", "that is not a kind of thing kwant prepares");
        };
        s.kinds.insert(name, on);
        kinds.push((kind, on));
    }
    match body.my_birthday {
        None => {}
        Some(None) => s.my_birthday = None,
        Some(Some(day)) if day.trim().is_empty() => s.my_birthday = None,
        Some(Some(day)) => match birthday_mm_dd(day.trim()) {
            Some(md) => s.my_birthday = Some(md),
            None => return bad("bad_birthday", "a birthday is a date like 01-02 or 1990-01-02"),
        },
    }
    Ok((s, kinds))
}

pub async fn put_settings(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<PutBody>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let before = match state.db.life_settings(&space).await {
        Ok(s) => s,
        Err(e) => return internal(e),
    };
    let (wanted, kinds) = match checked(&state, &space, &before, body).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let saved = match state.db.set_life_settings(&space, &wanted, &kinds).await {
        Ok(s) => s,
        Err(e) => return internal(e),
    };
    if saved.on != before.on {
        tracing::info!(space = %space, on = saved.on, "kwant Life switched");
        notify(&state, &space, saved.on);
    }
    Json(saved).into_response()
}

/// Deletes the vault secrets of these sources and says how many went.
async fn forget_secrets(store: &dyn CredentialStore, source_ids: &[String]) -> Result<u64, StoreError> {
    if source_ids.is_empty() {
        return Ok(0);
    }
    let mut gone = 0;
    for m in store.list(crate::life::VAULT_OWNER).await?.into_iter().filter(|m| source_ids.contains(&m.username)) {
        if store.delete(crate::life::VAULT_OWNER, &m.id).await? {
            gone += 1;
        }
    }
    Ok(gone)
}

pub async fn forget(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    // Its own task: asking Composio can take seconds, and a screen closed meanwhile must not leave
    // Life half forgotten (secrets and sign-ins gone, every row still there)
    match tokio::spawn(forget_all(state, space)).await {
        Ok(answer) => answer,
        Err(e) => internal(e),
    }
}

async fn forget_all(state: AppState, space: SpaceId) -> Response {
    let before = match state.db.life_settings(&space).await {
        Ok(s) => s,
        Err(e) => return internal(e),
    };
    let sources = match state.db.life_source_ids(&space).await {
        Ok(ids) => ids,
        Err(e) => return internal(e),
    };
    // A send the person approved is held or going out: they Undo it first (§5.7)
    match state.db.life_sends_in_flight(space.as_str(), None).await {
        Ok(false) => {}
        Ok(true) => return sending(),
        Err(e) => return internal(e),
    }
    // Secrets first: a locked vault stops here, before any row is gone
    let secrets = match forget_secrets(state.credentials.as_ref(), &sources).await {
        Ok(n) => n,
        Err(e) => return vault_error(e),
    };
    // Then the sign-ins at Composio, while the rows that name them are still here (§8.3)
    let composio_left = match forget_composio(&state, &space).await {
        Ok(left) => left,
        Err(e) => return internal(e),
    };
    let forgot = match state.db.life_forget(&space).await {
        Ok(f) => Forgot { secrets, composio_left, ..f },
        Err(DbError::Conflict(c)) if c == crate::db::life_sends::SENDING => return sending(),
        Err(e) => return internal(e),
    };
    tracing::info!(space = %space, moments = forgot.moments, sources = forgot.sources, composio_left = forgot.composio_left.len(), "kwant Life data forgotten");
    if before.on {
        notify(&state, &space, false);
    }
    Json(json!({"forgot": forgot, "on": false})).into_response()
}
