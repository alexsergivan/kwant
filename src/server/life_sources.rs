//! kwant Life sources and Tell (S4, spec §5 / §2.6). Person only (`auth::person_only`): a source's
//! link or password is a secret, and Tell confirms facts in the person's name.
//!
//! - `GET /api/life/sources`: `{sources: [{id, kind, label, enabled, last_sync_at, last_status, last_error, created_at,
//!   seen: {events, trips, birthdays}, sends, meta}]}` (never the link, password, etag or config).
//! - `POST /api/life/sources`: [`NewSource`]; the link is checked with `public_only` before
//!   anything is saved (422 `url_refused`).
//! - `DELETE /api/life/sources/:id[?forget=true]`: the secret, Life's Composio account for a
//!   Gmail or Calendar source, then the row; the signals stay until Forget, or go now with
//!   `forget=true` ("Disconnect and forget what I learned", onboarding spec §5.6). 204, or 200
//!   `{composio_left: ["gmail"], message}` when Composio couldn't be asked to remove the sign-in.
//! - `PATCH /api/life/sources/:id {pages?, people?}`: the Notion pages Life reads (1 to 10), or
//!   whether Gmail also brings birthdays from Google contacts (off removes the ones it brought).
//! - `GET /api/life/notion/pages?source=&q=`: `{pages: [{id, title}]}` for a `notion_token`
//!   source's picker, at most 50. The titles are only answered, never stored.
//! - `POST /api/life/sources/:id/sync`: syncs now, `{status, signals, events, error}`.
//! - `POST /api/life/tell` `{text}`: `{signals: [{signal_id, moment_id}]}`.
//!
//! `?space=` (or the body's `space_id`) picks the space; none is the default space. A locked
//! vault answers 423 `vault_locked`.

use super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::sources::{self, NewSource, SourceError, TellError};
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/sources", post(add).get(list))
        .route("/api/life/sources/:id", delete(remove).patch(change))
        .route("/api/life/sources/:id/sync", post(sync_now))
        .route("/api/life/notion/pages", get(notion_pages))
        .route("/api/life/tell", post(tell))
}

fn err(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": code, "message": message.into()}))).into_response()
}

fn source_err(e: SourceError) -> Response {
    let status = match e {
        SourceError::BadKind | SourceError::BadConfig(_) => StatusCode::BAD_REQUEST,
        SourceError::Refused(_) | SourceError::NotionToken => StatusCode::UNPROCESSABLE_ENTITY,
        SourceError::TooMany | SourceError::AlreadyAdded | SourceError::NotConnected | SourceError::NeedsKey(_) => StatusCode::CONFLICT,
        SourceError::Composio | SourceError::Notion => StatusCode::BAD_GATEWAY,
        SourceError::VaultLocked => StatusCode::LOCKED,
        SourceError::NotFound => StatusCode::NOT_FOUND,
        SourceError::Vault | SourceError::Db => StatusCode::INTERNAL_SERVER_ERROR,
    };
    err(status, e.code(), e.message())
}

#[allow(clippy::result_large_err)]
async fn space_of(state: &AppState, body_space: Option<&str>, query: Option<&str>) -> Result<SpaceId, Response> {
    match body_space.map(str::to_string).or_else(|| super::spaces::space_param(query)) {
        Some(id) => super::spaces::active_space(state, &id).await,
        None => Ok(SpaceId::default_space()),
    }
}

async fn list(State(state): State<AppState>, RawQuery(raw): RawQuery) -> Response {
    let space = match space_of(&state, None, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match state.db.life_sources(space.as_str()).await {
        Ok(rows) => {
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let seen = match state.db.life_source_seen(space.as_str(), &row.id).await {
                    Ok(s) => s,
                    Err(e) => return source_err(e.into()),
                };
                let mut v = json!(row);
                v["seen"] = json!(seen);
                v["sends"] = json!(sources::tile_sends(&row.kind));
                v["meta"] = json!(sources::tile_meta(&row.kind));
                out.push(v);
            }
            Json(json!({"sources": out})).into_response()
        }
        Err(e) => source_err(e.into()),
    }
}

/// `forget=true` (or `1`) in the query.
fn forget_param(query: Option<&str>) -> bool {
    query.unwrap_or_default().split('&').any(|p| matches!(p, "forget=true" | "forget=1"))
}

#[derive(Debug, Deserialize)]
struct AddBody {
    #[serde(default)]
    space_id: Option<String>,
    #[serde(flatten)]
    source: serde_json::Map<String, serde_json::Value>,
}

async fn add(State(state): State<AppState>, RawQuery(raw): RawQuery, Json(body): Json<AddBody>) -> Response {
    let space = match space_of(&state, body.space_id.as_deref(), raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(r) = super::spaces::ensure_active(&state, &space).await {
        return r;
    }
    let req: NewSource = match serde_json::from_value(serde_json::Value::Object(body.source)) {
        Ok(r) => r,
        Err(_) => return source_err(SourceError::BadConfig("kwant didn't understand this source.".into())),
    };
    match sources::add(&state, &space, req).await {
        Ok(row) => (StatusCode::CREATED, Json(json!(row))).into_response(),
        Err(e) => source_err(e),
    }
}

async fn remove(State(state): State<AppState>, RawQuery(raw): RawQuery, Path(id): Path<String>) -> Response {
    let space = match space_of(&state, None, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match sources::delete(&state, &space, &id, forget_param(raw.as_deref())).await {
        Ok(removed) => match removed.message() {
            None => StatusCode::NO_CONTENT.into_response(),
            Some(message) => Json(json!({"composio_left": removed.composio_left, "message": message})).into_response(),
        },
        Err(e) => source_err(e),
    }
}

async fn change(State(state): State<AppState>, RawQuery(raw): RawQuery, Path(id): Path<String>, Json(body): Json<sources::Change>) -> Response {
    let space = match space_of(&state, None, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match sources::change(&state, &space, &id, body).await {
        Ok(row) => Json(json!(row)).into_response(),
        Err(e) => source_err(e),
    }
}

/// A named query parameter, decoded; empty when it isn't there.
pub(super) fn query_param(query: Option<&str>, name: &str) -> String {
    url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()).find(|(k, _)| k == name).map(|(_, v)| v.into_owned()).unwrap_or_default()
}

async fn notion_pages(State(state): State<AppState>, RawQuery(raw): RawQuery) -> Response {
    let space = match space_of(&state, None, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let row = match state.db.life_source(space.as_str(), &query_param(raw.as_deref(), "source")).await {
        Ok(Some(r)) if r.kind == "notion_token" => r,
        Ok(_) => return source_err(SourceError::NotFound),
        Err(e) => return source_err(e.into()),
    };
    let token = match sources::secret_of(&state, &row.id).await {
        Ok(Some(t)) => t,
        Ok(None) => return source_err(SourceError::NotionToken),
        Err(e) => return source_err(e),
    };
    match sources::notion::search_token(&state.notion_api, &token, &query_param(raw.as_deref(), "q")).await {
        Ok(pages) => Json(json!({"pages": pages})).into_response(),
        Err(e) => source_err(sources::notion_err(e)),
    }
}

async fn sync_now(State(state): State<AppState>, RawQuery(raw): RawQuery, Path(id): Path<String>) -> Response {
    let space = match space_of(&state, None, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let row = match state.db.life_source(space.as_str(), &id).await {
        Ok(Some(r)) if r.kind != "chat" => r,
        Ok(_) => return source_err(SourceError::NotFound),
        Err(e) => return source_err(e.into()),
    };
    // The person's "Sync now" keeps background reads: person reads have no daily cap of their own
    let s = sources::sync(&state, &row, &sources::SyncCtx::background()).await;
    Json(json!({"status": s.status, "signals": s.signals, "events": s.events, "error": s.error})).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TellBody {
    text: String,
    #[serde(default)]
    space_id: Option<String>,
}

async fn tell(State(state): State<AppState>, RawQuery(raw): RawQuery, Json(body): Json<TellBody>) -> Response {
    let space = match space_of(&state, body.space_id.as_deref(), raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(r) = super::spaces::ensure_active(&state, &space).await {
        return r;
    }
    let reader = crate::life::reader::server_reader(&state);
    match sources::tell(&state, &space, &body.text, reader.as_ref()).await {
        Ok(found) => Json(json!({
            "signals": found.iter().map(|i| json!({"signal_id": i.signal_id, "moment_id": i.moment_id})).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(TellError::Empty) => err(StatusCode::BAD_REQUEST, "empty", "Tell kwant what's coming."),
        Err(TellError::TooLong) => err(StatusCode::PAYLOAD_TOO_LARGE, "too_long", format!("Keep it under {} characters.", sources::MAX_TELL_CHARS)),
        Err(TellError::Read(e)) => err(StatusCode::SERVICE_UNAVAILABLE, "read_later", e.line()),
        Err(TellError::Db) => err(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on kwant's side. Try again."),
    }
}
