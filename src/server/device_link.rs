//! mac-link: the socket a Mac connects to, and the person's routes for what it shares. Contract:
//! docs/device-link.md. Every route here is person-only (`auth::person_only`).

use super::auth;
use super::mcp_routes::db_err;
use super::AppState;
use crate::db::device_links::DeviceCall;
use crate::device_link::{proto, DeviceStatus};
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{ConnectInfo, Path, Query, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

type ApiError = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, message: &str, code: &str) -> Response {
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}

fn err(status: StatusCode, message: &str) -> ApiError {
    (status, Json(json!({ "error": message })))
}

/// Refuses a change to a server shared from a Mac that the signed-in person didn't ask for.
pub(super) fn only_signed_in(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    if auth::is_signed_in(state, headers) {
        return Ok(());
    }
    let why = "only you can change what your Mac shares: sign in to kwant first";
    Err((StatusCode::FORBIDDEN, Json(json!({ "error": why, "person_only": true, "code": "person_only" }))))
}

/// `GET /api/device-link/ws`: a Mac links. Stricter than the other person-only routes, also from
/// this computer: only the cookie of a live sign-in opens it, never the API token or a bot's, so
/// signing that Mac out always ends it. No web page can (it would send `Origin`), and nothing
/// crosses a network in clear.
pub async fn connect(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if headers.contains_key(header::ORIGIN) {
        return refuse(StatusCode::FORBIDDEN, "not for web pages", "origin");
    }
    let Some(session_id) = auth::cookie_token(&headers).and_then(|c| state.api_token.signin.session_id(c)) else {
        return refuse(StatusCode::UNAUTHORIZED, "sign in first", "session_required");
    };
    if !auth::is_https(&headers) && !auth::is_local(&headers, auth::peer_ip(&peer)) {
        return refuse(StatusCode::FORBIDDEN, "needs https", "https_required");
    }
    let links = state.device_links.clone();
    if !links.may_try(&session_id) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many tries; wait a minute", "too_many_tries");
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(e) => return e.into_response(),
    };
    let Some(slot) = links.slot() else {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many Macs are linked", "too_many_links");
    };
    upgrade
        .protocols([proto::SUBPROTOCOL])
        .max_message_size(proto::MAX_SOCKET_MESSAGE_BYTES)
        .max_frame_size(proto::MAX_SOCKET_MESSAGE_BYTES)
        .on_upgrade(move |socket| links.serve(socket, session_id, slot))
}

/// `GET /api/device-link/devices`: every linked Mac with what it shares.
pub async fn devices(State(state): State<AppState>) -> Result<Json<Vec<DeviceStatus>>, ApiError> {
    state.device_links.devices().await.map(Json).map_err(db_err)
}

/// `DELETE /api/device-link/devices/:id`: forgets a Mac and everything it shared. It stays signed in.
pub async fn remove_device(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    only_signed_in(&state, &headers)?;
    match state.device_links.remove_device(&id).await.map_err(db_err)? {
        true => Ok(Json(json!({ "status": "removed" }))),
        false => Err(err(StatusCode::NOT_FOUND, "no such Mac")),
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Approval {
    Ask,
    Bot,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareChange {
    #[serde(default)]
    approval: Option<Approval>,
    #[serde(default)]
    space_id: Option<String>,
}

/// `PUT /api/device-link/shares/:server_id` `{approval?: "ask"|"bot", space_id?}`. Another space
/// comes first: it sets the server back to asking, and an `approval` sent with it is for there.
pub async fn update_share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<ShareChange>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    only_signed_in(&state, &headers)?;
    let Json(change) = body.map_err(|_| err(StatusCode::BAD_REQUEST, "send approval (\"ask\" or \"bot\") or space_id"))?;
    if change.approval.is_none() && change.space_id.is_none() {
        return Err(err(StatusCode::BAD_REQUEST, "send approval (\"ask\" or \"bot\") or space_id"));
    }
    let missing = || err(StatusCode::NOT_FOUND, "no such shared server");
    if state.db.device_share(&id).await.map_err(db_err)?.is_none() {
        return Err(missing());
    }
    let links = &state.device_links;
    if let Some(space) = &change.space_id {
        let open = state.db.spaces_open_to_shares().await.map_err(db_err)?;
        if !open.iter().any(|(id, _)| id == space) {
            return Err(err(StatusCode::BAD_REQUEST, "no such space"));
        }
        if !links.set_space(&id, space).await.map_err(db_err)? {
            return Err(missing());
        }
    }
    if let Some(approval) = change.approval {
        let word = match approval {
            Approval::Ask => "ask",
            Approval::Bot => "bot",
        };
        if !links.set_approval(&id, word).await.map_err(db_err)? {
            return Err(missing());
        }
    }
    let share = state.db.device_share(&id).await.map_err(db_err)?.ok_or_else(missing)?;
    Ok(Json(json!({ "server_id": share.server_id, "name": share.name, "space_id": share.space_id, "approval": share.approval })))
}

#[derive(Debug, Deserialize)]
pub struct CallsOf {
    server_id: Option<String>,
}

/// `GET /api/device-link/calls?server_id=`: the last 100 calls of a shared server, or of all.
pub async fn calls(State(state): State<AppState>, Query(q): Query<CallsOf>) -> Result<Json<Vec<DeviceCall>>, ApiError> {
    state.db.list_device_calls(q.server_id.as_deref()).await.map(Json).map_err(db_err)
}
