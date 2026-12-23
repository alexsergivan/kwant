//! "Open my kwant" (kwant Cloud A1): someone signed in at kwant.si is sent here with a ticket and gets
//! a normal session, without a token. The ticket is `kh1.<payload>.<signature>`: base64url JSON
//! ([`Claims`]) and the Ed25519 signature over `kh1.<payload>`. It names this kwant's own host, lives
//! about a minute and works once. docs/llm-profiles.md has the format; the control plane makes it.
//!
//! Only with `KWNT_CLOUD_HANDOFF_PUBKEY` set; a kwant you run yourself answers 404. Nothing here logs
//! a ticket or says why one was refused.

use super::auth::{cookie_token, peer_ip, with_session_cookie};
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

/// `GET /api/auth/cloud?t=<ticket>`: signs this browser in and goes to `/`. One that is signed in already
/// keeps its session, so opening kwant this way every day stays one entry in the list of devices.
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
    let to_home = [(header::LOCATION, "/"), (header::REFERRER_POLICY, "no-referrer"), (header::CACHE_CONTROL, "no-store")];
    let home = (StatusCode::SEE_OTHER, to_home).into_response();
    let sessions = &state.api_token.signin;
    if cookie_token(&headers).is_some_and(|c| sessions.session_ok(c)) {
        return home;
    }
    let secret = sessions.create_session(Via::Account, &signin::client(&headers, peer_ip(&peer)));
    with_session_cookie(home, &secret, &headers)
}

/// What a page says when nobody is signed in. Its button leads to the account, or to `button`.
struct Words {
    heading: &'static str,
    line: &'static str,
    button: Option<(&'static str, &'static str)>,
}

const REFUSED: Words = Words {
    heading: "This link doesn’t work any more",
    line: "It works once, for one minute. Go back to your account and press “Open my kwant” again.",
    button: None,
};
/// Never back to the account: that only leads here again.
const OFF: Words = Words {
    heading: "You can’t open this kwant from your account",
    line: "That’s turned off in this kwant’s settings. You can still sign in here another way.",
    button: Some(("/", "Sign in another way")),
};
const TROUBLE: Words = Words {
    heading: "That didn’t work",
    line: "Something went wrong on our side. Go back to your account and try again in a minute.",
    button: None,
};

fn trouble(state: &AppState, e: &DbError) -> Response {
    tracing::warn!("signing in from a kwant.si account failed: {e}");
    page(state, StatusCode::INTERNAL_SERVER_ERROR, TROUBLE)
}

/// Takes the ticket out of the address bar and the history.
const FORGET: &str = "history.replaceState(null,'','/api/auth/cloud')";

const STYLE: &str = ":root{color-scheme:dark}\
body{margin:0;background:#0d0a1f;color:#ddd5ff;font:1rem/1.6 system-ui,sans-serif}\
main{max-width:32.5rem;margin:0 auto;padding:3.5rem 1rem}\
h1{margin:0;color:#f4f1ff;font-size:1.875rem;line-height:1.15;text-wrap:balance}\
p{margin:.875rem 0 0;font-size:1.1875rem}\
a{display:inline-flex;align-items:center;min-height:3rem;margin-top:1.5rem;padding:0 1.25rem;border:1px solid #8a72ec;color:#f4f1ff;font-weight:600;text-decoration:none}\
a:hover{background:#1a133e;border-color:#b8a9fb}\
a:focus-visible{outline:2px solid #ffd23f;outline-offset:3px}";

fn page(state: &AppState, status: StatusCode, words: Words) -> Response {
    let Words { heading, line, button } = words;
    let account = state.config.cloud_url.as_deref().and_then(|u| url::Url::parse(u).ok()).filter(|u| matches!(u.scheme(), "http" | "https"));
    let account = account.map(|url| (url.as_str().replace('&', "&amp;").replace('"', "&quot;"), "Go to your account"));
    let (line, button) = match button.map(|(to, label)| (to.to_string(), label)).or(account) {
        Some((to, label)) => (line.to_string(), format!("<a href=\"{to}\">{label}</a>")),
        // No address to link to, so say whose account
        None => (line.replace("your account", "your kwant.si account"), String::new()),
    };
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{heading} · kwant</title>\
         <script>{FORGET}</script><style>{STYLE}</style>\
         <main><h1>{heading}</h1><p>{line}</p>{button}</main></html>"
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
