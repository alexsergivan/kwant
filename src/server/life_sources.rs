//! kwant Life sources and Tell (S4, spec §5 / §2.6). Person only (`auth::person_only`): a source's
//! link or password is a secret, and Tell confirms facts in the person's name.
//!
//! - `GET /api/life/sources`: `{sources: [{id, kind, label, enabled, last_sync_at, last_status, last_error, created_at}]}`
//!   (never the link, password or etag).
//! - `POST /api/life/sources`: [`NewSource`]; the link is checked with `public_only` before
//!   anything is saved (422 `url_refused`). A link or a password goes to the password store, so
//!   the built-in store's rule comes first: 409 `{error, needs_bitwarden: true, can_accept: true}`
//!   (`passwords::refuse_local_save`), and `accept_risk: true` is the person's yes.
//! - `DELETE /api/life/sources/:id`: the secret, then the row; the signals stay until Forget.
//! - `POST /api/life/sources/:id/sync`: syncs now, `{status, signals, error}`.
//! - `POST /api/life/tell` `{text}`: `{signals: [{signal_id, moment_id}]}`.
//!
//! `?space=` (or the body's `space_id`) picks the space; none is the default space. A locked
//! vault answers 423 `vault_locked`.

use super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::sources::{self, NewSource, SourceError, TellError};
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/sources", post(add).get(list))
        .route("/api/life/sources/:id", delete(remove))
        .route("/api/life/sources/:id/sync", post(sync_now))
        .route("/api/life/tell", post(tell))
}

fn err(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": code, "message": message.into()}))).into_response()
}

fn source_err(e: SourceError) -> Response {
    let status = match e {
        SourceError::BadKind | SourceError::BadConfig(_) => StatusCode::BAD_REQUEST,
        SourceError::Refused(_) => StatusCode::UNPROCESSABLE_ENTITY,
        SourceError::TooMany | SourceError::AlreadyAdded => StatusCode::CONFLICT,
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
        Ok(rows) => Json(json!({"sources": rows})).into_response(),
        Err(e) => source_err(e.into()),
    }
}

#[derive(Debug, Deserialize)]
struct AddBody {
    #[serde(default)]
    space_id: Option<String>,
    /// The person accepts the built-in password store's risk (`passwords::accept_risk`).
    #[serde(default)]
    accept_risk: bool,
    #[serde(flatten)]
    source: serde_json::Map<String, serde_json::Value>,
}

async fn add(State(state): State<AppState>, headers: HeaderMap, RawQuery(raw): RawQuery, Json(body): Json<AddBody>) -> Response {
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
    // Before the link's name is looked up, so a refused save asks nobody outside
    if req.saves_a_secret() {
        if let Err(r) = super::passwords::accept_risk(&state, &headers, body.accept_risk).await {
            return r;
        }
        if let Some(r) = super::passwords::refuse_local_save(&state).await {
            return r;
        }
    }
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
    match sources::delete(&state, &space, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => source_err(e),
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
    let s = sources::sync(&state, &row).await;
    Json(json!({"status": s.status, "signals": s.signals, "error": s.error})).into_response()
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
