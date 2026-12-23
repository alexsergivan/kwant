//! Screen control's settings (screen-control S3a; shapes from autonomy/screen-control/design.md,
//! "Data the screens need (S3)"). Every route is person-only (`auth::person_only`): a bot's turn
//! token, the chat API's keys and bots' own tools reach none of them, so no bot turns screen
//! control on for itself or reads what macOS granted.
//!
//! - `GET /api/screen` → `{available, reason: "vm"|"not_mac"|null, os: "linux"|"windows"|null,
//!   enabled, helper: {state: "none"|"downloading"|"ready"|"failed", got_mb, total_mb, error:
//!   "checksum"|"network"|"disk"|null}, permissions: {accessibility, screen_recording:
//!   "missing"|"granted"|"denied"}, bots_on: [agent_id], sessions: [{agent_id, turn_id, apps:
//!   [name], actions, waiting}]}`. `sessions`: the turns using the screen now, with the fields of
//!   the `screen_session` event, whatever the switches say; the one that started first is first.
//! - `POST /api/screen {enabled}`: the switch. Turning it on where it's unavailable is 409 with the
//!   reason; turning it on starts the helper download (if there's no helper yet).
//! - `POST /api/screen/check`: asks macOS again (through the helper; reads only, never prompts)
//!   and tries a failed download again. `GET` asks only the first time, even if nothing answered.
//! - `POST /api/screen/open-settings {pane: "accessibility"|"screen_recording"}`: opens that pane
//!   of System Settings › Privacy & Security.
//! - `GET`/`PUT /api/kwants/:id/screen {enabled}`: one bot's switch (off by default).
//! - `POST /api/screen/stop {agent_id}` → `{ok, stopped, cleared_grants: [app]}`: ends what that bot
//!   is doing on the screen now, withdraws its card, stops its run and forgets its "Always allow in
//!   <App>" (S3b). Turning either switch off does the same, for every bot or for that one.
//!
//! The tools themselves are [`super::screen_tools`].
use super::AppState;
use crate::screen::{self, helper::HelperState};
use crate::sandbox::computer::ComputerMode;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn failed(e: crate::db::DbError) -> Response {
    tracing::warn!(error = %e, "screen control settings");
    error(StatusCode::INTERNAL_SERVER_ERROR, "screen control's settings couldn't be read or saved")
}

async fn availability(state: &AppState) -> screen::Availability {
    let vm = super::computer::current_mode(state).await == ComputerMode::Vm;
    screen::availability(state.screen.os(), vm)
}

/// The person's switch (off unless they turned it on).
pub async fn enabled(state: &AppState) -> bool {
    state.db.get_setting(screen::SETTING_KEY).await.ok().flatten().is_some_and(|v| v == "true")
}

/// The helper `bot` may use now: `None` unless this is a Mac where bots use this computer, the
/// person's switch and this bot's are on, and the helper is there. Read fresh for every call.
pub async fn helper_for(state: &AppState, bot: &str) -> Option<std::path::PathBuf> {
    let on = availability(state).await.available && enabled(state).await && matches!(state.db.screen_bot_on(bot).await, Ok(true));
    if on {
        state.screen.helper.path()
    } else {
        None
    }
}

async fn view(state: &AppState) -> Result<Value, crate::db::DbError> {
    let a = availability(state).await;
    let on = enabled(state).await;
    // The first look on a Mac with a helper asks macOS once; after that only "Check again" does
    if a.available {
        state.screen.check_once().await;
    }
    let bots_on = state.db.screen_bots_on().await?;
    Ok(json!({
        "available": a.available,
        "reason": a.reason,
        "os": a.os,
        "enabled": on,
        "helper": state.screen.helper.view(),
        "permissions": state.screen.permissions(),
        "bots_on": bots_on,
        // Last, so it says what runs when the answer leaves
        "sessions": state.screen_turns.running(),
    }))
}

/// `GET /api/screen`
pub async fn get_screen(State(state): State<AppState>) -> Response {
    match view(&state).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnabledBody {
    enabled: bool,
}

const SEND_ENABLED: &str = "send {\"enabled\": true} or {\"enabled\": false}";

/// `POST /api/screen {enabled}`
pub async fn post_screen(State(state): State<AppState>, body: Result<Json<EnabledBody>, axum::extract::rejection::JsonRejection>) -> Response {
    let Ok(Json(EnabledBody { enabled: on })) = body else {
        return error(StatusCode::BAD_REQUEST, SEND_ENABLED);
    };
    if on {
        let a = availability(&state).await;
        if !a.available {
            let why = match a.reason {
                Some("vm") => "Screen control works only when bots use this computer, not the VM.",
                _ => "Screen control works only on a Mac.",
            };
            return (StatusCode::CONFLICT, Json(json!({"error": why, "reason": a.reason, "os": a.os}))).into_response();
        }
    }
    if let Err(e) = state.db.set_setting(screen::SETTING_KEY, if on { "true" } else { "false" }).await {
        return failed(e);
    }
    if on {
        state.screen.helper.start().await;
    } else {
        super::screen_tools::stop_all(&state, "switched_off").await;
    }
    get_screen(State(state)).await
}

/// `POST /api/screen/check`
pub async fn check(State(state): State<AppState>) -> Response {
    if availability(&state).await.available {
        if state.screen.helper.view().state == HelperState::Failed && enabled(&state).await {
            state.screen.helper.start().await;
        }
        state.screen.check().await;
    }
    get_screen(State(state)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopBody {
    agent_id: String,
}

/// `POST /api/screen/stop {agent_id}`. Works whatever the switches say: Stop always stops.
pub async fn stop(State(state): State<AppState>, body: Result<Json<StopBody>, axum::extract::rejection::JsonRejection>) -> Response {
    let Ok(Json(StopBody { agent_id })) = body else {
        return error(StatusCode::BAD_REQUEST, "send {\"agent_id\": \"…\"}");
    };
    if let Err(r) = known_bot(&state, &agent_id).await {
        return r;
    }
    let (stopped, cleared) = super::screen_tools::stop(&state, &agent_id, "stopped").await;
    Json(json!({"ok": true, "stopped": stopped, "cleared_grants": cleared})).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneBody {
    pane: String,
}

/// `POST /api/screen/open-settings {pane}`
pub async fn open_settings(State(state): State<AppState>, body: Result<Json<PaneBody>, axum::extract::rejection::JsonRejection>) -> Response {
    let Some(url) = body.ok().and_then(|Json(b)| screen::settings_url(&b.pane)) else {
        return error(StatusCode::BAD_REQUEST, "send {\"pane\": \"accessibility\"} or {\"pane\": \"screen_recording\"}");
    };
    if !availability(&state).await.available {
        return error(StatusCode::CONFLICT, "System Settings opens only on a Mac where bots use this computer.");
    }
    match tokio::process::Command::new("/usr/bin/open").arg(url).status().await {
        Ok(s) if s.success() => Json(json!({"ok": true})).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "System Settings didn't open"),
    }
}

#[allow(clippy::result_large_err)]
async fn known_bot(state: &AppState, id: &str) -> Result<(), Response> {
    match state.db.space_of_kwant(id).await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(error(StatusCode::NOT_FOUND, "no such bot")),
        Err(e) => Err(failed(e)),
    }
}

async fn bot_view(state: &AppState, id: &str) -> Response {
    match state.db.screen_bot_on(id).await {
        Ok(on) => Json(json!({"agent_id": id, "screen_enabled": on})).into_response(),
        Err(e) => failed(e),
    }
}

/// `GET /api/kwants/:id/screen` → `{agent_id, screen_enabled}`
pub async fn get_bot(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    if let Err(r) = known_bot(&state, &id).await {
        return r;
    }
    bot_view(&state, &id).await
}

/// `PUT /api/kwants/:id/screen {enabled}`
pub async fn put_bot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<EnabledBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if let Err(r) = known_bot(&state, &id).await {
        return r;
    }
    let Ok(Json(EnabledBody { enabled: on })) = body else {
        return error(StatusCode::BAD_REQUEST, SEND_ENABLED);
    };
    if let Err(e) = state.db.set_screen_bot(&id, on).await {
        return failed(e);
    }
    if !on {
        super::screen_tools::stop(&state, &id, "switched_off").await;
    }
    bot_view(&state, &id).await
}
