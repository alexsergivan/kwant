//! kwant Life prep runner routes (spec §6, slice S7). Every path is person-only in `auth::guard`
//! (a bot's turn token gets 403), and every route is 404 `life_off` while the space has Life off.
//!
//! - `GET  /api/life/moments/:id/event.ics?space=` → the calendar file, once the person said yes
//!   and the `calendar.add` step ran (404 before that)
//! - `POST /api/life/receipts/:id/undo?space=`     → the card and `undone: true`, 409 `newer`, 422 `not_undoable`
//! - `POST /api/life/moments/:id/undo-all?space=`  → the card and `results: [{receipt_id, outcome, message?}]`
//!
//! The card, accept and the other actions are in [`super::life::today_routes`].

use super::life::today_routes::{card_json, changed};
use super::spaces::Scope;
use super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::deps::Deps;
use crate::life::runner::{self, Undo};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

const REFUSAL: &str = "only the person undoes what kwant did or reads their calendar file";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/moments/:id/event.ics", get(event_ics))
        .route("/api/life/receipts/:id/undo", post(undo))
        .route("/api/life/moments/:id/undo-all", post(undo_all))
}

pub(in crate::server) fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": message.into(), "code": code}))).into_response()
}

pub(in crate::server) fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!("kwant Life: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong in kwant Life.")
}

/// Ids are kwant's own (`lmom_…`, `lrcpt_…`): anything else is not found before any query.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The runner's helpers on this server: the one place that names them, for everything that runs a
/// Life step.
pub fn deps(state: &AppState) -> Deps {
    Deps {
        data: crate::life::data::server_data(state),
        reader: crate::life::reader::server_reader(state),
        pockets: crate::life::pockets::server_pockets(state),
    }
}

/// The refusal for a request this space can't make (Life off, an id that isn't kwant's), or `None`.
pub(in crate::server) async fn gate(state: &AppState, space: &SpaceId, id: &str) -> Option<Response> {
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

async fn event_ics(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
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

/// The Moment's new card with `key` added. A Moment that is gone by now answers `key` alone: the
/// undo itself still happened.
async fn with_card(state: &AppState, space: &SpaceId, moment_id: &str, key: &str, value: Value) -> Response {
    match card_json(state, space, moment_id, false).await {
        Ok(card) => {
            let mut out = card.unwrap_or_else(|| json!({}));
            out[key] = value;
            Json(out).into_response()
        }
        Err(e) => internal(e),
    }
}

/// Says that an undo changed this Moment's card.
async fn undone(state: &AppState, space: &SpaceId, moment_id: &str) {
    match state.db.life_moment(space, moment_id).await {
        Ok(Some(m)) => changed(state, space, moment_id, &m.state),
        Ok(None) => {}
        Err(e) => tracing::warn!("kwant Life: {e}"),
    }
}

async fn undo(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    if let Some(r) = gate(&state, &space, &id).await {
        return r;
    }
    let moment_id = match state.db.life_receipt(&space, &id).await {
        Ok(Some(r)) => r.moment_id,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "There's no such change here."),
        Err(e) => return internal(e),
    };
    match runner::undo_receipt(&state.db, &deps(&state), &space, &id, crate::clock::now()).await {
        Ok(u @ (Undo::Undone | Undo::AlreadyUndone)) => {
            if u == Undo::Undone {
                undone(&state, &space, &moment_id).await;
            }
            with_card(&state, &space, &moment_id, "undone", json!(true)).await
        }
        Ok(Undo::Newer) => error(StatusCode::CONFLICT, "newer", "Something newer changed this. Undo that first."),
        Ok(Undo::NotUndoable(m)) => error(StatusCode::UNPROCESSABLE_ENTITY, "not_undoable", m),
        Ok(Undo::Failed(m)) => error(StatusCode::BAD_GATEWAY, "undo_failed", m),
        Ok(Undo::Missing) => error(StatusCode::NOT_FOUND, "not_found", "There's no such change here."),
        Err(e) => internal(e),
    }
}

async fn undo_all(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    if let Some(r) = gate(&state, &space, &id).await {
        return r;
    }
    match state.db.life_moment(&space, &id).await {
        Ok(Some(_)) => {}
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "There's no such Moment here."),
        Err(e) => return internal(e),
    }
    match runner::undo_all(&state.db, &deps(&state), &space, &id, crate::clock::now()).await {
        Ok(results) => {
            if results.iter().any(|(_, u)| *u == Undo::Undone) {
                undone(&state, &space, &id).await;
            }
            let results: Vec<Value> = results.iter().map(|(rid, u)| undo_view(rid, u)).collect();
            with_card(&state, &space, &id, "results", json!(results)).await
        }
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
