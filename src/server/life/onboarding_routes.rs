//! kwant Life's "Get to know you" onboarding state (onboarding spec §1.2, slice G1a).
//!
//! - `GET /api/life/onboarding` → `{step, skipped[], later_at, done_at, started_at, first_read_at,
//!   life_on, can_quick_connect: {mode, reason}, tiles: [Tile]}`. A space that never started reads
//!   `{step: "hello", started_at: null, …}`.
//! - `PUT /api/life/onboarding` `{step?, skip?, skip_tile?, back?, later?}` → the same answer.
//!   An unknown field is 422. Leaving hello ("Let's go") turns Life on in the same transaction,
//!   every other Life setting kept, and sends the `life` event like the switch does.
//!
//! - `POST /api/life/onboarding/first-read` → "Here's what I found" (spec §6, slice G1h,
//!   [`crate::life::first_read`]). 409 `running` while one runs for the space, 409 `life_off`
//!   before Life is on.
//!
//! `?space=` picks the space (none is the default space). Person-only by path (`/api/life/…`,
//! `auth::person_only`), and every handler refuses a bot's turn token again on its own.

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::onboarding::{self, Change, OnboardingState, QuickConnect, Step};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

const REFUSAL: &str = "only the person goes through Get to know you";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/onboarding", get(get_state).put(put_state))
        .route("/api/life/onboarding/first-read", post(first_read))
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": message, "code": code}))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!("life onboarding: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "kwant could not read or save where you are in Get to know you")
}

async fn guard(state: &AppState, headers: &HeaderMap, query: Option<&str>) -> Result<SpaceId, Response> {
    super::super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await?;
    match super::super::spaces::space_param(query) {
        Some(id) => super::super::spaces::active_space(state, &id).await,
        None => Ok(SpaceId::default_space()),
    }
}

/// The answer both routes give.
async fn answer(state: &AppState, space: &SpaceId, s: &OnboardingState) -> Result<Value, Response> {
    let settings = state.db.life_settings(space).await.map_err(internal)?;
    let sources = state.db.life_onboarding_sources(space).await.map_err(internal)?;
    let quick = QuickConnect::of(&crate::life::composio::key(state).await);
    Ok(json!({
        "step": s.step.as_str(),
        "skipped": s.skipped.iter().map(|x| x.as_str()).collect::<Vec<_>>(),
        "later_at": s.later_at,
        "done_at": s.done_at,
        "started_at": s.started_at,
        "first_read_at": s.first_read_at,
        "life_on": settings.on,
        "can_quick_connect": quick,
        "tiles": onboarding::tiles(&s.skipped_tiles, &sources, quick),
    }))
}

pub async fn get_state(State(state): State<AppState>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Response {
    let space = match guard(&state, &headers, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let s = match state.db.life_onboarding(&space).await {
        Ok(s) => s,
        Err(e) => return internal(e),
    };
    match answer(&state, &space, &s).await {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PutBody {
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub skip: bool,
    #[serde(default)]
    pub skip_tile: Option<String>,
    #[serde(default)]
    pub back: bool,
    #[serde(default)]
    pub later: bool,
}

pub async fn put_state(State(state): State<AppState>, headers: HeaderMap, RawQuery(raw): RawQuery, Json(body): Json<PutBody>) -> Response {
    let space = match guard(&state, &headers, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(r) = super::super::spaces::ensure_active(&state, &space).await {
        return r;
    }
    let step = match body.step.as_deref() {
        None => None,
        Some(name) => match Step::parse(name) {
            Some(s) => Some(s),
            None => return error(StatusCode::BAD_REQUEST, "bad_step", "that is not a step of Get to know you"),
        },
    };
    let change = Change { step, skip: body.skip, skip_tile: body.skip_tile, back: body.back, later: body.later };
    let changed = match state.db.life_onboarding_change(&space, &change, chrono::Utc::now()).await {
        Ok(Ok(c)) => c,
        Ok(Err(refused)) => {
            let status = if refused == onboarding::Refused::Backwards { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST };
            return error(status, refused.code(), refused.message());
        }
        Err(e) => return internal(e),
    };
    if changed.turned_life_on {
        tracing::info!(space = %space, "kwant Life switched on by Get to know you");
        super::routes::notify(&state, &space, true);
    }
    match answer(&state, &space, &changed.state).await {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

/// `POST /api/life/onboarding/first-read`: syncs the space's sources now, bounded, and answers
/// with what is stored (spec §6).
async fn first_read(State(state): State<AppState>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let space = match guard(&state, &headers, query.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    use crate::life::first_read::{self, Limits, Refused, Sources};
    let reader = crate::life::reader::server_reader(&state);
    match first_read::run(&state, &space, std::sync::Arc::new(Sources), reader, Limits::default()).await {
        Ok(preview) => Json(preview).into_response(),
        Err(Refused::Running) => error(StatusCode::CONFLICT, "running", "kwant is already reading your sources for this space"),
        Err(Refused::LifeOff) => error(StatusCode::CONFLICT, "life_off", "kwant Life is off for this space"),
        Err(Refused::Failed(e)) => internal(e),
    }
}
