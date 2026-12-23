//! kwant Life's own Composio project (Life spec §5.1, §5.5, §5.6; slice G1e). Person only
//! (`auth::person_only`, every `/api/life/` path).
//!
//! - `PUT /api/life/composio/key {key}`: self-hosted only (404 on hosted). The key must be a
//!   project key (`ck_` → 422 `needs_project_key`), must not be one of the bots' values (422
//!   `same_as_bots`), and Composio must take it (409 `key_refused`). Then it goes to the vault
//!   (owner `kwnt-life`, name `composio-key`). The answer never echoes the key.
//! - `DELETE /api/life/composio/key`: removes it; Life's Composio sources go `reconnect`.
//! - `POST /api/life/composio/:toolkit/link?space=` → `{url}`: a sign-in link on composio.dev for
//!   Life's own Composio user. `GET /api/life/composio/:toolkit/status?space=` → `{connected}`.
//!   Without a key: 409 with `needs_key`, `needs_project_key` or `cloud_off` (hosted without
//!   `KWNT_LIFE_COMPOSIO_KEY`), and no Composio call.
//! - `GET /api/life/composio/notion/pages?space=&q=` → `{pages: [{id, title}]}`, at most 50: the
//!   Notion picker (slice G1g). One read of the month's budget; the titles are only answered,
//!   never stored. Without a key: as above.
//!
//! Errors: `{error: code, code, message}`.

use super::AppState;
use crate::db::spaces::SpaceId;
use crate::life::composio::{self as life_composio, KeySource, LifeComposioError, KEY_NAME, KEY_ORIGIN};
use crate::life::key_guard;
use crate::mcp::composio;
use crate::sandbox::credentials::{CredentialStore, StoreError};
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use zeroize::Zeroizing;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/composio/key", put(save_key).delete(remove_key))
        .route("/api/life/composio/:toolkit/link", post(link))
        .route("/api/life/composio/:toolkit/status", get(status))
        .route("/api/life/composio/:toolkit/pages", get(pages))
}

fn fail(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": code, "code": code, "message": message}))).into_response()
}

fn not_here() -> Response {
    fail(StatusCode::NOT_FOUND, "not_found", "kwant Cloud brings its own Composio project for Life.")
}

fn vault_failed(e: StoreError) -> Response {
    match e {
        StoreError::Locked => fail(StatusCode::LOCKED, "vault_locked", "Unlock your password vault, then try again."),
        other => {
            tracing::warn!("life composio: vault: {other}");
            fail(StatusCode::INTERNAL_SERVER_ERROR, "vault", "Your password vault couldn't keep the key; nothing was changed.")
        }
    }
}

fn no_key(reason: &str) -> Response {
    let message = match reason {
        "cloud_off" => "Quick connect isn't on for kwant Cloud yet. Use a calendar link, an IMAP mailbox or a file instead.",
        "needs_project_key" => "Life needs a Composio project key (it starts with ak_), not a Composio Connect key.",
        _ => "Paste your free Composio API key for Life first.",
    };
    fail(StatusCode::CONFLICT, reason, message)
}

#[derive(Deserialize)]
struct KeyBody {
    #[serde(default)]
    key: Option<String>,
}

async fn save_key(State(state): State<AppState>, Json(body): Json<KeyBody>) -> Response {
    if state.config.hosted {
        return not_here();
    }
    let key = Zeroizing::new(body.key.as_deref().map(str::trim).unwrap_or_default().to_string());
    if key.is_empty() {
        return fail(StatusCode::BAD_REQUEST, "needs_key", "Paste your free Composio API key for Life.");
    }
    if composio::key_kind(&key) != Some(composio::KeyKind::Project) {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "needs_project_key",
            "Life needs a Composio project key (it starts with ak_), not a Composio Connect key.",
        );
    }
    if let Err(clash) = key_guard::refuse_bots_key(&state, &key).await {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, clash.code(), clash.message());
    }
    if let Err(e) = state.composio_api.check_key(&key).await {
        let message = if e.is_key() { "Composio didn't accept this key. Copy it again from your Composio dashboard." } else { "Composio couldn't be reached; try again in a minute." };
        return fail(StatusCode::CONFLICT, if e.is_key() { "key_refused" } else { "unreachable" }, message);
    }
    let store: &dyn CredentialStore = state.credentials.as_ref();
    if let Err(e) = store.save(crate::life::VAULT_OWNER, KEY_ORIGIN, KEY_NAME, &key).await {
        return vault_failed(e);
    }
    tracing::info!("life composio: a key was saved");
    Json(json!({"saved": true, "key_url": composio::KEY_PAGE})).into_response()
}

async fn remove_key(State(state): State<AppState>) -> Response {
    if state.config.hosted {
        return not_here();
    }
    let store: &dyn CredentialStore = state.credentials.as_ref();
    let list = match store.list(crate::life::VAULT_OWNER).await {
        Ok(l) => l,
        Err(e) => return vault_failed(e),
    };
    let mut removed = false;
    for meta in list.into_iter().filter(|m| m.username == KEY_NAME && m.origin == KEY_ORIGIN) {
        match store.delete(crate::life::VAULT_OWNER, &meta.id).await {
            Ok(r) => removed |= r,
            Err(e) => return vault_failed(e),
        }
    }
    let _ = state.db.life_composio_sources_reconnect("Life's Composio key was removed. Paste a key, then sign in again.").await;
    Json(json!({"removed": removed})).into_response()
}

#[allow(clippy::result_large_err)]
async fn space_of(state: &AppState, query: Option<&str>) -> Result<SpaceId, Response> {
    match super::spaces::space_param(query) {
        Some(id) => super::spaces::active_space(state, &id).await,
        None => Ok(SpaceId::default_space()),
    }
}

/// The toolkit's kind, the space, Life's key and Life's user, or the answer to give.
#[allow(clippy::result_large_err)]
async fn ready(state: &AppState, toolkit: &str, query: Option<&str>) -> Result<(life_composio::KeySource, String, &'static str, crate::life::sources::Kind), Response> {
    let Some(kind) = life_composio::kind_of_toolkit(toolkit) else {
        return Err(fail(StatusCode::NOT_FOUND, "unknown_app", "Life doesn't connect that app."));
    };
    let Some(slug) = life_composio::toolkit(kind) else {
        return Err(fail(StatusCode::NOT_FOUND, "unknown_app", "Life doesn't connect that app."));
    };
    let space = space_of(state, query).await?;
    let key = life_composio::key(state).await;
    if let KeySource::None { reason } = key {
        return Err(no_key(reason));
    }
    let install = life_composio::install_id(&state.db)
        .await
        .map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on this computer."))?;
    Ok((key, life_composio::life_user(&install, space.as_str()), slug, kind))
}

fn composio_failed(e: composio::ComposioError, hosted: bool) -> Response {
    if e.is_key() && hosted {
        fail(StatusCode::CONFLICT, "key_refused", "kwant Cloud's Composio project isn't answering right now; try again later.")
    } else if e.is_key() {
        fail(StatusCode::CONFLICT, "key_refused", "Composio didn't accept Life's key. Paste a new one on the Life key sheet.")
    } else {
        fail(StatusCode::BAD_GATEWAY, "unreachable", "Composio couldn't be reached; try again in a minute.")
    }
}

async fn link(State(state): State<AppState>, Path(toolkit): Path<String>, RawQuery(raw): RawQuery) -> Response {
    let (key, user, slug, kind) = match ready(&state, &toolkit, raw.as_deref()).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Some(secret) = key.secret() else { return no_key(key.name()) };
    // A session for Life's user that can run only this kind's read list, then its sign-in link
    let session = match state.composio_api.create_tool_session(secret, &user, slug, life_composio::allowed_slugs(kind)).await {
        Ok(s) => s,
        Err(e) => return composio_failed(e, state.config.hosted),
    };
    match state.composio_api.session_link(secret, &session, slug).await {
        Ok(url) if composio::is_composio_https(&url) => Json(json!({"url": url})).into_response(),
        Ok(_) => fail(StatusCode::BAD_GATEWAY, "unreachable", "Composio didn't give a composio.dev sign-in link."),
        Err(e) => composio_failed(e, state.config.hosted),
    }
}

async fn status(State(state): State<AppState>, Path(toolkit): Path<String>, RawQuery(raw): RawQuery) -> Response {
    let (key, user, slug, _) = match ready(&state, &toolkit, raw.as_deref()).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Some(secret) = key.secret() else { return no_key(key.name()) };
    match state.composio_api.is_connected(secret, &user, slug).await {
        Ok(connected) => Json(json!({"connected": connected})).into_response(),
        Err(e) => composio_failed(e, state.config.hosted),
    }
}

/// The page picker: Notion only.
async fn pages(State(state): State<AppState>, Path(toolkit): Path<String>, RawQuery(raw): RawQuery) -> Response {
    if toolkit != "notion" {
        return fail(StatusCode::NOT_FOUND, "unknown_app", "That app has no pages to pick.");
    }
    let space = match space_of(&state, raw.as_deref()).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (key, user, _, _) = match ready(&state, &toolkit, raw.as_deref()).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Some(secret) = key.secret() else { return no_key(key.name()) };
    let q = super::life_sources::query_param(raw.as_deref(), "q");
    match crate::life::sources::notion::search_composio(&state, &space, secret, &user, &q).await {
        Ok(pages) => Json(json!({"pages": pages})).into_response(),
        Err(e @ LifeComposioError::Reconnect) => fail(StatusCode::CONFLICT, "not_connected", &e.message()),
        Err(e @ (LifeComposioError::Budget | LifeComposioError::Waiting { .. })) => fail(StatusCode::TOO_MANY_REQUESTS, "waiting", &e.message()),
        Err(e) => fail(StatusCode::BAD_GATEWAY, "unreachable", &e.message()),
    }
}
