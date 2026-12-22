//! "Open my kwant" (kwant Cloud A1): someone signed in at kwant.si is sent here with a ticket and gets
//! a normal session, without a token. The ticket is `kh1.<payload>.<signature>`: base64url JSON
//! ([`Claims`]) and the Ed25519 signature over `kh1.<payload>`. It names this kwant's own host, lives
//! about a minute and works once. docs/llm-profiles.md has the format; the control plane makes it.
//!
//! Only with `KWNT_CLOUD_HANDOFF_PUBKEY` set; a kwant you run yourself answers 404. Nothing here logs
//! a ticket or says why one was refused.

use super::auth::{peer_ip, with_session_cookie};
use super::signin::{self, Via};
use super::AppState;
use crate::db::DbError;
use axum::{
    extract::{ConnectInfo, RawQuery, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD, engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;

/// The person's switch, "on" (the default) or "off".
pub const SETTING: &str = "allow_account_signin";

const PREFIX: &str = "kh1.";
const MAX_TICKET: usize = 1024;
const MAX_LIFE_SECS: i64 = 60;
/// How far the two clocks may be apart.
const LEEWAY_SECS: i64 = 5;

/// All four, and nothing else: a ticket with a field this version doesn't know (a role, say) is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claims {
    tenant_id: String,
    aud: String,
    exp: i64,
    jti: String,
}

/// The ticket's `jti` when it is signed with `key`, for `host`, and `now` (unix seconds) is within its
/// minute. Whether it was used before is the caller's to check.
pub fn verify(ticket: &str, key: &[u8; 32], host: &str, now: i64) -> Option<String> {
    if ticket.len() > MAX_TICKET {
        return None;
    }
    let (signed, signature) = ticket.rsplit_once('.')?;
    let payload = signed.strip_prefix(PREFIX)?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    UnparsedPublicKey::new(&ED25519, key).verify(signed.as_bytes(), &signature).ok()?;
    let claims: Claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let in_time = claims.exp > now - LEEWAY_SECS && claims.exp <= now + MAX_LIFE_SECS + LEEWAY_SECS;
    let jti_ok = (16..=64).contains(&claims.jti.len()) && claims.jti.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (claims.aud == host && in_time && jti_ok && !claims.tenant_id.is_empty()).then_some(claims.jti)
}

/// The key and this kwant's own public host. Never the request's `Host`, which the caller picks.
fn handoff(state: &AppState) -> Option<([u8; 32], String)> {
    let key = URL_SAFE_NO_PAD.decode(state.config.cloud_handoff_pubkey.as_deref()?).ok()?;
    let base = url::Url::parse(state.api_token.public_base()?).ok()?;
    let host = match (base.host_str()?, base.port()) {
        (host, Some(port)) => format!("{host}:{port}"),
        (host, None) => host.to_string(),
    };
    Some((key.try_into().ok()?, host))
}

pub(super) fn warn_if_unusable(state: &AppState) {
    if state.config.cloud_handoff_pubkey.is_some() && handoff(state).is_none() {
        tracing::warn!("signing in from a kwant.si account is off: KWNT_CLOUD_HANDOFF_PUBKEY isn't a public key, or KWNT_ALLOWED_ORIGINS has no address");
    }
}

pub(super) async fn allowed(state: &AppState) -> Result<bool, DbError> {
    Ok(state.db.get_setting(SETTING).await?.as_deref() != Some("off"))
}

/// `GET /api/auth/cloud?t=<ticket>`: signs this browser in and goes to `/`.
pub async fn open(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<SocketAddr>>,
    method: Method,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let Some((key, host)) = handoff(&state) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found", "code": "not_found" }))).into_response();
    };
    match allowed(&state).await {
        Ok(true) => {}
        Ok(false) => return page(&state, StatusCode::FORBIDDEN, OFF),
        Err(e) => return trouble(&state, &e),
    }
    // A bot never signs in this way. A HEAD (a link preview) would use the ticket up for the person
    if method != Method::GET || super::mcp_suggest::refuse_agent_tokens(&state, &headers, "").await.is_err() {
        return page(&state, StatusCode::UNAUTHORIZED, REFUSED);
    }
    let ticket = url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()).find(|(k, _)| k == "t").map(|(_, v)| v.into_owned());
    let now = chrono::Utc::now().timestamp();
    let Some(jti) = ticket.and_then(|t| verify(&t, &key, &host, now)) else {
        return page(&state, StatusCode::UNAUTHORIZED, REFUSED);
    };
    match state.db.use_cloud_handoff(&jti, now).await {
        Ok(true) => {}
        Ok(false) => return page(&state, StatusCode::UNAUTHORIZED, REFUSED),
        Err(e) => return trouble(&state, &e),
    }
    let secret = state.api_token.signin.create_session(Via::Account, &signin::client(&headers, peer_ip(&peer)));
    let mut home = (StatusCode::SEE_OTHER, [(header::LOCATION, "/")]).into_response();
    home.headers_mut().insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    with_session_cookie(home, &secret, &headers)
}

const REFUSED: &str = "This sign-in works once, for one minute, and it can't be used any more.";
const OFF: &str = "Signing in from your kwant.si account is turned off in this kwant's settings. Turn it on from a device that is signed in.";
const TROUBLE: &str = "Something went wrong here, so you aren't signed in.";

fn trouble(state: &AppState, e: &DbError) -> Response {
    tracing::warn!("signing in from a kwant.si account failed: {e}");
    page(state, StatusCode::INTERNAL_SERVER_ERROR, TROUBLE)
}

/// Takes the ticket out of the address bar and the history.
const FORGET: &str = "history.replaceState(null,'','/api/auth/cloud')";

fn page(state: &AppState, status: StatusCode, what: &str) -> Response {
    let again = "Open your kwant from your account again";
    let account = state.config.cloud_url.as_deref().and_then(|u| url::Url::parse(u).ok()).filter(|u| matches!(u.scheme(), "http" | "https"));
    let again = match account {
        Some(url) => format!("<a href=\"{}\">{again}</a>", url.as_str().replace('&', "&amp;").replace('"', "&quot;")),
        None => again.to_string(),
    };
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>kwant</title>\
         <script>{FORGET}</script><style>:root{{color-scheme:light dark}}body{{font:1rem/1.5 system-ui;max-width:24rem;margin:20vh auto;padding:0 1rem}}</style>\
         <main><h1>You aren't signed in</h1><p>{what}</p><p>{again}.</p></main></html>"
    );
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{}'; form-action 'none'; frame-ancestors 'none'; base-uri 'none'",
        STANDARD.encode(Sha256::digest(FORGET))
    );
    let mut resp = (status, Html(body)).into_response();
    let h = resp.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Ok(csp) = HeaderValue::from_str(&csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    resp
}
