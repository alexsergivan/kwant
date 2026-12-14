//! The guest port's router (Pocket API v1). It answers only `GET /p/<code>`, the page's own files
//! under `GET /p/_a/<file>`, `/api/pocket/<code>/*`, and (pocket-telegram owner UI) an own
//! Telegram bot's Main Mini App address `GET /tg/` with its script `GET /tg/go.js`; everything else
//! is 404, and so is everything while the switch is off.
//! There is no `auth::guard` here: guests have no account. A guest key (cookie `kp_<code>`) or a
//! host key (cookie `kph_<code>`, or `Authorization: Bearer`) opens one pocket only, and neither
//! is ever accepted on the main port. A host or screen link (pa1b, Pocket API v1.1) signs in
//! through `host/signin {token}` and gets a session key in the same `kph_<code>` cookie; a
//! screen session may only read `view=screen`. pocket-telegram relay: a page whose browser keeps
//! no third-party cookie (a Telegram frame on iOS) sends the same guest key as `X-Pocket-Key`
//! ([`GUEST_KEY_HEADER`]), and opens its socket with a `kwnt-key.<key>` subprotocol ([`WS_KEY_PREFIX`]).

use super::kits::{KitCtx, Viewer};
use super::{keys, PResult, PocketError, Snapshot};
use crate::db::pocket::PlayerRow;
use crate::server::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, RawQuery, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// The page's Content-Security-Policy (pa5's page must fit it: no inline script or style, no
/// third-party anything). pa12 P1 (G2): frames, objects and workers are named, so a later change
/// to `default-src` can't widen what the page may frame (only its own app documents).
pub const CSP: &str =
    "default-src 'self'; connect-src 'self'; img-src 'self' data: blob:; style-src 'self'; frame-src 'self'; object-src 'none'; worker-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'";
/// tg-mini-app: [`CSP`] while Telegram may open a guest page (`pocket_telegram_bot` set, or
/// pocket-telegram's `pocket_telegram` on over https: [`super::telegram_allowed`]): the same policy
/// but `frame-ancestors https://web.telegram.org`, so Telegram's web client can open the page in
/// its iframe (the page then gets no X-Frame-Options). Its apps open the page in their own webview.
pub const CSP_TELEGRAM: &str =
    "default-src 'self'; connect-src 'self'; img-src 'self' data: blob:; style-src 'self'; frame-src 'self'; object-src 'none'; worker-src 'self'; frame-ancestors https://web.telegram.org; form-action 'self'; base-uri 'none'";
/// pocket-telegram relay: [`CSP_TELEGRAM`] for kwant's shared bot ([`super::TelegramFrame::SharedBot`]):
/// its Mini App is the kwant.si/tg/ launcher, which shows the guest page in a full-screen frame,
/// so `https://kwant.si` may frame it too. Nothing else differs.
pub const CSP_TELEGRAM_RELAY: &str =
    "default-src 'self'; connect-src 'self'; img-src 'self' data: blob:; style-src 'self'; frame-src 'self'; object-src 'none'; worker-src 'self'; frame-ancestors https://web.telegram.org https://kwant.si; form-action 'self'; base-uri 'none'";
/// pocket-telegram relay: the guest key sent as a header, for a page whose cookie the browser
/// won't keep (a third-party frame in an iOS webview or Safari). Validated exactly like `kp_<code>`.
/// The page gets the key in `session` from join/rejoin while Telegram is allowed and keeps it in its
/// own storage. Never in a URL. (A host remote sends its key or link session as `Authorization: Bearer`.)
pub const GUEST_KEY_HEADER: &str = "x-pocket-key";
/// pocket-telegram relay: a browser can't add headers to a WebSocket, so a page without its cookie
/// opens the socket with the subprotocols `[WS_PROTOCOL, WS_KEY_PREFIX + key]`; the box answers
/// `WS_PROTOCOL` (the key is never echoed). The key is a guest key, or for `view=host|screen` the
/// host key or link session. Keys are base64url, which a subprotocol token allows.
pub const WS_PROTOCOL: &str = "kwnt-pocket";
pub const WS_KEY_PREFIX: &str = "kwnt-key.";
/// Request bodies on the guest port: names, PINs and small actions only.
pub const BODY_LIMIT: usize = 16 * 1024;
/// Guest keys outlive any pocket's retention; the key dies with the pocket anyway.
const COOKIE_MAX_AGE: i64 = 90 * 24 * 3600;
const WS_PING: Duration = Duration::from_secs(25);
const WS_MAX_MESSAGE: usize = 4 * 1024;
/// pa12 #14: a socket whose send (a state frame, a ping) hasn't gone out by then is closed, so a
/// phone that stopped reading never parks its task, receiver and snapshot here for good.
const WS_SEND_TIMEOUT: Duration = Duration::from_secs(10);

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/p/:code", get(page))
        // pocket-telegram owner UI: an own bot's Main Mini App is `<pocket_public_url>/tg/`
        .route("/tg/", get(tg_launch))
        .route("/tg", get(tg_launch))
        .route("/tg/go.js", get(tg_script))
        .route("/p/_a/:file", get(page_file))
        // pa12 L5: a bot-made app's document, only framed by the page (security-review.md section 3)
        .route("/p/:code/app/:version/:surface", get(app_document))
        .route("/api/pocket/:code/info", get(info))
        .route("/api/pocket/:code/join", post(join))
        .route("/api/pocket/:code/rejoin", post(rejoin))
        .route("/api/pocket/:code/state", get(guest_state))
        .route("/api/pocket/:code/action", post(action))
        .route("/api/pocket/:code/notices/seen", post(notices_seen))
        .route("/api/pocket/:code/ws", get(ws))
        .route("/api/pocket/:code/host/signin", post(host_signin))
        .route("/api/pocket/:code/host/state", get(host_state))
        .route("/api/pocket/:code/host/action", post(host_action))
        .route("/api/pocket/:code/host/remove", post(host_remove))
        .route("/api/pocket/:code/host/reset-pin", post(host_reset_pin))
        .route("/api/pocket/:code/host/end", post(host_end))
        // pa14: the Wall's photos. Only the upload takes a big body; every other route keeps 16 KB
        .route("/api/pocket/:code/photo", post(photo_upload).layer(DefaultBodyLimit::max(super::wall::UPLOAD_LIMIT)))
        .route("/api/pocket/:code/photo/:id", get(photo_get))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(axum::middleware::from_fn_with_state(state.clone(), gate))
        .with_state(state)
}

async fn not_found() -> Response {
    PocketError::not_found().into_response()
}

/// pocket-telegram owner UI: the query keys that carry a Mini App's start param. Telegram passes
/// `startapp` as `tgWebAppStartParam` (core.telegram.org/bots/webapps); a plain `startapp` is taken too.
const TG_START_KEYS: [&str; 2] = ["tgWebAppStartParam", "startapp"];

/// The join code an own bot's link `t.me/<bot>?startapp=<code>` carries to `GET /tg/?<query>`:
/// every start-param value in the query is the same valid 6-character code, or there is none.
/// A shared-bot `k1…` param, a `#host=` key, an empty or a second different value: none.
pub fn tg_start_code(query: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if !TG_START_KEYS.contains(&k.as_ref()) {
            continue;
        }
        if !keys::valid_code(&v) || found.as_deref().is_some_and(|f| f != v) {
            return None;
        }
        found = Some(v.into_owned());
    }
    found
}

/// The page `GET /tg/` shows when the query has no code (a client that puts the start param only
/// in the URL's `#` launch params): [`TG_SCRIPT`] reads it there and goes on to `/p/<code>`, or says
/// the link isn't complete. No inline script or style, as [`CSP`] needs.
pub const TG_PAGE: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"referrer\" content=\"no-referrer\"><meta name=\"robots\" content=\"noindex\"><title>Opening…</title><script defer src=\"/tg/go.js\"></script></head>\
<body><main><h1 id=\"t\">Opening…</h1><p id=\"m\" hidden>This link isn’t complete. Ask for a new one.</p></main></body></html>";

/// [`TG_PAGE`]'s script. The code comes from Telegram's `#tgWebAppStartParam=` or the
/// `start_param` inside `#tgWebAppData=`, and must be a join code (keys.rs alphabet, 6 characters).
/// Telegram's launch params ride along in the hash; a hash with a `host` key (an organizer link's
/// `#host=`) is dropped, never carried.
pub const TG_SCRIPT: &str = r#"(function () {
  var CODE = /^[abcdefghjkmnpqrstuvwxyz23456789]{6}$/;
  var h = new URLSearchParams(location.hash.slice(1));
  var code = h.get("tgWebAppStartParam");
  if (!code && h.get("tgWebAppData")) code = new URLSearchParams(h.get("tgWebAppData")).get("start_param");
  if (code && CODE.test(code)) {
    location.replace("/p/" + code + (h.has("host") ? "" : location.hash));
    return;
  }
  document.getElementById("t").textContent = "This link isn’t complete.";
  document.getElementById("m").hidden = false;
})();
"#;

/// `GET /tg/`: an own Telegram bot's Main Mini App (Settings shows `<pocket_public_url>/tg/`).
/// With the join code in the query, a same-origin redirect to `/p/<code>`: the Location has no
/// fragment, so the browser keeps Telegram's `#tgWebAppData…` launch params, and the page stays on
/// the Mini App URL's origin, where Telegram's web clients keep taking bridge events (the
/// cross-origin hop that broke them is the shared bot's, kwant.si → box). The box never writes a
/// fragment. Without a code, [`TG_PAGE`]. Nothing is looked up: `/p/<code>` answers a missing code itself.
async fn tg_launch(RawQuery(query): RawQuery) -> Response {
    match tg_start_code(query.as_deref().unwrap_or("")) {
        Some(code) => {
            let mut res = StatusCode::SEE_OTHER.into_response();
            res.headers_mut().insert(header::LOCATION, HeaderValue::from_str(&format!("/p/{code}")).expect("a join code is a header value"));
            res.extensions_mut().insert(TelegramHop);
            res
        }
        None => html_response(StatusCode::OK, TG_PAGE.to_string()),
    }
}

async fn tg_script() -> Response {
    let mut res = TG_SCRIPT.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/javascript; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

/// Off means 404 for everything; a foreign Origin on a write or a WebSocket is refused; a
/// method a path doesn't take is 404 too; every answer gets the safety headers.
/// (A `made` pocket while "Make your own" is off is hidden in [`pocket`], after the code is
/// decoded, so every route answers it as a missing code.)
async fn gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let https = super::over_https(req.headers());
    let mut res = if !state.pocket.on.load(Ordering::SeqCst) {
        PocketError::not_found().into_response()
    } else if (req.method() != Method::GET || req.headers().contains_key(header::UPGRADE)) && !same_origin(req.headers()) {
        PocketError::new(StatusCode::FORBIDDEN, "bad_origin", "This request came from another site.").into_response()
    } else {
        let res = next.run(req).await;
        if res.status() == StatusCode::METHOD_NOT_ALLOWED {
            PocketError::not_found().into_response()
        } else {
            res
        }
    };
    // pa12 L5 (G1): only the app document brings its own policy and may be framed (by the page,
    // through its frame-ancestors 'self'); no other handler sets one, so every other answer is unchanged
    let app_document = res.extensions().get::<AppDocument>().is_some();
    // tg-mini-app: a guest page (an HTML answer) may be framed by Telegram's web client while the
    // box names a Telegram bot, or (pocket-telegram) `pocket_telegram` is on and the page came over
    // https; files, JSON and app documents keep their headers. pocket-telegram relay: the shared
    // bot's launcher (kwant.si/tg/) frames the page too
    // (pocket-telegram owner UI: `/tg/`'s redirect gets the page's framing headers, so no browser
    // stops Telegram's frame on the hop)
    let page_like = is_html(&res) || res.extensions().get::<TelegramHop>().is_some();
    let frame = if !app_document && page_like { super::telegram_frame(&state.db, https).await } else { None };
    let telegram = frame.is_some();
    let csp = match frame {
        Some(super::TelegramFrame::OwnBot) => CSP_TELEGRAM,
        Some(super::TelegramFrame::SharedBot) => CSP_TELEGRAM_RELAY,
        None => CSP,
    };
    let h = res.headers_mut();
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(csp));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    if !app_document && !telegram {
        h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    }
    // The page (no-cache) and its hashed files (immutable) set their own; everything else is no-store
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    res
}

fn is_html(res: &Response) -> bool {
    res.headers().get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"text/html"))
}

/// Marks `/tg/`'s redirect, which [`gate`] frames like a guest page.
#[derive(Clone, Copy)]
struct TelegramHop;

/// Marks the one response that keeps its own CSP and gets no X-Frame-Options (see [`gate`]).
#[derive(Clone, Copy)]
struct AppDocument;

/// `GET /p/<code>/app/<version>/<surface>`: the stored document of a `made` pocket's live version,
/// with security-review.md section 3's headers. Only an iframe's request gets it
/// (`Sec-Fetch-Dest: iframe`: not a tab, a `<frame>`, a fetch or an `<object>`) that the guest page
/// itself started (`Sec-Fetch-Site: same-origin`). The app document is sandboxed without
/// allow-same-origin, so a navigation it starts by itself arrives `cross-site` (Chromium and
/// WebKit, probed for made-frame-guards S1) and never gets a document, not even another pocket's
/// one from before the prelude's hello. A version that isn't live, a surface it hasn't got and
/// anything else answer the normal guest 404.
async fn app_document(State(state): State<AppState>, Path((code, version, surface)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
    app_document_inner(&state, &code, &version, &surface, &headers).await.unwrap_or_else(|e| e.into_response())
}

async fn app_document_inner(state: &AppState, code: &str, version: &str, surface: &str, headers: &HeaderMap) -> PResult<Response> {
    use super::made::versions::{self, Surface};
    if headers.get("sec-fetch-dest").map(HeaderValue::as_bytes) != Some(b"iframe".as_slice())
        || headers.get("sec-fetch-site").map(HeaderValue::as_bytes) != Some(b"same-origin".as_slice())
    {
        return Err(PocketError::not_found());
    }
    let surface = Surface::parse(surface).ok_or_else(PocketError::not_found)?;
    // One spelling per version: no sign, no leading zero, no 10-digit numbers
    let canonical = !version.is_empty() && version.len() <= 9 && version.bytes().all(|b| b.is_ascii_digit()) && !version.starts_with('0');
    let version: i64 = version.parse().ok().filter(|_| canonical).ok_or_else(PocketError::not_found)?;
    let s = pocket(state, code).await?;
    if s.row.kit != super::kits::MADE_ID {
        return Err(PocketError::not_found());
    }
    let (doc, csp) = versions::live_document(state, code, version, surface).await?.ok_or_else(PocketError::not_found)?;
    let csp = HeaderValue::from_str(&csp).map_err(|_| PocketError::not_found())?;
    let mut res = (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8")),
            (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache")),
            (header::CONTENT_SECURITY_POLICY, csp),
            (header::HeaderName::from_static("permissions-policy"), HeaderValue::from_static(versions::PERMISSIONS_POLICY)),
            (header::X_DNS_PREFETCH_CONTROL, HeaderValue::from_static("off")),
            (header::HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin")),
        ],
        doc,
    )
        .into_response();
    res.extensions_mut().insert(AppDocument);
    Ok(res)
}

/// No Origin (curl, a test) is fine: only browsers carry cookies across sites, and they send it.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let Some(origin_host) = origin.split_once("://").map(|(_, rest)| rest.trim_end_matches('/')) else { return false };
    let hosts = [headers.get("x-forwarded-host"), headers.get(header::HOST)];
    hosts.iter().flatten().filter_map(|v| v.to_str().ok()).any(|h| h.eq_ignore_ascii_case(origin_host))
}

/// santa-public round 3: the proxies in front of the guest port, besides loopback, whose
/// forwarded headers name the guest: comma-separated addresses or CIDR ranges, e.g.
/// `172.17.0.1` or `172.16.0.0/12, fd00::/8`. Unset or empty: loopback only, as before. A box in
/// docker sets the bridge, since there the peer of every request is the bridge's gateway.
pub const TRUSTED_PROXIES_ENV: &str = "KWNT_TRUSTED_PROXIES";

/// Parsed [`TRUSTED_PROXIES_ENV`]: (network, prefix length) pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    /// Parses the list. Every entry that isn't an address or a CIDR range is returned on the
    /// right (the good ones still count).
    pub fn parse(raw: &str) -> (Self, Vec<String>) {
        let mut nets = Vec::new();
        let mut bad = Vec::new();
        for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (addr, len) = part.split_once('/').map_or((part, None), |(a, l)| (a, Some(l)));
            let net = addr.parse::<IpAddr>().ok().map(|ip| ip.to_canonical()).and_then(|ip| {
                let most = if ip.is_ipv4() { 32 } else { 128 };
                match len {
                    None => Some((ip, most)),
                    Some(l) => l.parse::<u8>().ok().filter(|l| *l <= most).map(|l| (ip, l)),
                }
            });
            match net {
                Some(n) => nets.push(n),
                None => bad.push(part.to_string()),
            }
        }
        (Self(nets), bad)
    }

    /// Whether `ip` is in one of the ranges.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.0.iter().any(|(net, len)| match (net, ip) {
            (IpAddr::V4(n), IpAddr::V4(i)) => prefix_eq(&n.octets(), &i.octets(), *len),
            (IpAddr::V6(n), IpAddr::V6(i)) => prefix_eq(&n.octets(), &i.octets(), *len),
            _ => false,
        })
    }

    /// Whether a request from `ip` may say whose it is: loopback, or one of the ranges.
    fn trusts(&self, ip: IpAddr) -> bool {
        ip.to_canonical().is_loopback() || self.contains(ip)
    }
}

fn prefix_eq(a: &[u8], b: &[u8], len: u8) -> bool {
    let (whole, rest) = (len as usize / 8, len % 8);
    if a[..whole] != b[..whole] {
        return false;
    }
    rest == 0 || (a[whole] ^ b[whole]) & (0xffu8 << (8 - rest)) == 0
}

/// The box's [`TRUSTED_PROXIES_ENV`], read once; bad entries are logged and left out.
fn trusted_proxies() -> &'static TrustedProxies {
    static PROXIES: OnceLock<TrustedProxies> = OnceLock::new();
    PROXIES.get_or_init(|| {
        let (proxies, bad) = TrustedProxies::parse(&std::env::var(TRUSTED_PROXIES_ENV).unwrap_or_default());
        if !bad.is_empty() {
            tracing::warn!(env = TRUSTED_PROXIES_ENV, bad = ?bad, "pocket: these trusted proxies aren't addresses or CIDR ranges; left out");
        }
        proxies
    })
}

/// The guest's address, for the in-memory limiter only (never stored or logged).
fn client_ip(peer: Option<SocketAddr>, headers: &HeaderMap) -> IpAddr {
    client_ip_via(peer, headers, trusted_proxies())
}

/// [`client_ip`] with a given proxy list. Behind a local tunnel (or a trusted proxy) the peer is
/// the proxy, so its header names the guest: `Cf-Connecting-Ip`, else the right-most
/// `X-Forwarded-For` entry that isn't itself a proxy (a proxy that appends leaves what the visitor
/// typed on the left, where it doesn't count). Anyone else is their own address.
fn client_ip_via(peer: Option<SocketAddr>, headers: &HeaderMap, proxies: &TrustedProxies) -> IpAddr {
    let peer_ip = peer.map(|p| p.ip().to_canonical()).unwrap_or(IpAddr::from([127, 0, 0, 1]));
    if !proxies.trusts(peer_ip) {
        return peer_ip;
    }
    if let Some(ip) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<IpAddr>().ok()) {
        return ip.to_canonical();
    }
    let Some(chain) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) else { return peer_ip };
    for hop in chain.rsplit(',') {
        match hop.trim().parse::<IpAddr>() {
            Ok(ip) if proxies.trusts(ip) => continue,
            Ok(ip) => return ip.to_canonical(),
            Err(_) => return peer_ip,
        }
    }
    peer_ip
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == name).then_some(v)
    })
}

pub fn guest_cookie(code: &str) -> String {
    format!("kp_{code}")
}

pub fn host_cookie(code: &str) -> String {
    format!("kph_{code}")
}

/// tg-mini-app D1: while Telegram may open the page (`telegram`, [`super::telegram_allowed`]), a
/// session cookie set over https is `SameSite=None; Secure; Partitioned`, so web.telegram.org's
/// iframe keeps it (a browser drops a Lax cookie in a cross-site frame). The CSRF guard is
/// [`gate`]'s `bad_origin` check on every write and socket, not SameSite. Not allowed, or plain
/// http: today's Lax cookie.
///
/// pocket-telegram: a Partitioned cookie lives beside an older unpartitioned one of the same name
/// instead of replacing it, and the older one would be read first; so the D1 cookie comes after a
/// line that ends the Lax one (a browser that ignores Partitioned ends it, then stores the new).
fn set_cookie(name: &str, value: &str, code: &str, headers: &HeaderMap, telegram: bool) -> Vec<HeaderValue> {
    let secure = super::over_https(headers);
    let line = |value: &str, max_age: i64, same_site: &str| {
        let v = format!("{name}={value}; Path=/api/pocket/{code}; Max-Age={max_age}; HttpOnly; {same_site}");
        HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static(""))
    };
    match (secure, telegram) {
        (true, true) => vec![line("", 0, "SameSite=Lax; Secure"), line(value, COOKIE_MAX_AGE, "SameSite=None; Secure; Partitioned")],
        (true, false) => vec![line(value, COOKIE_MAX_AGE, "SameSite=Lax; Secure")],
        (false, _) => vec![line(value, COOKIE_MAX_AGE, "SameSite=Lax")],
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::trim)
}

/// Every guest route starts here (or in [`host_as`], which calls it), with the code as the
/// router decoded it. pa12 L1: a `made` pocket while "Make your own" is off answers exactly like a
/// code that doesn't exist (QA D1: a check on the raw path missed `%61bcdef`).
async fn pocket(state: &AppState, code: &str) -> PResult<Arc<Snapshot>> {
    if !keys::valid_code(code) {
        return Err(PocketError::not_found());
    }
    let s = super::snapshot(state, code).await?.ok_or_else(PocketError::not_found)?;
    if super::made_off(state, &s).await {
        return Err(PocketError::not_found());
    }
    Ok(s)
}

fn signed_out() -> PocketError {
    PocketError::new(StatusCode::UNAUTHORIZED, "signed_out", "Join first, or open your page again with your name.")
}

/// pocket-telegram relay: the key a WebSocket handshake carries as a `kwnt-key.<key>` subprotocol
/// ([`WS_KEY_PREFIX`]), only beside [`WS_PROTOCOL`] (the one the box answers, so the browser accepts).
fn ws_key(headers: &HeaderMap) -> Option<&str> {
    let offered: Vec<&str> = headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    if !offered.contains(&WS_PROTOCOL) {
        return None;
    }
    offered.into_iter().find_map(|p| p.strip_prefix(WS_KEY_PREFIX)).filter(|k| !k.is_empty())
}

/// The guest signed in with this pocket's cookie, if any; pocket-telegram relay: or with the key
/// in [`GUEST_KEY_HEADER`] (or a socket's [`ws_key`]), for a page whose browser keeps no
/// third-party cookie. Each is checked the same way, the page's own key first, then the cookie.
async fn guest(state: &AppState, code: &str, headers: &HeaderMap) -> PResult<Option<PlayerRow>> {
    Ok(guest_with_key(state, code, headers).await?.map(|(_, p)| p))
}

async fn guest_with_key(state: &AppState, code: &str, headers: &HeaderMap) -> PResult<Option<(String, PlayerRow)>> {
    let header_key = headers.get(GUEST_KEY_HEADER).and_then(|v| v.to_str().ok()).map(str::trim);
    for key in [ws_key(headers), header_key, cookie(headers, &guest_cookie(code))].into_iter().flatten() {
        if key.is_empty() {
            continue;
        }
        if let Some(p) = super::guest_for_key(state, code, key).await? {
            return Ok(Some((key.to_string(), p)));
        }
    }
    Ok(None)
}

/// The host key or a link session key, from a socket's [`ws_key`], the bearer or the
/// `kph_<code>` cookie.
fn host_credential<'a>(code: &str, headers: &'a HeaderMap) -> Option<&'a str> {
    ws_key(headers).or_else(|| bearer(headers)).or_else(|| cookie(headers, &host_cookie(code))).filter(|k| !k.is_empty())
}

fn not_host() -> PocketError {
    PocketError::new(StatusCode::UNAUTHORIZED, "not_host", "Only the host's remote can do this.")
}

fn screen_only() -> PocketError {
    PocketError::new(StatusCode::FORBIDDEN, "screen_only", "This screen can only show the game.")
}

/// The pocket and what this caller's host key or link session may do there.
async fn host_as(state: &AppState, code: &str, headers: &HeaderMap) -> PResult<(Arc<Snapshot>, super::HostRole)> {
    let s = pocket(state, code).await?;
    let Some(key) = host_credential(code, headers) else { return Err(not_host()) };
    let role = super::host_role(state, &s, key).await?.ok_or_else(not_host)?;
    Ok((s, role))
}

/// For every host write: the host key or a host link; a screen gets 403 `screen_only`.
async fn host(state: &AppState, code: &str, headers: &HeaderMap) -> PResult<Arc<Snapshot>> {
    match host_as(state, code, headers).await? {
        (s, super::HostRole::Host) => Ok(s),
        (_, super::HostRole::Screen) => Err(screen_only()),
    }
}

fn signin_limit(state: &AppState, peer: Option<SocketAddr>, headers: &HeaderMap) -> PResult<()> {
    if state.pocket.limits.signin(client_ip(peer, headers)) {
        Ok(())
    } else {
        Err(PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", "Too many tries from here. Wait a moment."))
    }
}

fn peer(ci: Option<ConnectInfo<SocketAddr>>) -> Option<SocketAddr> {
    ci.map(|ConnectInfo(a)| a)
}

fn html_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '&' => "&amp;".into(),
            '"' => "&quot;".into(),
            '\'' => "&#39;".into(),
            c => c.to_string(),
        })
        .collect()
}

/// The guest page (pa5), from the build's `frontend/dist/pocket/`. The same file for every code.
const PAGE_DIR: &str = "pocket/";
const PAGE_INDEX: &str = "index.html";
/// The page's boot slot: the server swaps `null` for this visitor's first state.
const BOOT_SLOT: &str = r#"<script type="application/json" id="pocket-boot">null</script>"#;
const BOOT_OPEN: &str = r#"<script type="application/json" id="pocket-boot">"#;
/// The guest build's manifest (santa-first-screen-preload): which files each lazy chunk needs.
/// Not a page file: `/p/_a/` never serves `.json` (`page_file_type`).
const PAGE_MANIFEST: &str = "manifest.json";
/// Where the page's files are served (the guest build's `base`).
const PAGE_FILES: &str = "/p/_a/";

fn page_asset(name: &str) -> Option<Cow<'static, [u8]>> {
    crate::embedded::Assets::get(&format!("{PAGE_DIR}{name}")).map(|f| f.data)
}

/// True when this build carries pa5's page (otherwise `/p/<code>` serves the placeholder).
pub fn has_page() -> bool {
    page_asset(PAGE_INDEX).is_some()
}

/// JSON that is safe inside `<script type="application/json">`: nothing in it can close the
/// element or start a comment, whatever a title or a name says.
pub fn boot_json(v: &Value) -> String {
    let text = serde_json::to_string(v).unwrap_or_else(|_| "null".into());
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out
}

/// The page with its boot slot filled. A page without the exact slot is served as built.
pub fn fill_boot(index: &str, boot: &Value) -> String {
    match index.find(BOOT_SLOT) {
        Some(at) => {
            let mut out = String::with_capacity(index.len() + 512);
            out.push_str(&index[..at]);
            out.push_str(BOOT_OPEN);
            out.push_str(&boot_json(boot));
            out.push_str("</script>");
            out.push_str(&index[at + BOOT_SLOT.len()..]);
            out
        }
        None => index.to_string(),
    }
}

/// The kits with a phone chunk of their own, and that chunk's source file as the guest build's
/// manifest names it (the same file frontend/guest/src/main.ts imports for the kit). The quiz is
/// in the entry. The TV screen and the host remote are picked by the link's `#fragment`, which
/// never reaches the server, so their pages get the same links as the kit's phones.
const KIT_CHUNKS: [(&str, &str); 6] = [
    ("santa", "src/santa/santa.ts"),
    ("wall", "src/wall/wall.ts"),
    ("gather", "src/gather/app.ts"),
    ("desk", "src/desk/desk.ts"),
    ("queue", "src/queue/queue.ts"),
    ("split", "src/split/split.ts"),
];

/// A file name that goes into an `href` as is: one of the page's own files, plain characters only.
fn preload_name_ok(name: &str) -> bool {
    page_file_name_ok(name) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The `<link>`s that let a phone fetch a kit's chunk beside the entry instead of after it: a
/// modulepreload for the kit's chunk and each chunk it imports, and a style preload for their CSS
/// (`crossorigin`, as the entry's own preloader asks for them, so the browser reuses them). Files
/// the page already names (the entry and its CSS) and lazy imports are left out. Every name comes
/// from the build's manifest and only plain file names pass, so nothing a host or guest typed can
/// reach these links. Empty when the manifest doesn't know the chunk.
pub fn kit_preload_links(manifest: &Value, index: &str, src: &str) -> String {
    let (mut scripts, mut styles) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    let mut todo = vec![src];
    while let Some(key) = todo.pop() {
        let Some(chunk) = manifest.get(key).filter(|_| seen.insert(key)) else { continue };
        // The page's own entry is already there (and so is everything it imports)
        if chunk.get("isEntry").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let names = |field: &str| chunk.get(field).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        scripts.extend(chunk.get("file").and_then(Value::as_str));
        styles.extend(names("css"));
        // Static imports only, in order; a dynamic import stays lazy
        todo.extend(names("imports").rev());
    }
    let mut out = String::new();
    let mut named = HashSet::new();
    let script = r#"rel="modulepreload""#;
    let style = r#"rel="preload" as="style""#;
    for (name, rel) in scripts.into_iter().map(|n| (n, script)).chain(styles.into_iter().map(|n| (n, style))) {
        let href = format!("{PAGE_FILES}{name}");
        if !preload_name_ok(name) || index.contains(&format!("\"{href}\"")) || !named.insert(name) {
            continue;
        }
        out.push_str(&format!(r#"<link {rel} crossorigin href="{href}">"#));
    }
    out
}

/// Each kit's preload links for this page, from the build's manifest. Empty without a manifest or
/// with one that doesn't parse (an older build), so the page goes out as before.
pub fn kit_preloads_from(manifest: Option<&[u8]>, index: &str) -> HashMap<&'static str, String> {
    let Some(manifest) = manifest.and_then(|m| serde_json::from_slice::<Value>(m).ok()) else {
        return HashMap::new();
    };
    KIT_CHUNKS
        .iter()
        .map(|(kit, src)| (*kit, kit_preload_links(&manifest, index, src)))
        .filter(|(_, links)| !links.is_empty())
        .collect()
}

/// This build's preload links per kit, worked out once.
fn kit_preloads() -> &'static HashMap<&'static str, String> {
    static LINKS: OnceLock<HashMap<&'static str, String>> = OnceLock::new();
    LINKS.get_or_init(|| match page_asset(PAGE_INDEX) {
        Some(index) => kit_preloads_from(page_asset(PAGE_MANIFEST).as_deref(), &String::from_utf8_lossy(&index)),
        None => HashMap::new(),
    })
}

/// The page for a live code: the kit's preload links just before the build's `</head>`, then the
/// boot. The links go in first, so the `</head>` found is the build's own, never one in the boot.
/// No links (the quiz, an older build) or no `</head>`: exactly `fill_boot`'s page.
pub fn live_page(index: &str, links: &str, boot: &Value) -> String {
    match index.find("</head>").filter(|_| !links.is_empty()) {
        Some(at) => fill_boot(&format!("{}{links}{}", &index[..at], &index[at..]), boot),
        None => fill_boot(index, boot),
    }
}

fn html_response(status: StatusCode, body: String) -> Response {
    let mut res = (status, Html(body)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    // Always asks again, so a new build's page (and its new file names) reaches phones at once
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

/// What this visitor's page starts with: their own state with a seat, else the public facts.
/// (The seat cookie's Path is `/api/pocket/<code>`, so browsers don't send it here: in practice
/// the boot is the public facts and the page asks `state` for the seat.)
async fn boot_state(state: &AppState, s: &Snapshot, code: &str, headers: &HeaderMap) -> Value {
    match guest(state, code, headers).await {
        Ok(Some(p)) => super::view_json(s, &Viewer::Guest(p.id), Utc::now()),
        _ => public_json(s),
    }
}

/// The boot of the page for a code with no pocket behind it (deleted, expired, never made or
/// malformed). Nothing else: the code is unknown, so the page names no kit, host or title.
pub fn gone_boot() -> Value {
    json!({ "gone": true })
}

/// The 404 page for a code with no pocket (santa-gone-page): the guest bundle with the gone boot,
/// so the guest sees a proper "This page has ended" screen; a build without the bundle keeps the
/// bare placeholder. `index` is the bundle's page (tests pass their own).
pub fn gone_response(index: Option<Cow<'static, [u8]>>) -> Response {
    match index {
        // pocket-whatsapp: a gone code's preview names nothing about it, not even that it was one
        Some(index) => html_response(StatusCode::NOT_FOUND, fill_boot(&preview_head(&String::from_utf8_lossy(&index), PREVIEW_TITLE, PREVIEW_LINE, None), &gone_boot())),
        None => html_response(StatusCode::NOT_FOUND, placeholder("Not found", "There's no pocket app here.")),
    }
}

/// `GET /p/<code>`: pa5's page with the boot filled in, or a placeholder when this build has no
/// page. 404 for a malformed or unknown code, with the page's gone screen.
async fn page(State(state): State<AppState>, ci: Option<ConnectInfo<SocketAddr>>, Path(code): Path<String>, headers: HeaderMap) -> Response {
    let s = match pocket(&state, &code).await {
        Ok(s) => s,
        Err(e) if e.status == StatusCode::NOT_FOUND => return gone_response(page_asset(PAGE_INDEX)),
        // The box couldn't read its own database: the pocket may well be there, so never say it was deleted
        Err(e) => return html_response(e.status, placeholder("Try again", "Something went wrong on the host's computer. Reload in a moment.")),
    };
    if let Some(index) = page_asset(PAGE_INDEX) {
        let boot = boot_state(&state, &s, &code, &headers).await;
        // santa-first-screen-preload: the kit's chunk starts with the entry, not one hop after it
        let links = kit_preloads().get(s.row.kit.as_str()).map_or("", String::as_str);
        let index = with_preview(&state, &s, ci, &headers, &String::from_utf8_lossy(&index)).await;
        return html_response(StatusCode::OK, live_page(&index, links, &boot));
    }
    let line = if s.row.state == crate::db::pocket::ENDED { "This pocket app has ended." } else { "This pocket app's page is on its way." };
    html_response(StatusCode::OK, with_preview(&state, &s, ci, &headers, &placeholder(&s.row.title, line)).await)
}

/// pocket-whatsapp: a live pocket's page with its link preview (WhatsApp, Telegram and iMessage
/// read only the head): its title, its kit's line and the preview image on the host the visitor used.
async fn with_preview(state: &AppState, s: &Snapshot, ci: Option<ConnectInfo<SocketAddr>>, headers: &HeaderMap, page: &str) -> String {
    let public_url = state.db.get_setting(super::address::PUBLIC_URL_SETTING).await.ok().flatten();
    let image = preview_origin(peer(ci), headers, trusted_proxies(), public_url.as_deref()).map(|o| format!("{o}{PAGE_FILES}{PREVIEW_IMAGE}"));
    let ended = s.row.state == crate::db::pocket::ENDED;
    preview_head(page, &preview_title(&s.row.title), preview_line(&s.row.kit, &s.spec, ended), image.as_deref())
}

/// The page before pa5 is in the build. No inline script or style, as the CSP needs.
fn placeholder(title: &str, line: &str) -> String {
    let title = html_escape(title);
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"referrer\" content=\"no-referrer\"><title>{title}</title></head><body><main><h1>{title}</h1><p>{line}</p></main></body></html>"
    )
}

/// pocket-whatsapp: the link preview's picture, served as one of the page's files. The name carries
/// a version, as the build's hashed names do, since the file is cached for a year: new art gets `-2`.
pub const PREVIEW_IMAGE: &str = "og-pocket-1.png";
/// 1200x630 PNG (WhatsApp shows a large card from 300 px wide and takes images under 300 KB).
pub const PREVIEW_PNG: &[u8] = include_bytes!("og-pocket.png");
const PREVIEW_IMAGE_SIZE: (u32, u32) = (1200, 630);
/// The preview of a page that names no pocket (a gone or unknown code, or one with no title).
const PREVIEW_TITLE: &str = "A kwant pocket app";
const PREVIEW_LINE: &str = "Open it on your phone. No account needed.";
/// Longest preview title, in characters: WhatsApp shows about two lines.
const PREVIEW_TITLE_MAX: usize = 80;

/// The pocket's title for its preview: one line, at most [`PREVIEW_TITLE_MAX`] characters, never
/// empty. The title is the one the host gave, which every guest page shows already; escaping is
/// [`preview_head`]'s.
pub fn preview_title(title: &str) -> String {
    let line = title.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return PREVIEW_TITLE.to_string();
    }
    match line.char_indices().nth(PREVIEW_TITLE_MAX) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

/// The preview's line for a kit: fixed text only, so no guest's name or amount can reach it.
pub fn preview_line(kit: &str, spec: &Value, ended: bool) -> &'static str {
    if ended {
        return "This pocket app has ended.";
    }
    match kit {
        crate::kits::quiz::KIT_ID => "Play the quiz on your phone. No account needed.",
        super::santa::ID => "Join the Secret Santa draw. No account needed.",
        super::gather::ID => match spec.get("face").and_then(Value::as_str).map(str::trim) {
            Some(super::gather::RSVP) => "Say if you're coming. No account needed.",
            Some(super::gather::SIGNUP) => "Sign up from your phone. No account needed.",
            Some(super::gather::VOTE) => "Cast your vote. No account needed.",
            _ => "Answer from your phone. No account needed.",
        },
        super::wall::ID => "Add your photos to the wall. No account needed.",
        super::desk::ID if super::desk::is_booking(spec) => "Book a time. No account needed.",
        super::desk::ID => "Open the front desk on your phone. No account needed.",
        super::queue::ID => "Take a number and wait anywhere. No account needed.",
        super::split::ID => "Split the trip costs. No account needed.",
        super::wishlist::ID => "Pick a gift from the wishlist. No account needed.",
        super::kits::MADE_ID => "Open the app on your phone. No account needed.",
        _ => PREVIEW_LINE,
    }
}

/// A host name as a request named it, if it is one: letters, digits, dots, dashes, an IPv6
/// literal's brackets and colons and a port. Lowercased. Anything else (spaces, quotes, `/`, `@`): none.
fn preview_host(raw: &str) -> Option<String> {
    let h = raw.trim();
    let ok = !h.is_empty()
        && h.len() <= 260
        && !h.starts_with(['.', '-', ':'])
        && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    ok.then(|| h.to_ascii_lowercase())
}

/// The first value of a header that may list several (a proxy chain), trimmed.
fn first_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()?.split(',').next().map(str::trim).filter(|v| !v.is_empty())
}

/// pocket-whatsapp: `scheme://host` the visitor used, for the preview image's absolute URL (link
/// previews need one). The host is `X-Forwarded-Host` only from a trusted proxy (loopback or
/// [`TRUSTED_PROXIES_ENV`]), else `Host`; the scheme is a trusted proxy's `X-Forwarded-Proto`, else
/// https for the box's `pocket_public_url` host and for Tailscale and Cloudflare tunnel names, else
/// http. No usable host: none, and the page goes out without an image.
pub fn preview_origin(peer: Option<SocketAddr>, headers: &HeaderMap, proxies: &TrustedProxies, public_url: Option<&str>) -> Option<String> {
    let trusted = peer.is_some_and(|p| proxies.trusts(p.ip()));
    let forwarded = |name: &str| if trusted { first_header(headers, name) } else { None };
    let host = preview_host(forwarded("x-forwarded-host").or_else(|| headers.get(header::HOST).and_then(|v| v.to_str().ok()))?)?;
    let proto = forwarded("x-forwarded-proto").map(str::to_ascii_lowercase);
    let scheme = match proto.as_deref() {
        Some(p @ ("https" | "http")) => p,
        _ => {
            let own = public_url.and_then(super::address::clean_public_url).is_some_and(|u| u.strip_prefix("https://") == Some(host.as_str()));
            let name = host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(host.as_str(), |(n, _)| n);
            if own || name.ends_with(".ts.net") || name.ends_with(".trycloudflare.com") {
                "https"
            } else {
                "http"
            }
        }
    };
    Some(format!("{scheme}://{host}"))
}

/// The page with its link preview: the build's `<title>` swapped for `title`, and the Open Graph
/// tags just before the build's `</head>`. Every value is escaped. A page without a `</head>` is
/// served as built.
pub fn preview_head(index: &str, title: &str, line: &str, image: Option<&str>) -> String {
    let Some(head_end) = index.find("</head>") else { return index.to_string() };
    let (t, d) = (html_escape(title), html_escape(line));
    let mut tags = format!(
        r#"<meta name="description" content="{d}"><meta property="og:type" content="website"><meta property="og:site_name" content="kwant"><meta property="og:title" content="{t}"><meta property="og:description" content="{d}">"#
    );
    if let Some(image) = image {
        let (w, h) = PREVIEW_IMAGE_SIZE;
        tags.push_str(&format!(
            r#"<meta property="og:image" content="{}"><meta property="og:image:type" content="image/png"><meta property="og:image:width" content="{w}"><meta property="og:image:height" content="{h}"><meta property="og:image:alt" content="kwant pocket app">"#,
            html_escape(image)
        ));
    }
    let head = &index[..head_end];
    let head = match (head.find("<title>"), head.find("</title>")) {
        (Some(open), Some(close)) if open < close => format!("{}<title>{t}</title>{}", &head[..open], &head[close + "</title>".len()..]),
        _ => format!("{head}<title>{t}</title>"),
    };
    format!("{head}{tags}{}", &index[head_end..])
}

/// The page's files, with the preview image beside the build's.
fn page_or_preview_asset(name: &str) -> Option<Cow<'static, [u8]>> {
    if name == PREVIEW_IMAGE {
        return Some(Cow::Borrowed(PREVIEW_PNG));
    }
    page_asset(name)
}

/// The content type for one of the page's files, by extension. Anything else isn't served.
pub fn page_file_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// A flat file name from the page's folder: no folders, no way up, never the page itself.
pub fn page_file_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != PAGE_INDEX
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && !name.contains("..")
        && page_file_type(name).is_some()
}

/// One of the page's files, through `lookup` (the build's files; tests pass their own).
pub fn page_file_response(name: &str, lookup: impl Fn(&str) -> Option<Cow<'static, [u8]>>) -> Response {
    page_file_response_for(name, lookup, false)
}

/// `page_file_response` for a phone that may take gzip (`accepts_gzip`). santa-first-screen-preload: on
/// slow 4G Santa's first screen is mostly bytes (entry, style, kit chunk: 124 KB raw, about 40 KB gzipped).
pub fn page_file_response_for(name: &str, lookup: impl Fn(&str) -> Option<Cow<'static, [u8]>>, gzip_ok: bool) -> Response {
    let (true, Some(mime)) = (page_file_name_ok(name), page_file_type(name)) else {
        return PocketError::not_found().into_response();
    };
    let Some(data) = lookup(name) else {
        return PocketError::not_found().into_response();
    };
    let text = page_file_gzips(name);
    let gz = if gzip_ok && text { gzipped_page_file(name, &data) } else { None };
    let zipped = gz.is_some();
    let mut res = match gz {
        Some(body) => (StatusCode::OK, body).into_response(),
        None => (StatusCode::OK, data.into_owned()).into_response(),
    };
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    // Names carry a content hash, so a file never changes under its name
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
    if text {
        // The same name answers gzipped or not, so a cache in between keys on what the phone takes
        h.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    if zipped {
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    res
}

/// Scripts, styles and SVG are text; fonts and photos are compressed already.
fn page_file_gzips(name: &str) -> bool {
    matches!(name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref(), Some("js" | "mjs" | "css" | "svg"))
}

/// Whether the phone's `Accept-Encoding` names gzip without refusing it (`gzip;q=0`).
pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|part| {
        let mut params = part.split(';');
        let gzip = params.next().is_some_and(|coding| coding.trim().eq_ignore_ascii_case("gzip"));
        let refused = params.any(|p| {
            let p = p.trim();
            let q = p.strip_prefix("q=").or_else(|| p.strip_prefix("Q="));
            q.is_some_and(|q| q.trim().parse::<f32>().is_ok_and(|q| q <= 0.0))
        });
        gzip && !refused
    })
}

/// A file of the build, gzipped once per process (names carry a content hash, so the bytes behind a name never
/// change). `None` when gzip doesn't make it smaller: the file goes out as it is. Only names the build has reach
/// here, so the cache holds at most one entry per file in the build.
fn gzipped_page_file(name: &str, data: &[u8]) -> Option<axum::body::Bytes> {
    static GZIPPED: OnceLock<std::sync::Mutex<HashMap<String, Option<axum::body::Bytes>>>> = OnceLock::new();
    let cache = GZIPPED.get_or_init(Default::default);
    if let Some(hit) = cache.lock().ok()?.get(name) {
        return hit.clone();
    }
    let gz = gzip(data).filter(|gz| gz.len() < data.len()).map(axum::body::Bytes::from);
    cache.lock().ok()?.insert(name.to_owned(), gz.clone());
    gz
}

fn gzip(data: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::with_capacity(data.len() / 2), flate2::Compression::best());
    gz.write_all(data).ok()?;
    gz.finish().ok()
}

/// `GET /p/_a/<file>`: the page's hashed scripts, styles and fonts. Can't meet a pocket code:
/// codes never contain `_`.
async fn page_file(headers: HeaderMap, Path(file): Path<String>) -> Response {
    page_file_response_for(&file, page_or_preview_asset, accepts_gzip(&headers))
}

/// The public facts anyone with the link sees before joining (`info`, and the page's boot
/// without a seat): `{api, pocket, view}`, where `view` is the kit's `lobby` (or `null`).
/// No names, no guest text.
pub fn public_json(s: &Snapshot) -> Value {
    let mut view = s.kit().map_or(Value::Null, |k| k.lobby(&KitCtx::new(&s.spec, &s.players, Utc::now()), &s.kit_state));
    super::wall_pick::fill_delete_on(s, &mut view);
    json!({ "api": super::API_VERSION, "pocket": super::pocket_json(s), "view": view })
}

/// What anyone with the link sees before joining: no names, no guest text.
async fn info(State(state): State<AppState>, Path(code): Path<String>) -> PResult<Json<Value>> {
    let s = pocket(&state, &code).await?;
    let mut v = public_json(&s);
    // santa-public: the box's "Made with kwant" line, on every guest page while it's on
    if let Some(m) = super::made_with(&state.db).await {
        v["made_with"] = m;
    }
    // tg-mini-app + pocket-telegram: the page's "Send in Telegram" invite. `bot` is the box's own
    // bot, as before (0.12.4's page builds t.me/<bot>?startapp=<code> from it); `link` is the whole
    // invite, the shared bot's included. Neither: no `telegram`.
    let own = super::telegram_bot(&state.db).await;
    let anywhere = match own {
        None if super::telegram_on(&state.db).await => super::address::anywhere_now(&state, &s).await,
        _ => None,
    };
    if let Some(link) = super::address::telegram_url(&s.row.code, own.as_deref(), true, anywhere.as_deref()) {
        v["telegram"] = json!({ "bot": own, "link": link });
    }
    Ok(Json(v))
}

/// A sign-in's answer: the state and the session cookie. pocket-telegram relay: while Telegram may
/// open the page (`telegram`), the key is in `session` too, so a page whose browser drops
/// third-party cookies keeps it in its own storage and sends it back as [`GUEST_KEY_HEADER`] or
/// `Authorization: Bearer` (host). Otherwise the answer is exactly today's.
fn signed_in_as(mut state_json: Value, name: &str, key: &str, code: &str, headers: &HeaderMap, telegram: bool, status: StatusCode) -> Response {
    if telegram {
        state_json["session"] = json!(key);
    }
    signed_in(state_json, set_cookie(name, key, code, headers, telegram), status)
}

fn signed_in(state_json: Value, cookies: Vec<HeaderValue>, status: StatusCode) -> Response {
    let mut res = (status, Json(state_json)).into_response();
    for c in cookies {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    res
}

async fn join(
    State(state): State<AppState>,
    Path(code): Path<String>,
    ci: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<super::JoinRequest>,
) -> PResult<Response> {
    pocket(&state, &code).await?;
    // Already joined on this phone: the same player, no second seat
    if let Some(p) = guest(&state, &code, &headers).await? {
        let s = pocket(&state, &code).await?;
        return Ok((StatusCode::OK, Json(super::view_json(&s, &Viewer::Guest(p.id), Utc::now()))).into_response());
    }
    signin_limit(&state, peer(ci), &headers)?;
    // santa-public round 3: 3 new guests an hour from one address where guests are strangers
    let s = pocket(&state, &code).await?;
    let stranger_ip = s.kit().is_some_and(|k| k.strangers(&s.spec)).then(|| client_ip(peer(ci), &headers));
    if let Some(ip) = stranger_ip {
        if !state.pocket.limits.stranger_join(&code, ip) {
            return Err(PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", super::limits::STRANGER_JOINS_FULL).with(json!({ "limit": "network" })));
        }
    }
    let (p, key) = match super::join(&state, &code, req).await {
        Ok(joined) => joined,
        Err(e) => {
            if let Some(ip) = stranger_ip {
                state.pocket.limits.stranger_join_failed(&code, ip);
            }
            return Err(e);
        }
    };
    let s = pocket(&state, &code).await?;
    let body = super::view_json(&s, &Viewer::Guest(p.id), Utc::now());
    let telegram = super::telegram_allowed(&state.db, super::over_https(&headers)).await;
    Ok(signed_in_as(body, &guest_cookie(&code), &key, &code, &headers, telegram, StatusCode::CREATED))
}

async fn rejoin(
    State(state): State<AppState>,
    Path(code): Path<String>,
    ci: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<super::RejoinRequest>,
) -> PResult<Response> {
    pocket(&state, &code).await?;
    signin_limit(&state, peer(ci), &headers)?;
    let (p, key, notices) = super::rejoin(&state, &code, req).await?;
    let s = pocket(&state, &code).await?;
    let mut body = super::view_json(&s, &Viewer::Guest(p.id), Utc::now());
    body["notices"] = Value::Array(notices);
    let telegram = super::telegram_allowed(&state.db, super::over_https(&headers)).await;
    Ok(signed_in_as(body, &guest_cookie(&code), &key, &code, &headers, telegram, StatusCode::OK))
}

#[derive(Debug, Default, Deserialize)]
pub struct StateQuery {
    /// The version the page has: an unchanged pocket answers 204 with no body.
    #[serde(default)]
    pub since: Option<i64>,
    /// pa12 SE4: the `seen` tag of the state the page has. A pocket whose version moved on but
    /// whose view for this viewer didn't (another guest's private write) answers 204 too.
    #[serde(default)]
    pub seen: Option<String>,
    /// `screen` on the host's state: the big screen's view.
    #[serde(default)]
    pub view: Option<String>,
}

/// 204 when the page's `since` is the pocket's version (nothing at all changed), or when its
/// `seen` is this viewer's tag (pa12 SE4: something changed, but nothing this viewer can see, so
/// it learns neither that nor when). A page that sends no `seen` gets the version check only.
fn state_response(s: &Snapshot, viewer: &Viewer, q: &StateQuery) -> Response {
    // S11: a kit that hides guests' activity from the host ignores the host's `since`, or
    // guessing `since=1, 2, …` until one answers 204 would read the version back.
    if q.since == Some(s.row.version) && !super::hides_version_from(s, viewer) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let body = super::view_json(s, viewer, Utc::now());
    if q.seen.is_some() && body["seen"].as_str() == q.seen.as_deref() {
        return StatusCode::NO_CONTENT.into_response();
    }
    Json(body).into_response()
}

/// Polling (every 2 s for pages without WebSocket): the same JSON the WebSocket pushes.
async fn guest_state(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, Query(q): Query<StateQuery>) -> PResult<Response> {
    let s = pocket(&state, &code).await?;
    let p = guest(&state, &code, &headers).await?.ok_or_else(signed_out)?;
    state.pocket.touch(&code);
    Ok(state_response(&s, &Viewer::Guest(p.id), &q))
}

#[derive(Debug, Default, Deserialize)]
pub struct ActionRequest {
    pub name: String,
    #[serde(default)]
    pub body: Value,
}

async fn action(
    State(state): State<AppState>,
    Path(code): Path<String>,
    ci: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<ActionRequest>,
) -> PResult<Response> {
    let s = pocket(&state, &code).await?;
    let p = guest(&state, &code, &headers).await?.ok_or_else(signed_out)?;
    if !state.pocket.limits.action(&code, &p.id) {
        return Err(PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", "Slow down a little."));
    }
    // pa11b: a queue ticket is 3 an hour per guest key and 30 per address. A guest who already
    // holds one gets the kit's has_ticket answer instead, and only a take that worked counts
    let take_ip = (s.row.kit == super::queue::ID && req.name == "take" && !super::queue::has_live_ticket(&s.kit_state, &p.id)).then(|| client_ip(peer(ci), &headers));
    if let Some(ip) = take_ip {
        // The body says which limit it was, so the page can say "this phone" or "this network"
        if let Err(hit) = state.pocket.limits.may_take(&code, &p.id, ip) {
            return Err(PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", hit.message()).with(json!({ "limit": hit.as_str() })));
        }
    }
    let viewer = Viewer::Guest(p.id.clone());
    super::act(&state, &code, &viewer, &req.name, &req.body).await?;
    if let Some(ip) = take_ip {
        state.pocket.limits.took(&code, &p.id, ip);
    }
    let s = pocket(&state, &code).await?;
    Ok(Json(super::view_json(&s, &viewer, Utc::now())).into_response())
}

async fn notices_seen(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap) -> PResult<StatusCode> {
    pocket(&state, &code).await?;
    let p = guest(&state, &code, &headers).await?.ok_or_else(signed_out)?;
    super::notices_seen(&state, &code, &p.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `{key}` (the host key, v1) or `{token}` (a one-time host or screen link, v1.1).
#[derive(Debug, Default, Deserialize)]
pub struct HostSignin {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
}

/// The host's remote trades the key from its link for the host cookie; a host or screen link
/// trades its one-time token for a session key with that role, in the same cookie.
async fn host_signin(
    State(state): State<AppState>,
    Path(code): Path<String>,
    ci: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<HostSignin>,
) -> PResult<Response> {
    let s = pocket(&state, &code).await?;
    signin_limit(&state, peer(ci), &headers)?;
    let token = req.token.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let key = req.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
    let (viewer, cookie_value) = match (token, key) {
        (Some(token), _) => {
            let (role, session) = super::spend_link(&state, &code, token, Utc::now()).await?;
            (if role == super::HostRole::Screen { Viewer::BigScreen } else { Viewer::Host }, session)
        }
        (None, Some(key)) if super::is_host_key(&s, key) => (Viewer::Host, key.to_string()),
        (None, Some(_)) => return Err(PocketError::new(StatusCode::UNAUTHORIZED, "not_host", "That host link doesn't work any more.")),
        (None, None) => return Err(PocketError::new(StatusCode::BAD_REQUEST, "no_key", "Open the link from the card again.")),
    };
    let s = pocket(&state, &code).await?;
    let body = super::view_json(&s, &viewer, Utc::now());
    let telegram = super::telegram_allowed(&state.db, super::over_https(&headers)).await;
    Ok(signed_in_as(body, &host_cookie(&code), &cookie_value, &code, &headers, telegram, StatusCode::OK))
}

fn host_viewer(q: &StateQuery) -> Viewer {
    if q.view.as_deref() == Some("screen") {
        Viewer::BigScreen
    } else {
        Viewer::Host
    }
}

/// The remote's state (`view=host`, the default) or the big screen's (`view=screen`). A screen
/// session reads only `view=screen`.
async fn host_state(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, Query(q): Query<StateQuery>) -> PResult<Response> {
    let (s, role) = host_as(&state, &code, &headers).await?;
    // pa13a: one part of the host's view (a front desk guest's conversation), host only
    if let Some(key) = q.view.as_deref().filter(|v| v.starts_with("guest:")) {
        if role == super::HostRole::Screen {
            return Err(screen_only());
        }
        state.pocket.touch(&code);
        return Ok(Json(super::host_detail_json(&s, key, Utc::now())?).into_response());
    }
    let viewer = host_viewer(&q);
    if role == super::HostRole::Screen && viewer != Viewer::BigScreen {
        return Err(screen_only());
    }
    state.pocket.touch(&code);
    Ok(state_response(&s, &viewer, &q))
}

async fn host_action(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, Json(req): Json<ActionRequest>) -> PResult<Response> {
    host(&state, &code, &headers).await?;
    super::act(&state, &code, &Viewer::Host, &req.name, &req.body).await?;
    let s = pocket(&state, &code).await?;
    Ok(Json(super::view_json(&s, &Viewer::Host, Utc::now())).into_response())
}

/// pa14: one photo from a guest, the raw file as the body (`Content-Type` is ignored: the type
/// comes from the file's first bytes) and the caption in `X-Caption` (URI-encoded). 201 with the
/// guest's view and `photo: {id}`. Refused before anything is stored when it's over the wall's
/// per-photo size (413 `too_big`).
async fn photo_upload(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, body: axum::body::Body) -> PResult<Response> {
    use http_body_util::BodyExt;
    let s = pocket(&state, &code).await?;
    let caps = super::wall::wall_caps(&s)?;
    let p = guest(&state, &code, &headers).await?.ok_or_else(signed_out)?;
    if !state.pocket.limits.photo(&code, &p.id) {
        // One photo every 3 s after a burst of 10: the page waits this long and sends again
        let mut res = PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", "Slow down a little: wait a few seconds before the next photo.").into_response();
        res.headers_mut().insert(header::RETRY_AFTER, axum::http::HeaderValue::from_static("3"));
        return Ok(res);
    }
    let caption = super::wall::header_caption(&s.spec, headers.get("x-caption").map(|v| v.as_bytes()))?;
    let max = caps.photo_bytes.min(super::wall::UPLOAD_LIMIT as u64);
    let declared = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > max) {
        return Err(super::wall::too_big(max));
    }
    // A slot first (pa14 QA F2): the body is read only once one is free, so 20 guests at once
    // never hold 20 photos in memory. A busy minute ends in the same `slow_down` as the rate.
    let slot = tokio::time::timeout(std::time::Duration::from_secs(super::wall::UPLOAD_WAIT_SECS), super::wall::UPLOADS.acquire()).await;
    let Ok(Ok(_slot)) = slot else {
        let mut res = PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", "Lots of photos are going up right now: wait a few seconds and send it again.").into_response();
        res.headers_mut().insert(header::RETRY_AFTER, axum::http::HeaderValue::from_static("3"));
        return Ok(res);
    };
    let bytes = match http_body_util::Limited::new(body, max as usize).collect().await {
        Ok(b) => b.to_bytes(),
        Err(e) if e.downcast_ref::<http_body_util::LengthLimitError>().is_some() => return Err(super::wall::too_big(max)),
        Err(_) => return Err(PocketError::new(StatusCode::BAD_REQUEST, "broken_photo", "That photo didn't arrive whole. Try sending it again.")),
    };
    let id = super::wall::add_photo(&state, &code, &p.id, bytes, caption).await?;
    let s = pocket(&state, &code).await?;
    let mut v = super::view_json(&s, &Viewer::Guest(p.id), Utc::now());
    v["photo"] = json!({ "id": id });
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// pa14: one photo's bytes. The host key or a host or screen link (cookie or bearer) first, else
/// the guest cookie; the Wall decides what each may see (404 for anything else).
async fn photo_get(State(state): State<AppState>, Path((code, id)): Path<(String, String)>, headers: HeaderMap) -> PResult<Response> {
    let s = pocket(&state, &code).await?;
    super::wall::wall_caps(&s)?;
    let host = match host_credential(&code, &headers) {
        Some(key) => super::host_role(&state, &s, key).await?,
        None => None,
    };
    let viewer = match host {
        Some(super::HostRole::Host) => Viewer::Host,
        Some(super::HostRole::Screen) => Viewer::BigScreen,
        None => Viewer::Guest(guest(&state, &code, &headers).await?.ok_or_else(signed_out)?.id),
    };
    super::wall::photo_response(&state, &s, &id, &viewer, &headers).await
}

#[derive(Debug, Deserialize)]
pub struct PlayerRef {
    pub player_id: String,
}

async fn host_remove(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, Json(req): Json<PlayerRef>) -> PResult<Response> {
    host(&state, &code, &headers).await?;
    super::remove_player(&state, &code, &req.player_id).await?;
    let s = pocket(&state, &code).await?;
    Ok(Json(super::view_json(&s, &Viewer::Host, Utc::now())).into_response())
}

/// The one-time reset code, shown once. The answer names nothing else about the player.
async fn host_reset_pin(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap, Json(req): Json<PlayerRef>) -> PResult<Json<Value>> {
    host(&state, &code, &headers).await?;
    let (reset, expires_at) = super::reset_pin(&state, &code, &req.player_id).await?;
    Ok(Json(json!({ "code": reset, "expires_at": expires_at })))
}

async fn host_end(State(state): State<AppState>, Path(code): Path<String>, headers: HeaderMap) -> PResult<Json<Value>> {
    host(&state, &code, &headers).await?;
    let s = super::end(&state, &code).await?;
    Ok(Json(super::view_json(&s, &Viewer::Host, Utc::now())))
}

/// Who a WebSocket is for, checked again whenever keys may have changed.
#[derive(Clone)]
enum WsWho {
    Guest { key: String, id: String },
    Host { key: String, screen: bool },
}

impl WsWho {
    fn viewer(&self) -> Viewer {
        match self {
            WsWho::Guest { id, .. } => Viewer::Guest(id.clone()),
            WsWho::Host { screen: true, .. } => Viewer::BigScreen,
            WsWho::Host { .. } => Viewer::Host,
        }
    }

    /// Whose sockets count together against [`super::sockets::PER_VIEWER`]: one guest, or one
    /// host credential (the host key or one screen session).
    fn slot_key(&self) -> String {
        match self {
            WsWho::Guest { id, .. } => format!("g:{id}"),
            WsWho::Host { key, .. } => format!("h:{key}"),
        }
    }

    async fn still_valid(&self, state: &AppState, code: &str) -> bool {
        match self {
            WsWho::Guest { key, id } => matches!(super::guest_for_key(state, code, key).await, Ok(Some(p)) if &p.id == id),
            WsWho::Host { key, .. } => match super::snapshot(state, code).await {
                Ok(Some(s)) => matches!(super::host_role(state, &s, key).await, Ok(Some(_))),
                _ => false,
            },
        }
    }

    /// The host removed this guest (not a PIN reset or a rotated host key).
    async fn removed(&self, state: &AppState, code: &str) -> bool {
        match self {
            WsWho::Guest { id, .. } => matches!(state.db.pocket_player(code, id).await, Ok(Some(p)) if p.removed_at.is_some()),
            WsWho::Host { .. } => false,
        }
    }
}

/// Live state: `{"type":"state", …the state JSON}` on every change this viewer can see,
/// `{"type":"removed"}` when the host removed this guest, `{"type":"signed_out"}` when the key
/// otherwise stops working (PIN reset, host key rotated), `{"type":"gone"}` when the pocket is
/// deleted. The host's remote and big screen pass `?view=host` / `?view=screen` with the host key
/// or a link session; a screen session gets 403 `screen_only` for `view=host`.
///
/// pa12 #14: a pocket holds at most [`super::sockets::PER_POCKET`] open sockets and one guest or
/// host credential [`super::sockets::PER_VIEWER`]; past that the upgrade is refused with 429
/// `slow_down`, and the page keeps up by polling `state` instead.
async fn ws(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
    Query(q): Query<StateQuery>,
    upgrade: WebSocketUpgrade,
) -> PResult<Response> {
    let s = pocket(&state, &code).await?;
    let who = match q.view.as_deref() {
        Some(view @ ("host" | "screen")) => {
            let key = host_credential(&code, &headers).ok_or_else(not_host)?;
            let role = super::host_role(&state, &s, key).await?.ok_or_else(not_host)?;
            if role == super::HostRole::Screen && view != "screen" {
                return Err(screen_only());
            }
            WsWho::Host { key: key.to_string(), screen: view == "screen" }
        }
        _ => {
            let (key, p) = guest_with_key(&state, &code, &headers).await?.ok_or_else(signed_out)?;
            WsWho::Guest { key, id: p.id }
        }
    };
    let slot = state
        .pocket
        .sockets
        .take(&code, &who.slot_key())
        .ok_or_else(|| PocketError::new(StatusCode::TOO_MANY_REQUESTS, "slow_down", super::limits::POCKET_BUSY).with(json!({ "limit": "sockets" })))?;
    // The slot moves into the socket's task (or drops with an upgrade that never completes)
    // pocket-telegram relay: a page that offered [`WS_PROTOCOL`] gets it back (never the key); one
    // that offered none gets no subprotocol, as before
    Ok(upgrade.protocols([WS_PROTOCOL]).max_message_size(WS_MAX_MESSAGE).on_upgrade(move |socket| serve_ws(socket, state, code, who, slot)))
}

fn ws_state(s: &Snapshot, viewer: &Viewer) -> Value {
    let mut v = super::view_json(s, viewer, Utc::now());
    v["type"] = json!("state");
    v
}

/// Sends one frame, giving up after `within`: false when it failed or timed out, and the caller
/// then returns, which drops (closes) the socket.
async fn send_within<S>(socket: &mut S, msg: Message, within: Duration) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    use futures::SinkExt;
    matches!(tokio::time::timeout(within, socket.send(msg)).await, Ok(Ok(())))
}

async fn send(socket: &mut WebSocket, msg: Message) -> bool {
    send_within(socket, msg, WS_SEND_TIMEOUT).await
}

fn frame(v: Value) -> Message {
    Message::Text(v.to_string())
}

async fn serve_ws(mut socket: WebSocket, state: AppState, code: String, who: WsWho, _slot: super::sockets::Slot) {
    let mut rx = state.pocket.subscribe(&code);
    let viewer = who.viewer();
    let mut last = Value::Null;
    let mut ping = tokio::time::interval(WS_PING);
    ping.tick().await;
    let mut send_state = true;
    loop {
        if send_state {
            send_state = false;
            match super::snapshot(&state, &code).await {
                Ok(Some(s)) => {
                    let mut v = ws_state(&s, &viewer);
                    // pa12 SE4: only a change this viewer can see is news; the version alone (another
                    // guest's private step) or a clock-only field isn't, so the frame doesn't go out
                    let cmp = v["seen"].clone();
                    if cmp != last {
                        last = cmp;
                        if !send(&mut socket, frame(v.take())).await {
                            return;
                        }
                    }
                }
                Ok(None) => {
                    send(&mut socket, frame(json!({ "type": "gone" }))).await;
                    return;
                }
                Err(_) => {}
            }
        }
        tokio::select! {
            sig = rx.recv() => match sig {
                Ok(super::Signal::Changed(_)) | Err(RecvError::Lagged(_)) => send_state = true,
                Ok(super::Signal::Revoked(_)) => {
                    if !who.still_valid(&state, &code).await {
                        // A removed guest gets its own frame, so the page shows "removed" at once
                        let kind = if who.removed(&state, &code).await { "removed" } else { "signed_out" };
                        if send(&mut socket, frame(json!({ "type": kind }))).await {
                            send(&mut socket, Message::Close(None)).await;
                        }
                        return;
                    }
                }
                Ok(super::Signal::Deleted) | Err(RecvError::Closed) => {
                    if send(&mut socket, frame(json!({ "type": "gone" }))).await {
                        send(&mut socket, Message::Close(None)).await;
                    }
                    return;
                }
            },
            _ = ping.tick() => {
                // pa12 L1: "Make your own" turned off closes a made pocket's open sockets too
                if super::hidden(&state, &code).await {
                    if send(&mut socket, frame(json!({ "type": "gone" }))).await {
                        send(&mut socket, Message::Close(None)).await;
                    }
                    return;
                }
                if !send(&mut socket, Message::Ping(Vec::new())).await {
                    return;
                }
            }
            msg = socket.recv() => match msg {
                // Pages act over POST; anything they send here is ignored
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    /// pocket-telegram owner UI: `/tg/` takes only a plain join code, from either key.
    #[test]
    fn the_tg_start_param_is_one_plain_join_code() {
        for (q, want) in [
            ("tgWebAppStartParam=abcdef", Some("abcdef")),
            ("startapp=abcdef", Some("abcdef")),
            ("tgWebAppStartParam=abcdef&startapp=abcdef", Some("abcdef")),
            ("x=1&tgWebAppStartParam=k2m3n4&y=2", Some("k2m3n4")),
            ("tgWebAppStartParam=ab%63def", Some("abcdef")),
        ] {
            assert_eq!(tg_start_code(q).as_deref(), want, "{q}");
        }
        for q in [
            "",
            "x=abcdef",
            "tgWebAppStartParam=",
            "tgWebAppStartParam=ABCDEF",
            "tgWebAppStartParam=abcde",
            "tgWebAppStartParam=abcdefg",
            "tgWebAppStartParam=abcdei",
            "tgWebAppStartParam=abcde1",
            "tgWebAppStartParam=abcdef%23host%3Dk",
            "tgWebAppStartParam=k1YS5leGFtcGxlL2FiY2RlZg",
            "tgWebAppStartParam=abcdef&startapp=bcdefg",
            "tgWebAppStartParam=abcdef&tgWebAppStartParam=x",
            "tgwebappstartparam=abcdef",
            "tgWebAppStartParam=%2e%2e%2fabc",
        ] {
            assert_eq!(tg_start_code(q), None, "{q}");
        }
        // The script's own code rule is keys.rs's alphabet and length
        assert!(TG_SCRIPT.contains("/^[abcdefghjkmnpqrstuvwxyz23456789]{6}$/"));
        assert!(!TG_PAGE.contains("<script>") && !TG_PAGE.contains("style"), "the CSP takes no inline script or style");
    }

    fn fwd(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    /// pocket-telegram relay: a socket's key is a `kwnt-key.<key>` subprotocol, read only beside
    /// `kwnt-pocket` (the one the box answers), in one header or several, with spaces or not.
    #[test]
    fn a_socket_key_is_read_from_the_subprotocols_only_beside_kwnt_pocket() {
        let mut two = HeaderMap::new();
        two.append(header::SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static("kwnt-key.abc_-9"));
        two.append(header::SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static("kwnt-pocket"));
        assert_eq!(ws_key(&two), Some("abc_-9"), "two headers");
        for (raw, want) in [
            ("kwnt-pocket, kwnt-key.abc", Some("abc")),
            ("kwnt-key.abc,kwnt-pocket", Some("abc")),
            ("chat, kwnt-pocket ,  kwnt-key.K3y", Some("K3y")),
            ("kwnt-key.abc", None),
            ("kwnt-pocket", None),
            ("kwnt-pocket, kwnt-key.", None),
            ("kwnt-pocketx, kwnt-key.abc", None),
            ("kwnt-pocket, xkwnt-key.abc", None),
            ("", None),
        ] {
            assert_eq!(ws_key(&fwd(&[("sec-websocket-protocol", raw)])), want, "{raw:?}");
        }
        assert_eq!(ws_key(&HeaderMap::new()), None);
        // Constants the page (Iris's bridge) must use
        assert_eq!((GUEST_KEY_HEADER, WS_PROTOCOL, WS_KEY_PREFIX), ("x-pocket-key", "kwnt-pocket", "kwnt-key."));
        // A key is base64url: every character is allowed in a subprotocol token
        assert!(keys::new_key().bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }

    fn at(ip: &str) -> Option<SocketAddr> {
        Some(SocketAddr::new(ip.parse().unwrap(), 40000))
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn trusted_proxies_parse_addresses_and_ranges() {
        let (p, bad) = TrustedProxies::parse(" 172.17.0.1 , 10.0.0.0/8,fd00::/8,, ::ffff:192.0.2.1, nope, 1.2.3.4/33, 1.2.3.0/x ");
        assert_eq!(bad, vec!["nope", "1.2.3.4/33", "1.2.3.0/x"]);
        for a in ["172.17.0.1", "10.1.2.3", "fd12::1", "192.0.2.1", "::ffff:172.17.0.1"] {
            assert!(p.contains(ip(a)), "{a}");
        }
        for a in ["172.17.0.2", "11.0.0.1", "fe80::1", "192.0.2.2"] {
            assert!(!p.contains(ip(a)), "{a}");
        }
        let (p, _) = TrustedProxies::parse("172.16.0.0/12");
        assert!(p.contains(ip("172.31.255.1")) && !p.contains(ip("172.32.0.1")));
        assert_eq!(TrustedProxies::parse(""), (TrustedProxies::default(), vec![]));
        let (all, _) = TrustedProxies::parse("0.0.0.0/0");
        assert!(all.contains(ip("8.8.8.8")) && !all.contains(ip("::2")));
    }

    #[test]
    fn a_trusted_proxy_names_the_guest_like_loopback_does() {
        let none = TrustedProxies::default();
        let (docker, _) = TrustedProxies::parse("172.17.0.1");
        let h = fwd(&[("x-forwarded-for", "203.0.113.5")]);
        // Unset: only loopback is a proxy (behind docker the bridge was every visitor's address)
        assert_eq!(client_ip_via(at("172.17.0.1"), &h, &none), ip("172.17.0.1"));
        assert_eq!(client_ip_via(at("127.0.0.1"), &h, &none), ip("203.0.113.5"));
        // Set to the bridge: its header names the visitor, also when the peer is IPv6-mapped
        assert_eq!(client_ip_via(at("172.17.0.1"), &h, &docker), ip("203.0.113.5"));
        assert_eq!(client_ip_via(at("::ffff:172.17.0.1"), &h, &docker), ip("203.0.113.5"));
        let cf = fwd(&[("cf-connecting-ip", "198.51.100.9"), ("x-forwarded-for", "203.0.113.5")]);
        assert_eq!(client_ip_via(at("172.17.0.1"), &cf, &docker), ip("198.51.100.9"));
        // Anyone else's headers count for nothing
        assert_eq!(client_ip_via(at("203.0.113.77"), &cf, &docker), ip("203.0.113.77"));
        // What a visitor typed sits left of what the proxy added, so it can't pick its bucket
        let spoof = fwd(&[("x-forwarded-for", "1.1.1.1, 203.0.113.5")]);
        assert_eq!(client_ip_via(at("172.17.0.1"), &spoof, &docker), ip("203.0.113.5"));
        let chain = fwd(&[("x-forwarded-for", "203.0.113.5, 172.17.0.1, 127.0.0.1")]);
        assert_eq!(client_ip_via(at("172.17.0.1"), &chain, &docker), ip("203.0.113.5"));
        // Nothing usable: the proxy's own address
        for junk in ["", "not-an-ip", "172.17.0.1"] {
            let h = fwd(&[("x-forwarded-for", junk)]);
            assert_eq!(client_ip_via(at("172.17.0.1"), &h, &docker), ip("172.17.0.1"), "{junk:?}");
        }
        assert_eq!(client_ip_via(at("172.17.0.1"), &HeaderMap::new(), &docker), ip("172.17.0.1"));
    }

    #[test]
    fn the_page_csp_names_frames_objects_and_workers() {
        // pa12 P1 (security-review.md G2): the page may frame only its own origin (the app
        // documents), never an object, and is still never framed itself.
        let parts: Vec<&str> = CSP.split("; ").collect();
        for d in [
            "default-src 'self'",
            "frame-src 'self'",
            "object-src 'none'",
            "worker-src 'self'",
            "frame-ancestors 'none'",
            "base-uri 'none'",
        ] {
            assert!(parts.contains(&d), "{d} missing from {CSP}");
        }
        assert!(!CSP.contains("unsafe") && !CSP.contains('*') && !CSP.contains("http"), "{CSP}");
    }

    fn files(name: &str) -> Option<Cow<'static, [u8]>> {
        match name {
            "g-3f9a1c.js" => Some(Cow::Borrowed(b"console.log(1)")),
            "g-77aa01.css" => Some(Cow::Borrowed(b"body{}")),
            "inter-guest-0b1c.woff2" => Some(Cow::Borrowed(b"wOF2")),
            "index.html" => Some(Cow::Borrowed(b"<!doctype html>")),
            _ => None,
        }
    }

    #[tokio::test]
    async fn hashed_files_are_immutable_with_their_type() {
        for (name, mime) in [
            ("g-3f9a1c.js", "application/javascript; charset=utf-8"),
            ("g-77aa01.css", "text/css; charset=utf-8"),
            ("inter-guest-0b1c.woff2", "font/woff2"),
        ] {
            let res = page_file_response(name, files);
            assert_eq!(res.status(), StatusCode::OK, "{name}");
            assert_eq!(res.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
            assert_eq!(res.headers()[header::CONTENT_TYPE], mime);
            assert!(!to_bytes(res.into_body(), usize::MAX).await.unwrap().is_empty());
        }
    }

    #[test]
    fn the_page_itself_and_anything_outside_the_folder_are_404() {
        // `..%2Fx` reaches the handler decoded as `../x`
        for name in ["index.html", "../x", "..", "a/g-3f9a1c.js", "a\\g-3f9a1c.js", "..\\x.js", ".hidden.js", "g-0000.js", "x.exe", "noext", ""] {
            let res = page_file_response(name, files);
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{name:?}");
            assert!(res.headers().get(header::CACHE_CONTROL).is_none(), "{name:?}: the gate adds no-store");
        }
    }

    /// santa-first-screen-preload: text files that compress, under names no other test uses (the gzip cache is
    /// per name, like the build's hashed files).
    fn big_files(name: &str) -> Option<Cow<'static, [u8]>> {
        let body = match name {
            "g-gz1.js" => "export const santa = () => document.title;\n".repeat(200),
            "g-gz2.css" => ".card{padding:1rem;border-radius:12px}\n".repeat(200),
            "g-gz3.svg" => "<svg><path d=\"M0 0L10 10\"/></svg>\n".repeat(50),
            "g-gz4.js" => "x".to_owned(),
            "inter-gz5.woff2" => "wOF2".repeat(500),
            _ => return None,
        };
        Some(Cow::Owned(body.into_bytes()))
    }

    fn gunzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).unwrap();
        out
    }

    #[tokio::test]
    async fn a_phone_that_takes_gzip_gets_scripts_and_styles_gzipped() {
        for (name, mime) in [("g-gz1.js", "application/javascript; charset=utf-8"), ("g-gz2.css", "text/css; charset=utf-8"), ("g-gz3.svg", "image/svg+xml")] {
            let raw = big_files(name).unwrap().into_owned();
            // Twice: the second answer comes from the cache and is the same
            for _ in 0..2 {
                let res = page_file_response_for(name, big_files, true);
                assert_eq!(res.status(), StatusCode::OK, "{name}");
                assert_eq!(res.headers()[header::CONTENT_ENCODING], "gzip", "{name}");
                assert_eq!(res.headers()[header::VARY], "accept-encoding", "{name}");
                assert_eq!(res.headers()[header::CONTENT_TYPE], mime);
                assert_eq!(res.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
                let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
                assert!(body.len() * 4 < raw.len(), "{name}: {} of {}", body.len(), raw.len());
                assert_eq!(gunzip(&body), raw, "{name}");
            }
            // A phone that doesn't take gzip gets the file as it is, still marked as varying
            let res = page_file_response_for(name, big_files, false);
            assert!(res.headers().get(header::CONTENT_ENCODING).is_none(), "{name}");
            assert_eq!(res.headers()[header::VARY], "accept-encoding", "{name}");
            assert_eq!(to_bytes(res.into_body(), usize::MAX).await.unwrap(), raw);
        }
        // A font is never gzipped, and a file gzip doesn't shrink goes out as it is
        for name in ["inter-gz5.woff2", "g-gz4.js"] {
            let res = page_file_response_for(name, big_files, true);
            assert_eq!(res.status(), StatusCode::OK, "{name}");
            assert!(res.headers().get(header::CONTENT_ENCODING).is_none(), "{name}");
            assert_eq!(to_bytes(res.into_body(), usize::MAX).await.unwrap(), big_files(name).unwrap().into_owned(), "{name}");
        }
        assert!(page_file_response_for("inter-gz5.woff2", big_files, true).headers().get(header::VARY).is_none());
        // gzip never opens a name the folder doesn't serve
        for name in ["index.html", "../g-gz1.js", "g-missing.js", "manifest.json"] {
            let res = page_file_response_for(name, big_files, true);
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{name}");
            assert!(res.headers().get(header::CONTENT_ENCODING).is_none(), "{name}");
        }
    }

    #[test]
    fn accept_encoding_is_read_as_browsers_send_it() {
        let takes = |values: &[&str]| {
            let mut h = HeaderMap::new();
            for v in values {
                h.append(header::ACCEPT_ENCODING, HeaderValue::from_str(v).unwrap());
            }
            accepts_gzip(&h)
        };
        let yes: [&[&str]; 6] = [&["gzip, deflate, br"], &["br, GZIP"], &["gzip;q=0.5"], &["deflate", "gzip"], &["br;q=1.0, gzip; q=0.8"], &["gzip;q=x"]];
        for yes in yes {
            assert!(takes(yes), "{yes:?}");
        }
        let no: [&[&str]; 9] = [&[], &[""], &["br"], &["identity"], &["x-gzip"], &["gzip;q=0"], &["deflate, gzip; Q=0.000"], &["*"], &["gzipped"]];
        for no in no {
            assert!(!takes(no), "{no:?}");
        }
    }

    /// santa-gone-page: the gone page is the bundle with exactly `{"gone":true}`, 404 and no-cache;
    /// with no bundle, the bare placeholder (no script, no style).
    #[tokio::test]
    async fn a_gone_code_gets_the_page_with_only_the_gone_boot() {
        let page: &'static [u8] = br#"<html><body><div id="app"></div><script type="application/json" id="pocket-boot">null</script><script src="/p/_a/g-1.js"></script></body></html>"#;
        let res = gone_response(Some(Cow::Borrowed(page)));
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
        let html = String::from_utf8(to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap();
        assert!(html.contains(r#"id="pocket-boot">{"gone":true}</script>"#), "{html}");
        assert!(html.ends_with(r#"<script src="/p/_a/g-1.js"></script></body></html>"#));
        let res = gone_response(None);
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let html = String::from_utf8(to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap();
        assert!(html.contains("Not found") && !html.contains("<script") && !html.contains("style="), "{html}");
    }

    #[test]
    fn the_boot_json_cannot_close_its_script() {
        let page = r#"<html><body><div id="app"></div><script type="application/json" id="pocket-boot">null</script><script src="/p/_a/g-1.js"></script></body></html>"#;
        let evil = json!({ "pocket": { "title": "</script><script>alert(1)</script><!-- & \u{2028}" } });
        let out = fill_boot(page, &evil);
        let open = r#"<script type="application/json" id="pocket-boot">"#;
        let start = out.find(open).unwrap() + open.len();
        let end = start + out[start..].find("</script>").unwrap();
        let slot = &out[start..end];
        assert!(!slot.contains('<') && !slot.contains('>') && !slot.contains('&') && !slot.contains('\u{2028}'), "{slot}");
        assert_eq!(serde_json::from_str::<Value>(slot).unwrap(), evil, "the page reads back the same JSON");
        assert!(out.ends_with(r#"<script src="/p/_a/g-1.js"></script></body></html>"#));
        assert_eq!(out.matches("</script>").count(), 2);
        // No slot: the page goes out as built
        assert_eq!(fill_boot("<html></html>", &evil), "<html></html>");
    }

    // santa-first-screen-preload: the shape of the guest build's page and manifest (vite 6, from a real build).
    const INDEX: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Join the quiz</title>
    <script type="module" crossorigin src="/p/_a/g-CLOlplx-.js"></script>
    <link rel="stylesheet" crossorigin href="/p/_a/g-C217eN2_.css">
  </head>
  <body>
    <div id="app"></div>
    <script type="application/json" id="pocket-boot">null</script>
  </body>
</html>
"#;
    const MANIFEST: &str = r#"{
      "_g-BelQZJRj.js": { "file": "g-BelQZJRj.js", "name": "view", "imports": ["index.html"] },
      "_g-Bsx4iv6B.js": { "file": "g-Bsx4iv6B.js", "name": "pin", "imports": ["index.html"] },
      "_g-screen-CiV1uodV.js": { "file": "g-screen-CiV1uodV.js", "name": "screen-kit", "css": ["g-screen-DDnNgybH.css"] },
      "index.html": { "file": "g-CLOlplx-.js", "name": "index", "src": "index.html", "isEntry": true,
        "dynamicImports": ["src/wall/screen-wall.ts", "src/screen/screen.ts", "src/remote/remote.ts", "src/santa/santa.ts", "src/wall/wall.ts"],
        "css": ["g-C217eN2_.css"], "assets": ["inter-guest-7Mrhzw1r.woff2"] },
      "src/santa/santa.ts": { "file": "g-BaJmXTTC.js", "name": "santa", "src": "src/santa/santa.ts", "isDynamicEntry": true,
        "imports": ["index.html", "_g-Bsx4iv6B.js"] },
      "src/wall/wall.ts": { "file": "g-DlP3H-VQ.js", "name": "wall", "src": "src/wall/wall.ts", "isDynamicEntry": true,
        "imports": ["index.html", "_g-Bsx4iv6B.js", "_g-BelQZJRj.js"], "css": ["g-CPZ3uKF4.css"], "dynamicImports": ["src/wall/screen-wall.ts"] },
      "src/wall/screen-wall.ts": { "file": "g-screen-ClYKpdd6.js", "isDynamicEntry": true, "imports": ["_g-screen-CiV1uodV.js", "index.html"] },
      "src/remote/remote.ts": { "file": "g-remote-alofVdEF.js", "isDynamicEntry": true, "imports": ["index.html"], "css": ["g-remote-CWpfJJ_H.css"] }
    }"#;
    const SANTA_LINKS: &str = r#"<link rel="modulepreload" crossorigin href="/p/_a/g-BaJmXTTC.js"><link rel="modulepreload" crossorigin href="/p/_a/g-Bsx4iv6B.js">"#;

    fn santa_boot(title: &str) -> Value {
        json!({ "api": 1, "pocket": { "code": "k7m2q9", "kit": "santa", "title": title }, "view": null })
    }

    #[test]
    fn a_santa_page_names_its_chunks_before_the_entry_asks() {
        let links = kit_preloads_from(Some(MANIFEST.as_bytes()), INDEX);
        // The Santa chunk and the chunk it imports; not the entry (already in the page) or anything lazy
        assert_eq!(links["santa"], SANTA_LINKS);
        let page = live_page(INDEX, &links["santa"], &santa_boot("Office Santa"));
        let head = &page[..page.find("</head>").unwrap()];
        assert!(head.ends_with(&format!("<link rel=\"stylesheet\" crossorigin href=\"/p/_a/g-C217eN2_.css\">\n  {SANTA_LINKS}")), "{page}");
        // Otherwise today's page, byte for byte
        assert_eq!(page.replacen(SANTA_LINKS, "", 1), fill_boot(INDEX, &santa_boot("Office Santa")));
    }

    #[test]
    fn a_kit_chunk_brings_its_imports_and_css_but_not_its_lazy_imports() {
        let links = kit_preloads_from(Some(MANIFEST.as_bytes()), INDEX);
        assert_eq!(
            links["wall"],
            concat!(
                r#"<link rel="modulepreload" crossorigin href="/p/_a/g-DlP3H-VQ.js">"#,
                r#"<link rel="modulepreload" crossorigin href="/p/_a/g-Bsx4iv6B.js">"#,
                r#"<link rel="modulepreload" crossorigin href="/p/_a/g-BelQZJRj.js">"#,
                r#"<link rel="preload" as="style" crossorigin href="/p/_a/g-CPZ3uKF4.css">"#,
            )
        );
        // The manifest has no gather, desk or queue chunk here: no links for them, and none for the quiz
        assert_eq!(links.len(), 2, "{links:?}");
        assert!(!links.values().any(|l| l.contains("g-screen-") || l.contains("g-remote-") || l.contains("g-CLOlplx-")));
    }

    #[tokio::test]
    async fn a_quiz_and_a_build_without_the_manifest_are_unchanged_and_a_gone_page_only_gains_the_generic_preview() {
        let links = kit_preloads_from(Some(MANIFEST.as_bytes()), INDEX);
        let quiz = json!({ "api": 1, "pocket": { "code": "k7m2q9", "kit": "quiz", "title": "Pub quiz" }, "view": null });
        let quiz_links = links.get("quiz").map_or("", String::as_str);
        assert_eq!(live_page(INDEX, quiz_links, &quiz), fill_boot(INDEX, &quiz));
        // No manifest, or one that isn't JSON: no links for any kit, the page as today
        for manifest in [None, Some(&b"not json"[..]), Some(&b"{}"[..]), Some(&b"[]"[..])] {
            assert!(kit_preloads_from(manifest, INDEX).is_empty(), "{manifest:?}");
        }
        assert_eq!(live_page(INDEX, "", &santa_boot("Office Santa")), fill_boot(INDEX, &santa_boot("Office Santa")));
        // A page without a </head> goes out as fill_boot makes it
        assert_eq!(live_page("<body></body>", SANTA_LINKS, &santa_boot("x")), fill_boot("<body></body>", &santa_boot("x")));
        // The gone page is the bundle with the gone boot and nothing else but the generic link
        // preview (pocket-whatsapp): no kit preloads, no image, nothing about the code
        let gone = gone_response(Some(Cow::Borrowed(INDEX.as_bytes())));
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
        let body = String::from_utf8(to_bytes(gone.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap();
        assert_eq!(body, fill_boot(&preview_head(INDEX, PREVIEW_TITLE, PREVIEW_LINE, None), &gone_boot()));
        assert!(!body.contains("modulepreload") && !body.contains("og:image"), "{body}");
    }

    #[test]
    fn a_hostile_title_or_manifest_name_cannot_add_a_link() {
        let links = kit_preloads_from(Some(MANIFEST.as_bytes()), INDEX);
        let evil = r#"</head><link rel="modulepreload" href="//evil.example/x.js"></script><script>alert(1)</script>"#;
        let page = live_page(INDEX, &links["santa"], &santa_boot(evil));
        assert_eq!(page.matches("<link").count(), 3, "the entry's CSS and the two Santa links: {page}");
        assert_eq!(page.matches("</head>").count(), 1);
        assert!(!page.contains("evil.example/x.js\""), "{page}");
        // Only plain file names from the manifest become links
        let bad = json!({
            "src/santa/santa.ts": { "file": "g-ok1.js", "imports": ["a", "b", "c", "d", "e", "f"], "css": ["x\" onload=\"alert(1).css", "g-ok2.css"] },
            "a": { "file": "//evil.example/x.js" }, "b": { "file": "../x.js" }, "c": { "file": "x y.js" },
            "d": { "file": "index.html" }, "e": { "file": "javascript:alert(1)" }, "f": { "file": 7 }
        });
        assert_eq!(
            kit_preload_links(&bad, INDEX, "src/santa/santa.ts"),
            r#"<link rel="modulepreload" crossorigin href="/p/_a/g-ok1.js"><link rel="preload" as="style" crossorigin href="/p/_a/g-ok2.css">"#
        );
        // An import loop ends
        let looped = json!({ "src/santa/santa.ts": { "file": "g-a.js", "imports": ["_b"] }, "_b": { "file": "g-b.js", "imports": ["src/santa/santa.ts", "_b"] } });
        assert_eq!(kit_preload_links(&looped, INDEX, "src/santa/santa.ts").matches("<link").count(), 2);
    }

    #[test]
    fn this_build_names_a_chunk_for_every_kit_or_none_without_a_page() {
        // CI embeds the real guest build: a renamed kit file, or a build without its manifest, fails here instead of
        // quietly dropping the preload. A build with no guest page has nothing to preload.
        let links = kit_preloads();
        if has_page() {
            assert!(page_asset(PAGE_MANIFEST).is_some(), "the guest build writes manifest.json");
            for (kit, _) in KIT_CHUNKS {
                assert!(links.get(kit).is_some_and(|l| l.starts_with(r#"<link rel="modulepreload" crossorigin href="/p/_a/g-"#)), "{kit}: {links:?}");
            }
            // The manifest itself is never a page file
            assert_eq!(page_file_response(PAGE_MANIFEST, page_asset).status(), StatusCode::NOT_FOUND);
        } else {
            assert!(links.is_empty());
        }
    }

    /// A sink that never takes anything: a phone that stopped reading.
    struct Stuck;

    impl futures::Sink<Message> for Stuck {
        type Error = std::convert::Infallible;
        fn poll_ready(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
            std::task::Poll::Pending
        }
        fn start_send(self: std::pin::Pin<&mut Self>, _: Message) -> Result<(), Self::Error> {
            Ok(())
        }
        fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
            std::task::Poll::Pending
        }
        fn poll_close(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
            std::task::Poll::Pending
        }
    }

    /// pa12 #14: a send that can't go out gives up after the limit instead of waiting for good.
    #[tokio::test]
    async fn a_stuck_send_gives_up_after_the_limit() {
        let started = std::time::Instant::now();
        assert!(!send_within(&mut Stuck, frame(json!({ "type": "state" })), Duration::from_millis(50)).await);
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(50) && took < Duration::from_secs(5), "{took:?}");
        // A reader that keeps up gets the frame
        let mut sent: Vec<Message> = Vec::new();
        assert!(send_within(&mut sent, Message::Ping(Vec::new()), Duration::from_millis(50)).await);
        assert_eq!(sent.len(), 1);
        assert_eq!(WS_SEND_TIMEOUT, Duration::from_secs(10));
    }

    // ---- pocket-whatsapp: the link preview ----

    const PREVIEW_INDEX: &str = r#"<!doctype html><html lang="en"><head><meta charset="utf-8" /><title>Join the quiz</title><script type="module" src="/p/_a/g-1.js"></script></head><body><div id="app"></div><script type="application/json" id="pocket-boot">null</script></body></html>"#;

    fn meta(html: &str, prop: &str) -> Option<String> {
        let key = format!(r#"property="{prop}" content=""#);
        let at = html.find(&key)? + key.len();
        Some(html[at..at + html[at..].find('"')?].to_string())
    }

    #[test]
    fn a_live_page_names_its_pocket_in_the_preview() {
        let img = "https://box.example.ts.net/p/_a/og-pocket-1.png";
        let page = preview_head(PREVIEW_INDEX, &preview_title("Lisbon trip"), preview_line("split", &json!({}), false), Some(img));
        assert!(page.contains("<title>Lisbon trip</title>") && !page.contains("Join the quiz"), "{page}");
        assert_eq!(page.matches("<title>").count(), 1);
        assert_eq!(meta(&page, "og:title").as_deref(), Some("Lisbon trip"));
        assert_eq!(meta(&page, "og:description").as_deref(), Some("Split the trip costs. No account needed."));
        assert_eq!(meta(&page, "og:type").as_deref(), Some("website"));
        assert_eq!(meta(&page, "og:image").as_deref(), Some(img));
        assert_eq!(meta(&page, "og:image:width").as_deref(), Some("1200"));
        assert_eq!(meta(&page, "og:image:height").as_deref(), Some("630"));
        // All in the head, before the build's own `</head>`; the boot slot and body are untouched
        assert!(page.find("og:image").unwrap() < page.find("</head>").unwrap());
        assert!(page.ends_with(r#"</head><body><div id="app"></div><script type="application/json" id="pocket-boot">null</script></body></html>"#));
        // Then the boot fills as before
        let filled = live_page(&page, "", &json!({ "pocket": { "title": "Lisbon trip" } }));
        assert!(filled.contains(r#"id="pocket-boot">{"pocket":{"title":"Lisbon trip"}}</script>"#), "{filled}");
        // No `</head>`: as built
        assert_eq!(preview_head("<body></body>", "x", "y", Some(img)), "<body></body>");
    }

    #[test]
    fn a_preview_title_cannot_break_out_of_the_head() {
        let evil = "\"><script>alert(1)</script><title>x</title>' & </head>";
        let page = preview_head(PREVIEW_INDEX, &preview_title(evil), PREVIEW_LINE, Some("https://h/\"><script>"));
        let head = &page[..page.find("</head>").unwrap()];
        assert!(!head.contains("<script>alert") && !head.contains("<title>x"), "{head}");
        assert_eq!(page.matches("</head>").count(), 1);
        assert_eq!(page.matches("<title>").count(), 1);
        assert!(head.contains("<title>&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&lt;title&gt;x&lt;/title&gt;&#39; &amp; &lt;/head&gt;</title>"), "{head}");
        assert!(meta(&page, "og:image").unwrap().contains("&quot;&gt;&lt;script&gt;"));
        // One line, at most 80 characters, never empty
        assert_eq!(preview_title("  Office\n\tSanta\u{0}2026  "), "Office Santa 2026");
        assert_eq!(preview_title(" \n "), PREVIEW_TITLE);
        let long = preview_title(&"é".repeat(200));
        assert_eq!(long.chars().count(), PREVIEW_TITLE_MAX + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn every_kit_has_a_fixed_preview_line() {
        let none = json!({});
        assert_eq!(preview_line("split", &none, false), "Split the trip costs. No account needed.");
        assert_eq!(preview_line("santa", &none, false), "Join the Secret Santa draw. No account needed.");
        assert_eq!(preview_line("gather", &json!({ "face": "rsvp" }), false), "Say if you're coming. No account needed.");
        assert_eq!(preview_line("gather", &json!({ "face": "vote" }), false), "Cast your vote. No account needed.");
        assert_eq!(preview_line("desk", &json!({ "mode": "booking" }), false), "Book a time. No account needed.");
        assert_eq!(preview_line("nope", &none, false), PREVIEW_LINE);
        assert_eq!(preview_line("split", &none, true), "This pocket app has ended.");
        for kit in super::super::kits::kit_ids() {
            let line = preview_line(kit, &none, false);
            assert!(line.ends_with("No account needed."), "{kit}: {line}");
        }
    }

    #[tokio::test]
    async fn a_gone_page_has_a_preview_that_names_nothing() {
        let res = gone_response(Some(Cow::Borrowed(PREVIEW_INDEX.as_bytes())));
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let html = String::from_utf8(to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap();
        assert!(html.contains("<title>A kwant pocket app</title>") && !html.contains("Join the quiz"), "{html}");
        assert_eq!(meta(&html, "og:title").as_deref(), Some(PREVIEW_TITLE));
        assert_eq!(meta(&html, "og:description").as_deref(), Some(PREVIEW_LINE));
        assert_eq!(meta(&html, "og:image"), None);
        assert!(html.contains(r#"id="pocket-boot">{"gone":true}</script>"#));
    }

    #[test]
    fn the_preview_image_url_uses_the_host_the_visitor_used() {
        let none = TrustedProxies::default();
        let (docker, _) = TrustedProxies::parse("172.17.0.1");
        let wifi = fwd(&[("host", "192.168.1.20:8787")]);
        assert_eq!(preview_origin(at("192.168.1.30"), &wifi, &none, None).as_deref(), Some("http://192.168.1.20:8787"));
        // A stranger's forwarded headers don't count; Host does
        let spoof = fwd(&[("host", "192.168.1.20:8787"), ("x-forwarded-host", "evil.example"), ("x-forwarded-proto", "https")]);
        assert_eq!(preview_origin(at("203.0.113.5"), &spoof, &none, None).as_deref(), Some("http://192.168.1.20:8787"));
        assert_eq!(preview_origin(None, &spoof, &none, None).as_deref(), Some("http://192.168.1.20:8787"));
        // Loopback (a local tunnel) and a listed proxy do; the first of a chain
        let proxied = fwd(&[("host", "127.0.0.1:8787"), ("x-forwarded-host", "Kwant.JumpIn.Games, inner"), ("x-forwarded-proto", "https")]);
        assert_eq!(preview_origin(at("127.0.0.1"), &proxied, &none, None).as_deref(), Some("https://kwant.jumpin.games"));
        assert_eq!(preview_origin(at("172.17.0.1"), &proxied, &docker, None).as_deref(), Some("https://kwant.jumpin.games"));
        assert_eq!(preview_origin(at("172.17.0.1"), &proxied, &none, None).as_deref(), Some("http://127.0.0.1:8787"));
        // No forwarded scheme: https for the box's own address and tunnel names
        let own = fwd(&[("host", "pockets.example.com")]);
        assert_eq!(preview_origin(at("127.0.0.1"), &own, &none, Some("https://Pockets.example.com/")).as_deref(), Some("https://pockets.example.com"));
        assert_eq!(preview_origin(at("127.0.0.1"), &own, &none, Some("https://other.example.com")).as_deref(), Some("http://pockets.example.com"));
        let funnel = fwd(&[("host", "box.tail1234.ts.net")]);
        assert_eq!(preview_origin(at("127.0.0.1"), &funnel, &none, None).as_deref(), Some("https://box.tail1234.ts.net"));
        let quick = fwd(&[("host", "a-b-c.trycloudflare.com:443")]);
        assert_eq!(preview_origin(at("127.0.0.1"), &quick, &none, None).as_deref(), Some("https://a-b-c.trycloudflare.com:443"));
        // A host that isn't one: no image at all
        for bad in ["evil.example/x", "a b", "\"x", "user@host", ".dot", ""] {
            let h = fwd(&[("host", bad)]);
            assert_eq!(preview_origin(at("192.168.1.30"), &h, &none, None), None, "{bad:?}");
        }
        assert_eq!(preview_origin(at("192.168.1.30"), &HeaderMap::new(), &none, None), None);
        // A trusted proxy's odd scheme is ignored
        let odd = fwd(&[("host", "box.lan"), ("x-forwarded-proto", "javascript")]);
        assert_eq!(preview_origin(at("127.0.0.1"), &odd, &none, None).as_deref(), Some("http://box.lan"));
    }

    #[tokio::test]
    async fn the_preview_image_is_a_small_wide_png_anyone_can_fetch() {
        // PNG signature, then IHDR's width and height
        assert_eq!(&PREVIEW_PNG[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&PREVIEW_PNG[12..16], b"IHDR");
        let w = u32::from_be_bytes(PREVIEW_PNG[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(PREVIEW_PNG[20..24].try_into().unwrap());
        assert_eq!((w, h), PREVIEW_IMAGE_SIZE);
        assert!(w >= 300, "WhatsApp shows a large card from 300 px wide");
        assert!(PREVIEW_PNG.len() < 300 * 1024, "WhatsApp drops images over 300 KB: {}", PREVIEW_PNG.len());
        // Served as one of the page's files, with no cookie or header needed
        let res = page_file_response_for(PREVIEW_IMAGE, page_or_preview_asset, true);
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "image/png");
        assert!(res.headers().get(header::CONTENT_ENCODING).is_none());
        assert_eq!(to_bytes(res.into_body(), usize::MAX).await.unwrap().as_ref(), PREVIEW_PNG);
        assert_eq!(page_file_response_for("og-pocket-0.png", |_| None, true).status(), StatusCode::NOT_FOUND);
    }
}
