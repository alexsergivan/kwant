//! kwant Life sources and Tell (S4, spec §5 / §2.6). Person only (`auth::person_only`): a source's
//! link or password is a secret, and Tell confirms facts in the person's name.
//!
//! - `GET /api/life/sources`: `{sources: [{id, kind, label, enabled, last_sync_at, last_status, last_error, created_at,
//!   seen: {events, trips, birthdays}, sends, meta[, bots: {offered, on}]}]}` (never the link,
//!   password, etag or config). `bots` is on Composio sources: whether "My bots may use it too"
//!   is offered (never on kwant Cloud) and on.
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
//! - `PUT /api/life/sources/:id/bots` `{on[, done]}`: "My bots may use it too" (onboarding spec
//!   §7, [`crate::life::grant`]), on the bots' own Composio only. 200 `{state, on, url,
//!   created_by_life, message}`: `state` is `on` (confirmed and saved), `waiting` (the bots'
//!   sign-in isn't finished: `url` is the link to open, or null when one is open already; ask
//!   again with `{on: true, done: true}`) or `off`. `on` is true only for a saved grant. Failed:
//!   `{state: "failed", on, code, error, message}`, where `code` is the reason, `error` and
//!   `message` the sentence, and `on` what is saved now (null when kwant can't tell). 409
//!   `bots_need_composio` when the bots have no Composio of their own, 409 `not_signed_in` for a
//!   `done` with no link waiting, 404 `not_offered` on kwant Cloud, 502 `try_again` when Composio
//!   can't be asked (the grant stays as it was).
//! - `POST /api/life/tell` `{text}`: `{signals: [{signal_id, moment_id}]}`.
//!
//! `?space=` (or the body's `space_id`) picks the space; none is the default space. A locked
//! vault answers 423 `vault_locked`.

use super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::grant::{self, GrantError};
use crate::life::sources::{self, Kind, NewSource, SourceError, TellError};
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/sources", post(add).get(list))
        .route("/api/life/sources/:id", delete(remove).patch(change))
        .route("/api/life/sources/:id/sync", post(sync_now))
        .route("/api/life/sources/:id/bots", put(bots))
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
        SourceError::TooMany | SourceError::AlreadyAdded | SourceError::NotConnected | SourceError::NeedsKey(_) | SourceError::Sending => {
            StatusCode::CONFLICT
        }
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
    let granted = match state.db.life_granted_sources(space.as_str()).await {
        Ok(g) => g,
        Err(e) => return source_err(e.into()),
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
                if Kind::parse(&row.kind).is_some_and(|k| k.is_composio()) {
                    v["bots"] = json!({"offered": grant::offered(&state, &row.kind), "on": granted.contains(&row.id)});
                }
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
struct BotsBody {
    on: bool,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    space_id: Option<String>,
}

/// Why the grant failed: status, reason and sentence.
fn grant_failure(e: &GrantError) -> (StatusCode, &'static str, String) {
    match e {
        GrantError::NotOffered => (StatusCode::NOT_FOUND, "not_offered", "Your bots use their own apps on kwant Cloud.".into()),
        GrantError::NotFound => (StatusCode::NOT_FOUND, SourceError::NotFound.code(), SourceError::NotFound.message()),
        GrantError::NotComposio => {
            (StatusCode::BAD_REQUEST, "not_composio", "Only an app connected through Composio can be given to your bots.".into())
        }
        GrantError::BotsNeedComposio => (StatusCode::CONFLICT, "bots_need_composio", grant::NEED_COMPOSIO.into()),
        GrantError::Clash(c) => (StatusCode::UNPROCESSABLE_ENTITY, c.code(), c.message().into()),
        GrantError::NoUser => (
            StatusCode::CONFLICT,
            "switch",
            "Your bots' Composio setup doesn't say which Composio user its apps belong to. Switch to the one-key setup in Plugins & MCPs.".into(),
        ),
        GrantError::NotSignedIn => (StatusCode::CONFLICT, "not_signed_in", "That sign-in link ran out. Turn it on again for a new one.".into()),
        GrantError::Composio(c) => (if c.is_key() { StatusCode::CONFLICT } else { StatusCode::BAD_GATEWAY }, c.action(), c.message()),
        GrantError::Db => (StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on kwant's side. Try again.".into()),
    }
}

/// The failed answer: the reason as `code`, and what is saved now as `on`, so a failed turn-off
/// still reads as on.
async fn grant_failed(state: &AppState, space: &SpaceId, id: &str, e: GrantError) -> Response {
    let on = match state.db.life_grant(space.as_str(), id).await {
        Ok(g) => Some(g.is_some()),
        Err(e) => {
            tracing::warn!("life grant: {e}");
            None
        }
    };
    let (status, code, message) = grant_failure(&e);
    (status, Json(json!({"state": "failed", "on": on, "code": code, "error": message, "message": message}))).into_response()
}

/// `PUT /api/life/sources/:id/bots`: see the module docs.
async fn bots(State(state): State<AppState>, RawQuery(raw): RawQuery, Path(id): Path<String>, Json(body): Json<BotsBody>) -> Response {
    let space = match space_of(&state, body.space_id.as_deref(), raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let turned = if body.on {
        if let Err(r) = super::spaces::ensure_active(&state, &space).await {
            return r;
        }
        grant::turn_on(&state, &space, &id, body.done).await
    } else {
        grant::turn_off(&state, &space, &id).await
    };
    match turned {
        Ok(t) => Json(json!({"state": t.state(), "on": t.on, "url": t.url, "created_by_life": t.created_by_life, "message": t.message})).into_response(),
        Err(e) => grant_failed(&state, &space, &id, e).await,
    }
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
