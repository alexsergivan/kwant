//! kwant Life prep runner routes (spec §6, slice S7). Every path is person-only in `auth::guard`
//! (a bot's turn token gets 403), and every route is 404 `life_off` while the space has Life off.
//!
//! - `GET  /api/life/moments/:id/event.ics?space=` → the calendar file, once the person said yes
//!   and the `calendar.add` step ran (404 before that)
//! - `POST /api/life/receipts/:id/undo?space=`     → `{undone: true}`, 409 `newer`, 422 `not_undoable`
//! - `POST /api/life/moments/:id/undo-all?space=`  → `{results: [{receipt_id, outcome, message?}]}`
//!
//! The card and accept routes are S9's; they call [`crate::life::runner`] the same way.

use super::spaces::Scope;
use super::AppState;
use crate::life::deps::Deps;
use crate::life::runner::{self, Undo};
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/moments/:id/event.ics", get(event_ics))
        .route("/api/life/receipts/:id/undo", post(undo))
        .route("/api/life/moments/:id/undo-all", post(undo_all))
}

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": message.into(), "code": code}))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!("kwant Life: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong in kwant Life.")
}

/// Ids are kwant's own (`lmom_…`, `lrcpt_…`): anything else is not found before any query.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The runner's helpers outside kwant. Until S5/S8 and the pocket wiring land, each fails plainly.
fn deps() -> Deps {
    Deps::not_yet()
}

/// The refusal for a request this space can't make (Life off, an id that isn't kwant's), or `None`.
async fn gate(state: &AppState, space: &crate::db::spaces::SpaceId, id: &str) -> Option<Response> {
    match state.db.life_space_on(space).await {
        Ok(true) => {}
        Ok(false) => return Some(error(StatusCode::NOT_FOUND, "life_off", "kwant Life is off in this space.")),
        Err(e) => return Some(internal(e)),
    }
    if !valid_id(id) {
        return Some(error(StatusCode::NOT_FOUND, "not_found", "There's nothing here."));
    }
    None
}

async fn event_ics(State(state): State<AppState>, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = gate(&state, &space, &id).await {
        return r;
    }
    match runner::event_ics(&state.db, &space, &id, crate::clock::now()).await {
        Ok(Some(body)) => (
            [
                (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
                (header::CONTENT_DISPOSITION, "attachment; filename=\"kwant-event.ics\""),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "not_found", "There's no calendar item for this yet."),
        Err(e) => internal(e),
    }
}

fn undo_view(receipt_id: &str, u: &Undo) -> Value {
    let (outcome, message) = match u {
        Undo::Undone => ("undone", None),
        Undo::AlreadyUndone => ("already_undone", None),
        Undo::NotUndoable(m) => ("not_undoable", Some(m.clone())),
        Undo::Newer => ("newer", Some("Something newer changed this. Undo that first.".to_string())),
        Undo::Failed(m) => ("failed", Some(m.clone())),
        Undo::Missing => ("missing", None),
    };
    json!({"receipt_id": receipt_id, "outcome": outcome, "message": message})
}

async fn undo(State(state): State<AppState>, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = gate(&state, &space, &id).await {
        return r;
    }
    match runner::undo_receipt(&state.db, &deps(), &space, &id, crate::clock::now()).await {
        Ok(Undo::Undone | Undo::AlreadyUndone) => Json(json!({"undone": true})).into_response(),
        Ok(Undo::Newer) => error(StatusCode::CONFLICT, "newer", "Something newer changed this. Undo that first."),
        Ok(Undo::NotUndoable(m)) => error(StatusCode::UNPROCESSABLE_ENTITY, "not_undoable", m),
        Ok(Undo::Failed(m)) => error(StatusCode::BAD_GATEWAY, "undo_failed", m),
        Ok(Undo::Missing) => error(StatusCode::NOT_FOUND, "not_found", "There's no such change here."),
        Err(e) => internal(e),
    }
}

async fn undo_all(State(state): State<AppState>, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Some(r) = gate(&state, &space, &id).await {
        return r;
    }
    match state.db.life_moment(&space, &id).await {
        Ok(Some(_)) => {}
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "There's no such Moment here."),
        Err(e) => return internal(e),
    }
    match runner::undo_all(&state.db, &deps(), &space, &id, crate::clock::now()).await {
        Ok(results) => Json(json!({"results": results.iter().map(|(rid, u)| undo_view(rid, u)).collect::<Vec<_>>()})).into_response(),
        Err(e) => internal(e),
    }
}

#[cfg(test)]
mod tests {
    use super::valid_id;

    #[test]
    fn ids_are_kwant_shaped() {
        assert!(valid_id("lmom_0a1b2c"));
        assert!(valid_id("lrcpt_9f-x"));
        assert!(!valid_id(""));
        assert!(!valid_id("../etc/passwd"));
        assert!(!valid_id("LMOM_A"));
        assert!(!valid_id(&"a".repeat(65)));
    }
}
