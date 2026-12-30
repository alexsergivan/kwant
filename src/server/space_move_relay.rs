//! The Mac's side of a move (away P1b): this kwant signs in to the person's own kwant server,
//! previews a move, and carries it out as a job. The app only ever talks to 127.0.0.1; the
//! server's session secret stays in `<data_dir>/move-servers.json` (mode 0600) and is never in a
//! response, a log line or a tracing field.
//!
//! - `GET/POST /api/move/servers`, `DELETE /api/move/servers/:id`: servers this Mac signed in
//!   to with a one-time link (`POST {server}/api/auth/session`, the `kwnt_token` cookie).
//! - `GET /api/spaces/:id/move/preview?server=[&name=]`: `move.json` as an archive made now would
//!   carry it, plus what stands in the way (`problems`) and which bots are mid-turn (`running`).
//!   Writes nothing.
//! - `POST /api/spaces/:id/move/start|now|stop`, `GET …/move/status`: the job. It goes `waiting`
//!   → `pausing` (the hold) → `uploading` (the archive written straight into the import request)
//!   → `checking` (the server's counts through `finish_move`) → `done`; or `failed` / `stopped`.
//!
//! **The hold.** From `pausing` on, `spaces.moved_to` holds the server URL with an empty
//! `moved_space_id` ("moving"), so every check that stops a moved space (routines, turns, chat,
//! Telegram) stops this one too, and a restart can see it: [`recover_after_restart`] lifts every
//! hold at startup and the job reads `failed` / `interrupted`. Failure, stop and interruption
//! lift it as `back` does and delete the half copy on the server; a delete that can't reach the
//! server waits in `<data_dir>/move-pending.json` for the next start, status call or startup.
#![allow(clippy::result_large_err)]

use super::space_move::{self, Progress, Refusal};
use super::move_seal;
use super::AppState;
use crate::db::space_move::Counts;
use crate::db::spaces::SpaceId;
use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

const SERVERS_FILE: &str = "move-servers.json";
const PENDING_FILE: &str = "move-pending.json";
/// Health and sign-in checks give up after this.
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);
/// Smaller calls to the server (session, spaces list, deleting a half copy).
const CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the hold waits for stopped turns to end before it makes the archive anyway.
const TURNS_GRACE: Duration = Duration::from_secs(20);
/// A finished job's status is shown this long, then it reads `none`.
const KEEP_FINISHED: Duration = Duration::from_secs(3600);
/// Status calls retry pending deletes at most this often.
const RETRY_EVERY: Duration = Duration::from_secs(30);

const NOT_LOCAL: &str = "Only the kwant app on this computer can do this.";

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into(), "code": code }))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!(error = %e, "move relay failed");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on this computer; nothing was changed.")
}

fn is_local(headers: &HeaderMap, peer: &Option<ConnectInfo<SocketAddr>>) -> bool {
    super::auth::is_local(headers, peer.as_ref().map(|c| c.0.ip()))
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn short_id(prefix: &str) -> String {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}{}", &u[..16])
}

// --- Links and names ------------------------------------------------------------------------

/// The server's base URL (scheme, host, port) and the one-time code from a pasted sign-in link:
/// `https://host[:port]/#kwnt_token=kl1.…` (or `http://`), or a bare code with `url` beside it.
/// The link may come with words around it (the whole line `kwnt signin-link` prints, or both lines
/// `kwnt serve` prints at start-up, the listening address first): the first whitespace-separated
/// http(s):// token that carries a code is the link.
pub fn parse_link(link: &str, url: Option<&str>) -> Option<(String, String)> {
    let link = link.trim();
    let good_code = |c: &str| !c.is_empty() && c.len() <= 512 && !c.chars().any(|ch| ch.is_whitespace() || ch.is_control());
    if !link.contains("://") {
        if !link.starts_with("kl1.") || !good_code(link) {
            return None;
        }
        return Some((base_url(url?.trim())?, link.to_string()));
    }
    let (link, code) = link.split_whitespace().find_map(|t| {
        let lower = t.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return None;
        }
        let parsed = url::Url::parse(t).ok()?;
        let code = parsed
            .fragment()
            .into_iter()
            .chain(parsed.query())
            .flat_map(|part| part.split('&'))
            .find_map(|kv| kv.strip_prefix("kwnt_token="))?;
        let code = percent_decode(code);
        good_code(&code).then_some((t, code))
    })?;
    Some((base_url(link)?, code))
}

/// `scheme://host[:port]` of an http(s) URL.
fn base_url(raw: &str) -> Option<String> {
    let u = url::Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(u.origin().ascii_serialization())
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default()
}

/// The word the app shows as {server}: the host without port, and a name's first label only
/// ("home-mini" from `home-mini.tail1234.ts.net`). An IP address stays whole.
pub fn server_name(url: &str) -> String {
    match url::Url::parse(url).ok().as_ref().and_then(url::Url::host) {
        Some(url::Host::Domain(d)) => d.split('.').next().filter(|l| !l.is_empty()).unwrap_or(d).to_string(),
        Some(url::Host::Ipv4(ip)) => ip.to_string(),
        Some(url::Host::Ipv6(ip)) => ip.to_string(),
        None => url.to_string(),
    }
}

// --- Servers this Mac signed in to ----------------------------------------------------------

/// The session secret: never printed, never in a response.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredServer {
    id: String,
    url: String,
    name: String,
    secret: Secret,
    added_at: String,
    #[serde(default)]
    last_ok_at: Option<String>,
    #[serde(default = "yes")]
    signed_in: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ServersFile {
    #[serde(default)]
    servers: Vec<StoredServer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PendingDelete {
    server_url: String,
    server_space_id: String,
    space_id: String,
    since: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PendingFile {
    #[serde(default)]
    pending: Vec<PendingDelete>,
}

/// What a server said just now.
#[derive(Debug, Clone, Default)]
struct Check {
    reachable: bool,
    app: Option<String>,
    version: Option<String>,
    /// `None` when it wasn't asked (unreachable)
    signed_in: Option<bool>,
}

/// A test hook: the job stops at `at` (`"uploading"` before the request, `"checking"` after the
/// import answered), says so on `reached`, and goes on at `release` (or a stop).
#[doc(hidden)]
#[derive(Debug)]
pub struct Gate {
    pub at: &'static str,
    pub reached: Notify,
    pub release: Notify,
}

/// Move jobs, the servers file and the HTTP client, in `AppState::moves`.
pub struct Moves {
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    files: tokio::sync::Mutex<()>,
    /// Built on first use: a client loads the TLS root store, and a relay nobody uses costs
    /// nothing at idle (fresh-machine `idle_anon_mb`).
    client: OnceLock<reqwest::Client>,
    last_retry: Mutex<Option<Instant>>,
    gate: Mutex<Option<Arc<Gate>>>,
}

impl Default for Moves {
    fn default() -> Self {
        Self {
            jobs: Mutex::default(),
            files: tokio::sync::Mutex::default(),
            client: OnceLock::new(),
            last_retry: Mutex::default(),
            gate: Mutex::default(),
        }
    }
}

impl std::fmt::Debug for Moves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Moves").finish_non_exhaustive()
    }
}

impl Moves {
    /// The HTTP client for the person's servers, built the first time a server is reached.
    fn client(&self) -> &reqwest::Client {
        self.client.get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(CHECK_TIMEOUT)
                .build()
                .unwrap_or_default()
        })
    }

    /// Sets the test gate (see [`Gate`]).
    #[doc(hidden)]
    pub fn set_gate(&self, at: &'static str) -> Arc<Gate> {
        let g = Arc::new(Gate { at, reached: Notify::new(), release: Notify::new() });
        *self.gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(g.clone());
        g
    }

    fn job(&self, space: &str) -> Option<Arc<Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).get(space).cloned()
    }

    /// A job runs for `space` right now.
    fn live(&self, space: &str) -> bool {
        self.job(space).is_some_and(|j| !j.ended())
    }

    fn cookie(s: &StoredServer) -> String {
        format!("kwnt_token={}", s.secret.0)
    }

    async fn health(&self, url: &str) -> Check {
        let resp = self.client().get(format!("{url}/api/health")).timeout(CHECK_TIMEOUT).send().await;
        let Ok(resp) = resp else { return Check::default() };
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        Check {
            reachable: true,
            app: body.get("app").and_then(Value::as_str).map(str::to_string),
            version: body.get("version").and_then(Value::as_str).map(str::to_string),
            signed_in: None,
        }
    }

    /// Health, then whether the session still counts as the person.
    async fn check(&self, s: &StoredServer) -> Check {
        let mut c = self.health(&s.url).await;
        if !c.reachable {
            return c;
        }
        let resp = self
            .client()
            .get(format!("{}/api/auth/status", s.url))
            .header(header::COOKIE, Self::cookie(s))
            .timeout(CHECK_TIMEOUT)
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                let body: Value = r.json().await.unwrap_or(Value::Null);
                c.signed_in = Some(body.get("person_authenticated").and_then(Value::as_bool).unwrap_or(false));
            }
            Ok(r) if r.status() == StatusCode::UNAUTHORIZED => c.signed_in = Some(false),
            Ok(_) => {}
            Err(_) => c.reachable = false,
        }
        c
    }

    fn servers_path(data_dir: &std::path::Path) -> PathBuf {
        data_dir.join(SERVERS_FILE)
    }

    fn pending_path(data_dir: &std::path::Path) -> PathBuf {
        data_dir.join(PENDING_FILE)
    }
}

/// Reads a JSON file of ours; a missing one is empty.
fn read_json<T: Default + for<'de> Deserialize<'de>>(path: &std::path::Path) -> std::io::Result<T> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// Writes it whole or not at all, mode 0600.
fn write_json<T: Serialize>(path: &std::path::Path, value: &T) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    super::auth::write_private(&tmp, &text)?;
    std::fs::rename(&tmp, path)
}

async fn load_servers(state: &AppState) -> std::io::Result<ServersFile> {
    let _g = state.moves.files.lock().await;
    read_json(&Moves::servers_path(&state.config.data_dir))
}

/// Changes the servers file under its lock.
async fn edit_servers<R>(state: &AppState, f: impl FnOnce(&mut ServersFile) -> R) -> std::io::Result<R> {
    let _g = state.moves.files.lock().await;
    let path = Moves::servers_path(&state.config.data_dir);
    let mut file: ServersFile = read_json(&path)?;
    let r = f(&mut file);
    write_json(&path, &file)?;
    Ok(r)
}

async fn find_server(state: &AppState, id: &str) -> std::io::Result<Option<StoredServer>> {
    Ok(load_servers(state).await?.servers.into_iter().find(|s| s.id == id))
}

/// Remembers what a check saw (`last_ok_at`, `signed_in`).
async fn note_checks(state: &AppState, seen: &[(String, Check)]) {
    let now = now_rfc3339();
    let res = edit_servers(state, |file| {
        for s in &mut file.servers {
            if let Some((_, c)) = seen.iter().find(|(id, _)| *id == s.id) {
                if c.reachable {
                    s.last_ok_at = Some(now.clone());
                }
                if let Some(si) = c.signed_in {
                    s.signed_in = si;
                }
            }
        }
    })
    .await;
    if let Err(e) = res {
        tracing::warn!(error = %e, "couldn't note server checks");
    }
}

fn server_view(s: &StoredServer, c: &Check) -> Value {
    json!({
        "id": s.id,
        "url": s.url,
        "name": s.name,
        "version": c.version,
        "reachable": c.reachable,
        "signed_in": c.signed_in.unwrap_or(s.signed_in),
        "added_at": s.added_at,
        "last_ok_at": s.last_ok_at,
    })
}

/// `GET /api/move/servers`: every server, checked just now (in parallel, 3 s each).
pub async fn list_servers(State(state): State<AppState>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let file = match load_servers(&state).await {
        Ok(f) => f,
        Err(e) => return internal(e),
    };
    let checks = futures::future::join_all(file.servers.iter().map(|s| state.moves.check(s))).await;
    let seen: Vec<(String, Check)> = file.servers.iter().map(|s| s.id.clone()).zip(checks.iter().cloned()).collect();
    note_checks(&state, &seen).await;
    let file = load_servers(&state).await.unwrap_or(file);
    let servers: Vec<Value> = file
        .servers
        .iter()
        .map(|s| {
            let c = seen.iter().find(|(id, _)| *id == s.id).map(|(_, c)| c.clone()).unwrap_or_default();
            server_view(s, &c)
        })
        .collect();
    Json(json!({ "servers": servers })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct AddServerBody {
    #[serde(default)]
    pub link: String,
    pub url: Option<String>,
}

/// The `kwnt_token` value from a `Set-Cookie` header.
fn session_from(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| c.split(';').next()?.trim().strip_prefix("kwnt_token=").map(str::to_string))
        .filter(|s| !s.is_empty())
}

/// `POST /api/move/servers {link, url?}`: signs in with a one-time link and keeps the session.
pub async fn add_server(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(body): Json<AddServerBody>,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let Some((url, code)) = parse_link(&body.link, body.url.as_deref()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_link",
            "That isn't a sign-in link. Make one on your server (kwnt signin-link) and paste all of it.",
        );
    };
    let name = server_name(&url);
    let health = state.moves.health(&url).await;
    if !health.reachable {
        return error(StatusCode::BAD_GATEWAY, "unreachable", format!("{name} didn't answer. Check that kwant runs there and that this Mac can reach it."));
    }
    if health.app.as_deref() != Some("kwnt") {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "not_kwant", format!("{name} answered, but it isn't a kwant server."));
    }
    let resp = state
        .moves
        .client()
        .post(format!("{url}/api/auth/session"))
        .json(&json!({ "token": code }))
        .timeout(CALL_TIMEOUT)
        .send()
        .await;
    let resp = match resp {
        Ok(r) => r,
        Err(_) => return error(StatusCode::BAD_GATEWAY, "unreachable", format!("{name} stopped answering while this Mac signed in.")),
    };
    let status = resp.status();
    if status == StatusCode::UNAUTHORIZED {
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        return if body.get("reason").and_then(Value::as_str) == Some("link_used_or_expired") {
            error(StatusCode::CONFLICT, "link_used", "This sign-in link was already used or has expired. Make a new one on your server.")
        } else {
            error(StatusCode::CONFLICT, "link_wrong", "Your server doesn't know this sign-in link. Copy it again, all of it.")
        };
    }
    let secret = match (status.is_success(), session_from(resp.headers())) {
        (true, Some(s)) => Secret(s),
        _ => {
            tracing::warn!(status = %status, "sign-in to a move server gave no session");
            return error(StatusCode::BAD_GATEWAY, "unreachable", format!("{name} answered the sign-in without a session."));
        }
    };
    let now = now_rfc3339();
    let added = edit_servers(&state, |file| {
        let fresh = StoredServer {
            id: short_id("srv_"),
            url: url.clone(),
            name: name.clone(),
            secret,
            added_at: now.clone(),
            last_ok_at: Some(now.clone()),
            signed_in: true,
        };
        match file.servers.iter_mut().find(|s| s.url == url) {
            Some(old) => {
                let replaced = std::mem::replace(old, StoredServer { id: old.id.clone(), ..fresh });
                (old.clone(), Some(replaced))
            }
            None => {
                file.servers.push(fresh.clone());
                (fresh, None)
            }
        }
    })
    .await;
    let (server, replaced) = match added {
        Ok(v) => v,
        Err(e) => return internal(e),
    };
    if let Some(old) = replaced.filter(|o| o.secret != server.secret) {
        // The session it replaces isn't needed any more
        end_session(&state, &old).await;
    }
    tracing::info!(server = %server.url, id = %server.id, "signed in to a move server");
    let c = Check { reachable: true, app: health.app, version: health.version, signed_in: Some(true) };
    (StatusCode::CREATED, Json(server_view(&server, &c))).into_response()
}

/// Best effort: ends this Mac's session on the server.
async fn end_session(state: &AppState, s: &StoredServer) {
    let _ = state
        .moves
        .client()
        .delete(format!("{}/api/auth/session", s.url))
        .header(header::COOKIE, Moves::cookie(s))
        .timeout(CHECK_TIMEOUT)
        .send()
        .await;
}

/// `DELETE /api/move/servers/:id`: forgets the server and ends the session there (best effort).
pub async fn delete_server(
    State(state): State<AppState>,
    Path(id): Path<String>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let removed = edit_servers(&state, |file| {
        let at = file.servers.iter().position(|s| s.id == id.trim())?;
        Some(file.servers.remove(at))
    })
    .await;
    match removed {
        Ok(Some(s)) => {
            end_session(&state, &s).await;
            tracing::info!(server = %s.url, id = %s.id, "forgot a move server");
            Json(json!({ "deleted": true })).into_response()
        }
        Ok(None) => error(StatusCode::NOT_FOUND, "no_server", "This Mac doesn't know that server."),
        Err(e) => internal(e),
    }
}

// --- Preview --------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    #[serde(default)]
    pub server: String,
    /// The name it would have on the server (after a `name_clash`).
    pub name: Option<String>,
}

/// The server's space names, without the half copies this space left there (they are deleted
/// before the import). `None` when the server didn't answer.
async fn server_space_names(state: &AppState, s: &StoredServer, space: &SpaceId) -> Option<Vec<String>> {
    let pending = pending_for(state, &s.url).await;
    let mut names = Vec::new();
    for q in ["", "?archived=1"] {
        let resp = state
            .moves
            .client()
            .get(format!("{}/api/spaces{q}", s.url))
            .header(header::COOKIE, Moves::cookie(s))
            .timeout(CALL_TIMEOUT)
            .send()
            .await
            .ok()
            .filter(|r| r.status().is_success())?;
        let list: Vec<Value> = resp.json().await.ok()?;
        for v in list {
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let ours = v.pointer("/moved_in/source_space_id").and_then(Value::as_str) == Some(space.as_str())
                || pending.iter().any(|p| p.server_space_id == id);
            if !ours {
                names.extend(v.get("name").and_then(Value::as_str).map(str::to_string));
            }
        }
    }
    Some(names)
}

/// The space's bots with a running turn.
async fn running_bots(state: &AppState, space: &SpaceId) -> Vec<Value> {
    state
        .db
        .list_kwants(space)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|k| state.turns.has_job(&k.id))
        .map(|k| json!({ "kwant_id": k.id, "name": k.name }))
        .collect()
}

fn problem(code: &str, message: String) -> Value {
    json!({ "code": code, "error": message })
}

/// `GET /api/spaces/:id/move/preview?server=`: what a move would carry and what stands in its way.
pub async fn preview(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<PreviewQuery>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    let current = match state.db.get_space(&space).await {
        Ok(Some(s)) => s,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "no such space"),
        Err(e) => return internal(e),
    };
    let server = match find_server(&state, q.server.trim()).await {
        Ok(Some(s)) => s,
        Ok(None) => return error(StatusCode::NOT_FOUND, "no_server", "This Mac doesn't know that server."),
        Err(e) => return internal(e),
    };
    let target_name = q.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&current.name).to_string();
    let header = match space_move::preview_header(&state, &space, current.name.clone(), current.icon.clone(), current.color.clone()).await {
        Ok(h) => h,
        Err(r) => return r,
    };
    let check = state.moves.check(&server).await;
    note_checks(&state, &[(server.id.clone(), check.clone())]).await;
    let name = &server.name;
    let mac_version = env!("CARGO_PKG_VERSION");
    let mut problems = Vec::new();
    if !check.reachable {
        problems.push(problem("unreachable", format!("{name} didn't answer. Check that kwant runs there and that this Mac can reach it.")));
    } else {
        if check.signed_in == Some(false) {
            problems.push(problem("signed_out", format!("This Mac is signed out of {name}. Paste a new sign-in link from it.")));
        }
        let server_version = check.version.clone().unwrap_or_default();
        let old = match (space_move::version_tuple(&server_version), space_move::version_tuple(mac_version)) {
            (Some(s), Some(m)) => s < m,
            _ => true,
        };
        if old {
            let mut p = problem("too_old", format!("{name} runs kwant {server_version}. Update it to {mac_version} or newer, then try again."));
            p["server_version"] = json!(server_version);
            p["mac_version"] = json!(mac_version);
            problems.push(p);
        }
        if check.signed_in == Some(true) {
            if let Some(names) = server_space_names(&state, &server, &space).await {
                if names.iter().any(|n| n.eq_ignore_ascii_case(&target_name)) {
                    let mut p = problem("name_clash", format!("{name} already has a space called \"{target_name}\". Pick another name for it there."));
                    p["name"] = json!(target_name);
                    problems.push(p);
                }
            }
        }
    }
    match state.db.space_moved_to(&space).await {
        Ok(Some(to)) => {
            let msg = if to.is_moving() {
                format!("This space is moving to {} right now.", server_name(&to.server_url))
            } else {
                format!("This space runs on {} already.", server_name(&to.server_url))
            };
            problems.push(problem("space_moved", msg));
        }
        Ok(None) => {}
        Err(e) => return internal(e),
    }
    if current.archived_at.is_some() {
        problems.push(problem("archived", "This space is archived. Restore it first.".to_string()));
    }
    let running = running_bots(&state, &space).await;
    let server_json = json!({
        "id": server.id,
        "url": server.url,
        "name": server.name,
        "version": check.version,
        "reachable": check.reachable,
        "signed_in": check.signed_in.unwrap_or(server.signed_in),
    });
    Json(json!({ "header": header, "server": server_json, "problems": problems, "running": running })).into_response()
}

// --- The job --------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct JobState {
    state: &'static str,
    waiting_for: Vec<Value>,
    files_total_bytes: Option<i64>,
    counts: Option<Counts>,
    server_space_id: Option<String>,
    /// What came of the keys (away P1c): `{sent, opened, left, refused?}`, names only.
    keys: Option<Value>,
    error: Option<Value>,
    ended_at: Option<Instant>,
}

struct Job {
    move_id: String,
    server: Value,
    started_at: String,
    cancel: CancellationToken,
    go_now: AtomicBool,
    now: Notify,
    progress: Progress,
    st: Mutex<JobState>,
    ended: tokio::sync::watch::Sender<bool>,
}

impl Job {
    fn new(server: Value) -> Self {
        Self {
            move_id: short_id("mv_"),
            server,
            started_at: now_rfc3339(),
            cancel: CancellationToken::new(),
            go_now: AtomicBool::new(false),
            now: Notify::new(),
            progress: Progress::default(),
            st: Mutex::new(JobState { state: "waiting", ..Default::default() }),
            ended: tokio::sync::watch::channel(false).0,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, JobState> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, state: &'static str) {
        self.lock().state = state;
    }

    fn state(&self) -> &'static str {
        self.lock().state
    }

    fn ended(&self) -> bool {
        self.lock().ended_at.is_some()
    }

    fn end(&self, state: &'static str, error: Option<Value>) {
        {
            let mut st = self.lock();
            st.state = state;
            st.error = error;
            st.waiting_for.clear();
            st.ended_at = Some(Instant::now());
        }
        self.ended.send_replace(true);
    }

    fn status(&self) -> Value {
        let st = self.lock();
        json!({
            "state": st.state,
            "move_id": self.move_id,
            "server": self.server,
            "started_at": self.started_at,
            "waiting_for": st.waiting_for,
            "rows_sent": self.progress.rows_sent.load(Ordering::Relaxed),
            "files_done_bytes": self.progress.files_done_bytes.load(Ordering::Relaxed),
            "files_total_bytes": st.files_total_bytes,
            "counts": st.counts,
            "server_space_id": st.server_space_id,
            "keys": st.keys,
            "error": st.error,
        })
    }
}

/// Why a job ended without moving: `None` is a stop.
struct Fail(Option<Value>);

impl Fail {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self(Some(json!({ "code": code, "error": message.into() })))
    }

    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::warn!(error = %e, "move job failed");
        Self::new("internal", "Something went wrong on this computer. The space runs here as before.")
    }

    fn from_body(body: Value) -> Self {
        if body.get("code").and_then(Value::as_str).is_some() {
            Self(Some(body))
        } else {
            Self::internal("a refusal without a code")
        }
    }
}

/// A response's JSON body (a refusal made by P1a's handlers).
async fn response_body(r: Response) -> Value {
    axum::body::to_bytes(r.into_body(), 1024 * 1024).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// What a job did that its end may have to undo.
#[derive(Default)]
struct Undo {
    held: bool,
    imported: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    #[serde(default)]
    pub server: String,
    pub name: Option<String>,
    pub when_idle: Option<bool>,
    /// "enter_again" (the default: the plain move, keys stay) or "send_encrypted" (away P1c:
    /// account keys and connection settings go sealed to the server's move key).
    pub keys: Option<String>,
}

/// `POST /api/spaces/:id/move/start {server, name?, when_idle?, keys?}` → 202 `{move_id}`.
pub async fn start(
    State(state): State<AppState>,
    Path(id): Path<String>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    let current = match state.db.get_space(&space).await {
        Ok(Some(s)) => s,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "no such space"),
        Err(e) => return internal(e),
    };
    let name = body.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    if name.as_ref().is_some_and(|n| n.chars().count() > 60) {
        return error(StatusCode::BAD_REQUEST, "bad_name", "a space name is 1 to 60 characters");
    }
    let seal = match body.keys.as_deref().map(str::trim) {
        None | Some("enter_again") => false,
        Some("send_encrypted") => true,
        Some(_) => return error(StatusCode::BAD_REQUEST, "bad_keys", "keys is \"enter_again\" or \"send_encrypted\"."),
    };
    let server = match find_server(&state, body.server.trim()).await {
        Ok(Some(s)) => s,
        Ok(None) => return error(StatusCode::NOT_FOUND, "no_server", "This Mac doesn't know that server."),
        Err(e) => return internal(e),
    };
    if current.archived_at.is_some() {
        return error(StatusCode::CONFLICT, "archived", "This space is archived. Restore it first.");
    }
    let job = {
        let mut jobs = state.moves.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.get(space.as_str()).is_some_and(|j| !j.ended()) {
            return error(StatusCode::CONFLICT, "move_running", "This space is moving already.");
        }
        let job = Arc::new(Job::new(json!({ "id": server.id, "name": server.name, "url": server.url })));
        jobs.insert(space.as_str().to_string(), job.clone());
        job
    };
    match state.db.space_moved_to(&space).await {
        Ok(None) => {}
        Ok(Some(to)) => {
            state.moves.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(space.as_str());
            let msg = format!("This space runs on {} already.", server_name(&to.server_url));
            return error(StatusCode::CONFLICT, "space_moved", msg);
        }
        Err(e) => {
            state.moves.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(space.as_str());
            return internal(e);
        }
    }
    let move_id = job.move_id.clone();
    let when_idle = body.when_idle.unwrap_or(true);
    tracing::info!(space = %space.as_str(), server = %server.url, move_id = %move_id, seal, "move started");
    tokio::spawn(run(state.clone(), space, job, server, name, when_idle, seal));
    (StatusCode::ACCEPTED, Json(json!({ "move_id": move_id }))).into_response()
}

/// `POST /api/spaces/:id/move/now`: stops the turns it waits for and goes on.
pub async fn now(State(state): State<AppState>, Path(id): Path<String>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    match state.moves.job(space.as_str()) {
        Some(job) if job.state() == "waiting" && !job.ended() => {
            job.go_now.store(true, Ordering::SeqCst);
            job.now.notify_one();
            Json(job.status()).into_response()
        }
        _ => error(StatusCode::CONFLICT, "not_waiting", "The move isn't waiting for anything."),
    }
}

/// `POST /api/spaces/:id/move/stop`: "Stop and keep it here". Answers once the space runs here
/// again (or after 20 s, with the state as it is then).
pub async fn stop(State(state): State<AppState>, Path(id): Path<String>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    let Some(job) = state.moves.job(space.as_str()) else {
        return error(StatusCode::CONFLICT, "not_running", "No move runs for this space.");
    };
    if job.ended() {
        return if job.state() == "done" {
            error(StatusCode::CONFLICT, "too_late", "The move is done; the space runs on the server now.")
        } else {
            error(StatusCode::CONFLICT, "not_running", "No move runs for this space.")
        };
    }
    job.cancel.cancel();
    let mut rx = job.ended.subscribe();
    let _ = tokio::time::timeout(TURNS_GRACE, rx.wait_for(|e| *e)).await;
    if job.state() == "done" {
        return error(StatusCode::CONFLICT, "too_late", "The move is done; the space runs on the server now.");
    }
    Json(job.status()).into_response()
}

/// `GET /api/spaces/:id/move/status`.
pub async fn status(State(state): State<AppState>, Path(id): Path<String>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    retry_pending_soon(&state);
    let space = SpaceId::new(id.trim());
    match state.moves.job(space.as_str()) {
        Some(job) if job.lock().ended_at.is_none_or(|t| t.elapsed() < KEEP_FINISHED) => Json(job.status()).into_response(),
        _ => Json(json!({
            "state": "none", "move_id": null, "server": null, "started_at": null, "waiting_for": [], "rows_sent": false,
            "files_done_bytes": 0, "files_total_bytes": null, "counts": null, "server_space_id": null, "keys": null, "error": null,
        }))
        .into_response(),
    }
}

/// Stops at the test gate when it is set for `at`. A stop there ends the wait.
async fn gate(state: &AppState, job: &Job, at: &'static str) {
    let g = state.moves.gate.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(g) = g.filter(|g| g.at == at) {
        g.reached.notify_one();
        tokio::select! {
            _ = g.release.notified() => {}
            _ = job.cancel.cancelled() => {}
        }
    }
}

async fn run(state: AppState, space: SpaceId, job: Arc<Job>, server: StoredServer, name: Option<String>, when_idle: bool, seal: bool) {
    let mut undo = Undo::default();
    let outcome = drive(&state, &space, &job, &server, Ask { name, when_idle, seal }, &mut undo).await;
    match outcome {
        Ok(()) => {
            tracing::info!(space = %space.as_str(), server = %server.url, "move done");
            job.end("done", None);
        }
        Err(Fail(err)) => {
            let at = job.state();
            clean_up(&state, &space, &server, &mut undo).await;
            let (end, err) = match err {
                None => ("stopped", None),
                Some(mut e) => {
                    e["at"] = json!(at);
                    ("failed", Some(e))
                }
            };
            let code = err.as_ref().and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("stopped").to_string();
            tracing::info!(space = %space.as_str(), server = %server.url, at, code = %code, "move ended without moving");
            job.end(end, err);
        }
    }
}

/// Lifts the hold as `back` does, and deletes the half copy (or keeps it pending).
async fn clean_up(state: &AppState, space: &SpaceId, server: &StoredServer, undo: &mut Undo) {
    if undo.held {
        match state.db.clear_space_moving(space).await {
            Ok(_) => space_move::runs_here_again(state, space).await,
            Err(e) => tracing::warn!(error = %e, space = %space.as_str(), "couldn't lift a move's hold"),
        }
        undo.held = false;
    }
    if let Some(sid) = undo.imported.take() {
        let p = PendingDelete { server_url: server.url.clone(), server_space_id: sid, space_id: space.as_str().to_string(), since: now_rfc3339() };
        if delete_half_copy(state, server, &p).await {
            remove_pending(state, &p).await;
        }
    }
}

/// Asks the server to delete a half copy. True when it's gone, or can't be deleted this way
/// (another space, or one in use there); false when the server must be asked again later.
async fn delete_half_copy(state: &AppState, server: &StoredServer, p: &PendingDelete) -> bool {
    let resp = state
        .moves
        .client()
        .delete(format!("{}/api/spaces/{}/move", server.url, p.server_space_id))
        .header(header::COOKIE, Moves::cookie(server))
        .timeout(CALL_TIMEOUT)
        .send()
        .await;
    match resp {
        Ok(r) if r.status().is_success() || r.status() == StatusCode::NOT_FOUND => {
            tracing::info!(server = %server.url, server_space = %p.server_space_id, "deleted a half copy");
            true
        }
        Ok(r) if r.status() == StatusCode::CONFLICT => {
            let body: Value = r.json().await.unwrap_or(Value::Null);
            let code = body.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
            tracing::warn!(server = %server.url, server_space = %p.server_space_id, code = %code, "a half copy can't be deleted; left as it is");
            true
        }
        Ok(r) => {
            tracing::warn!(server = %server.url, status = %r.status(), "deleting a half copy failed; will retry");
            false
        }
        Err(_) => {
            tracing::warn!(server = %server.url, "the server didn't answer a half copy's delete; will retry");
            false
        }
    }
}

/// What the person asked of a move.
struct Ask {
    name: Option<String>,
    when_idle: bool,
    /// Keys go sealed to the server's move key (away P1c).
    seal: bool,
}

/// The server's public move key, before anything is paused. A server that can't hand one out
/// (an older kwant, or a key file it can't read) fails the move here, while the space still runs.
async fn fetch_move_key(state: &AppState, server: &StoredServer) -> Result<move_seal::PublicMoveKey, Fail> {
    let no_key = || {
        Fail::new(
            "no_move_key",
            format!("{} can't take keys sent encrypted. Move with \"I'll enter them again\", or update kwant there.", server.name),
        )
    };
    let resp = state
        .moves
        .client()
        .get(format!("{}/api/spaces/move/key", server.url))
        .header(header::COOKIE, Moves::cookie(server))
        .timeout(CALL_TIMEOUT)
        .send()
        .await;
    let resp = match resp {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::warn!(server = %server.url, status = %r.status(), "the server handed out no move key");
            return Err(no_key());
        }
        Err(_) => {
            tracing::warn!(server = %server.url, "the server didn't answer for its move key");
            return Err(no_key());
        }
    };
    match resp.json::<move_seal::PublicMoveKey>().await {
        Ok(k) if k.usable() => Ok(k),
        _ => {
            tracing::warn!(server = %server.url, "the server's move key isn't one this kwant can seal to");
            Err(no_key())
        }
    }
}

/// The space's keys sealed to the server's move key, bound to this archive (away P1c).
async fn seal_keys(state: &AppState, space: &SpaceId, to: &move_seal::PublicMoveKey, header: &space_move::Header) -> Result<Vec<u8>, Fail> {
    let mut keys = state.db.move_sealable_keys(space).await.map_err(Fail::internal)?;
    super::hosted_ai::leave_out_of_move(state, &mut keys);
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(&keys).map_err(|_| Fail::internal("the keys couldn't be listed"))?);
    let context = move_seal::archive_context(&header.source.space_id, &header.exported_at);
    let sealed = move_seal::seal(to, &context, keys.covers.len(), &plain).map_err(Fail::internal)?;
    serde_json::to_vec(&sealed).map_err(Fail::internal)
}

async fn drive(state: &AppState, space: &SpaceId, job: &Job, server: &StoredServer, ask: Ask, undo: &mut Undo) -> Result<(), Fail> {
    let Ask { name, when_idle, seal } = ask;
    // Half copies an earlier try left on this server go first, so they never clash by name
    retry_pending(state, Some(&server.url), Some(space)).await;
    sweep_leftovers(state, server, space).await;

    // waiting: a bot mid-turn finishes first (unless `now`)
    if when_idle {
        loop {
            let running = running_bots(state, space).await;
            if running.is_empty() || job.go_now.load(Ordering::SeqCst) {
                break;
            }
            job.lock().waiting_for = running;
            tokio::select! {
                _ = job.cancel.cancelled() => return Err(Fail(None)),
                _ = job.now.notified() => break,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
        job.lock().waiting_for.clear();
    }
    if job.cancel.is_cancelled() {
        return Err(Fail(None));
    }
    let move_key = if seal { Some(fetch_move_key(state, server).await?) } else { None };

    // pausing: the hold
    job.set("pausing");
    match state.db.set_space_moving(space, &server.url).await {
        Ok(true) => undo.held = true,
        Ok(false) => return Err(Fail::new("space_moved", "This space runs somewhere else already.")),
        Err(e) => return Err(Fail::internal(e)),
    }
    super::telegram::stop(state, space.as_str());
    super::telegram::customers::stop(state, space.as_str());
    state.scheduler_wake.notify_one();
    super::spaces::stop_turns(state, space).await;
    let keys = turn_keys(state, space).await;
    let until = Instant::now() + TURNS_GRACE;
    while keys.iter().any(|k| state.turns.has_job(k)) && Instant::now() < until {
        tokio::select! {
            _ = job.cancel.cancelled() => return Err(Fail(None)),
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }

    // uploading
    job.set("uploading");
    let current = match state.db.get_space(space).await {
        Ok(Some(s)) => s,
        Ok(None) => return Err(Fail::new("not_found", "This space was deleted.")),
        Err(e) => return Err(Fail::internal(e)),
    };
    let built = match space_move::build(state, space, current.name, current.icon, current.color).await {
        Ok(b) => b,
        Err(r) => return Err(Fail::from_body(response_body(r).await)),
    };
    state.db.record_move_out(space, &built.header.counts, &built.header.exported_at).await.map_err(Fail::internal)?;
    let total = built.header.counts.file_bytes;
    job.lock().files_total_bytes = Some(total);
    let header_bytes = serde_json::to_vec_pretty(&built.header).map_err(Fail::internal)?;
    let sealed = match &move_key {
        Some(k) => Some(seal_keys(state, space, k, &built.header).await?),
        None => None,
    };
    // What the Done step reads when the server says nothing of keys: they stayed
    let keys_stayed = json!({ "sent": 0, "opened": 0, "left": built.header.left_behind.keys });
    gate(state, job, "uploading").await;
    if job.cancel.is_cancelled() {
        return Err(Fail(None));
    }
    let imported = upload(state, job, server, name.as_deref(), header_bytes, built.rows, sealed, built.files, total).await?;
    let sid = imported.get("space_id").and_then(Value::as_str).unwrap_or_default().to_string();
    let counts: Option<Counts> = imported.get("counts").cloned().and_then(|c| serde_json::from_value(c).ok());
    if sid.is_empty() {
        return Err(Fail::new("bad_archive", "The server's answer to the import made no sense."));
    }
    // From here on a failure deletes the copy; written down first, in case this Mac stops
    undo.imported = Some(sid.clone());
    add_pending(state, PendingDelete { server_url: server.url.clone(), server_space_id: sid.clone(), space_id: space.as_str().to_string(), since: now_rfc3339() })
        .await;
    let Some(counts) = counts else {
        return Err(Fail::new("bad_archive", "The server's answer to the import had no counts."));
    };
    {
        let mut st = job.lock();
        st.counts = Some(counts);
        st.server_space_id = Some(sid.clone());
        st.keys = Some(imported.get("keys").filter(|k| k.is_object()).cloned().unwrap_or(keys_stayed));
        st.state = "checking";
    }
    gate(state, job, "checking").await;
    if job.cancel.is_cancelled() {
        return Err(Fail(None));
    }

    // checking: the server's counts against the archive's, then the space runs there
    match space_move::finish_move(state, space, &server.url, &sid, &counts, true).await {
        Ok(()) => {
            undo.held = false;
            undo.imported = None;
            let p = PendingDelete { server_url: server.url.clone(), server_space_id: sid, space_id: space.as_str().to_string(), since: String::new() };
            remove_pending(state, &p).await;
            Ok(())
        }
        Err(Refusal { body, .. }) => Err(Fail::from_body(body)),
    }
}

/// The turn keys of the space's bots, channels and teams (as `stop_turns` cancels them).
async fn turn_keys(state: &AppState, space: &SpaceId) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    keys.extend(state.db.list_kwants(space).await.unwrap_or_default().into_iter().map(|k| k.id));
    keys.extend(state.db.list_channels(space).await.unwrap_or_default().into_iter().map(|c| c.id));
    keys.extend(state.db.list_teams(space).await.unwrap_or_default().into_iter().map(|t| t.id));
    keys
}

/// Streams the archive into `POST {url}/api/spaces/move/import`; the server's 201 body.
#[allow(clippy::too_many_arguments)]
async fn upload(
    state: &AppState,
    job: &Job,
    server: &StoredServer,
    name: Option<&str>,
    header_bytes: Vec<u8>,
    rows: Vec<(String, Vec<u8>)>,
    sealed: Option<Vec<u8>>,
    files: Vec<space_move::FileEntry>,
    total: i64,
) -> Result<Value, Fail> {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let writer_failed: Arc<Mutex<Option<String>>> = Arc::default();
    // The writer runs on a blocking thread and reports into the job's own counters
    let progress = Arc::new(Progress::default());
    let (wp, wf) = (progress.clone(), writer_failed.clone());
    let writer = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let err_tx = tx.clone();
        let res = space_move::write_archive(space_move::ChanWriter::new(tx), &header_bytes, rows, sealed.as_deref(), files, Some(&wp)).and_then(|mut w| Ok(w.flush()?));
        if let Err(e) = res {
            let gone = matches!(&e, zip::result::ZipError::Io(io) if io.kind() == std::io::ErrorKind::BrokenPipe);
            if !gone {
                *wf.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string());
                let _ = err_tx.blocking_send(Err(std::io::Error::other("the archive couldn't be made")));
            }
        }
    });
    let mut url = format!("{}/api/spaces/move/import", server.url);
    if let Some(n) = name {
        url.push_str("?name=");
        url.push_str(&url::form_urlencoded::byte_serialize(n.as_bytes()).collect::<String>());
    }
    let req = state
        .moves
        .client()
        .post(url)
        .header(header::COOKIE, Moves::cookie(server))
        .header(header::CONTENT_TYPE, "application/zip")
        .body(reqwest::Body::wrap_stream(tokio_stream::wrappers::ReceiverStream::new(rx)))
        .send();
    // Mirror the writer's counters into the job while the request runs
    let mirror = async {
        loop {
            job.progress.rows_sent.store(progress.rows_sent.load(Ordering::Relaxed), Ordering::Relaxed);
            job.progress.files_done_bytes.store(progress.files_done_bytes.load(Ordering::Relaxed), Ordering::Relaxed);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let resp = tokio::select! {
        r = req => r,
        _ = job.cancel.cancelled() => {
            writer.abort();
            return Err(Fail(None));
        }
        _ = mirror => unreachable!("the mirror loop never ends"),
    };
    job.progress.rows_sent.store(progress.rows_sent.load(Ordering::Relaxed), Ordering::Relaxed);
    job.progress.files_done_bytes.store(progress.files_done_bytes.load(Ordering::Relaxed), Ordering::Relaxed);
    let resp = match resp {
        Ok(r) => r,
        Err(_) => {
            let _ = writer.await;
            if let Some(e) = writer_failed.lock().unwrap_or_else(|p| p.into_inner()).take() {
                return Err(Fail::internal(e));
            }
            let done = job.progress.files_done_bytes.load(Ordering::Relaxed) as i64;
            let mb = |n: i64| n / (1024 * 1024);
            let mut f = json!({
                "code": "unreachable",
                "error": format!("{} stopped answering at {} of {} MB.", server.name, mb(done), mb(total)),
            });
            f["files_done_bytes"] = json!(done);
            f["files_total_bytes"] = json!(total);
            return Err(Fail(Some(f)));
        }
    };
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if status == StatusCode::CREATED {
        return Ok(body);
    }
    if status == StatusCode::UNAUTHORIZED {
        let _ = edit_servers(state, |file| {
            if let Some(s) = file.servers.iter_mut().find(|s| s.id == server.id) {
                s.signed_in = false;
            }
        })
        .await;
        return Err(Fail::new("signed_out", format!("This Mac is signed out of {}. Paste a new sign-in link from it.", server.name)));
    }
    tracing::warn!(server = %server.url, status = %status, "the server refused a move import");
    Err(Fail::from_body(body))
}

/// Half copies of `space` the server holds that this Mac doesn't know about (an import that
/// answered while this Mac was gone): deleted, when nothing happened in them there.
async fn sweep_leftovers(state: &AppState, server: &StoredServer, space: &SpaceId) {
    for q in ["", "?archived=1"] {
        let resp = state
            .moves
            .client()
            .get(format!("{}/api/spaces{q}", server.url))
            .header(header::COOKIE, Moves::cookie(server))
            .timeout(CALL_TIMEOUT)
            .send()
            .await;
        let Ok(resp) = resp else { return };
        if !resp.status().is_success() {
            return;
        }
        let list: Vec<Value> = resp.json().await.unwrap_or_default();
        for v in list {
            if v.pointer("/moved_in/source_space_id").and_then(Value::as_str) != Some(space.as_str()) {
                continue;
            }
            let Some(sid) = v.get("id").and_then(Value::as_str) else { continue };
            let p = PendingDelete { server_url: server.url.clone(), server_space_id: sid.to_string(), space_id: space.as_str().to_string(), since: now_rfc3339() };
            delete_half_copy(state, server, &p).await;
        }
    }
}

// --- Pending deletes ------------------------------------------------------------------------

async fn pending_for(state: &AppState, url: &str) -> Vec<PendingDelete> {
    let _g = state.moves.files.lock().await;
    let file: PendingFile = read_json(&Moves::pending_path(&state.config.data_dir)).unwrap_or_default();
    file.pending.into_iter().filter(|p| p.server_url == url).collect()
}

async fn edit_pending(state: &AppState, f: impl FnOnce(&mut PendingFile)) {
    let _g = state.moves.files.lock().await;
    let path = Moves::pending_path(&state.config.data_dir);
    let mut file: PendingFile = read_json(&path).unwrap_or_default();
    f(&mut file);
    let res = if file.pending.is_empty() {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        write_json(&path, &file)
    };
    if let Err(e) = res {
        tracing::warn!(error = %e, "couldn't write the pending half copies");
    }
}

async fn add_pending(state: &AppState, p: PendingDelete) {
    edit_pending(state, |file| {
        if !file.pending.iter().any(|q| q.server_url == p.server_url && q.server_space_id == p.server_space_id) {
            file.pending.push(p);
        }
    })
    .await;
}

async fn remove_pending(state: &AppState, p: &PendingDelete) {
    edit_pending(state, |file| file.pending.retain(|q| !(q.server_url == p.server_url && q.server_space_id == p.server_space_id))).await;
}

/// Deletes the half copies still waiting (all, or one server's). An entry whose move did finish
/// (the space here points at that very copy) is no half copy and is dropped. One whose space has
/// another job running now is left to that job; `own` is the space of the job calling, whose
/// entries are leftovers of its earlier tries.
async fn retry_pending(state: &AppState, only: Option<&str>, own: Option<&SpaceId>) {
    let all: Vec<PendingDelete> = {
        let _g = state.moves.files.lock().await;
        read_json::<PendingFile>(&Moves::pending_path(&state.config.data_dir)).unwrap_or_default().pending
    };
    let servers = load_servers(state).await.unwrap_or_default().servers;
    for p in all.into_iter().filter(|p| only.is_none_or(|u| u == p.server_url)) {
        let space = SpaceId::new(&p.space_id);
        if state.moves.live(space.as_str()) && own.is_none_or(|o| o.as_str() != space.as_str()) {
            continue;
        }
        let finished = state.db.space_moved_to(&space).await.ok().flatten().is_some_and(|m| m.server_url == p.server_url && m.server_space_id == p.server_space_id);
        let gone = match servers.iter().find(|s| s.url == p.server_url) {
            _ if finished => true,
            None => {
                tracing::warn!(server = %p.server_url, "a half copy waits on a server this Mac forgot; dropped");
                true
            }
            Some(s) => delete_half_copy(state, s, &p).await,
        };
        if gone {
            remove_pending(state, &p).await;
        }
    }
}

/// From a status call: retries pending deletes in the background, at most every 30 s.
fn retry_pending_soon(state: &AppState) {
    {
        let mut last = state.moves.last_retry.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < RETRY_EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    if !Moves::pending_path(&state.config.data_dir).exists() {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move { retry_pending(&state, None, None).await });
}

/// At startup, before the scheduler: a hold left by a move this kwant was running when it
/// stopped is lifted (the space runs here as after `back`), that job reads `failed` /
/// `interrupted`, and half copies still waiting are deleted in the background.
pub async fn recover_after_restart(state: &AppState) {
    let held = match state.db.spaces_moving().await {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!(error = %e, "couldn't read the spaces a move was holding");
            Vec::new()
        }
    };
    let servers = load_servers(state).await.unwrap_or_default().servers;
    for (space, url) in held {
        if state.moves.live(space.as_str()) {
            continue;
        }
        match state.db.clear_space_moving(&space).await {
            Ok(_) => space_move::runs_here_again(state, &space).await,
            Err(e) => {
                tracing::warn!(error = %e, space = %space.as_str(), "couldn't lift a move's hold");
                continue;
            }
        }
        let server = servers
            .iter()
            .find(|s| s.url == url)
            .map(|s| json!({ "id": s.id, "name": s.name, "url": s.url }))
            .unwrap_or_else(|| json!({ "id": null, "name": server_name(&url), "url": url }));
        let name = server_name(&url);
        let job = Arc::new(Job::new(server));
        job.end(
            "failed",
            Some(json!({
                "code": "interrupted",
                "error": format!("kwant stopped on this Mac during the move to {name}. The space runs here as before; move it again when you're ready."),
                "at": "pausing",
            })),
        );
        state.moves.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(space.as_str().to_string(), job);
        tracing::info!(space = %space.as_str(), server = %url, "a move was interrupted by a restart; the space runs here again");
    }
    if Moves::pending_path(&state.config.data_dir).exists() {
        let state = state.clone();
        tokio::spawn(async move { retry_pending(&state, None, None).await });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_relay_builds_no_client() {
        // fresh-machine idle_anon_mb: a client loads the TLS root store, so it waits for a move
        let m = Moves::default();
        assert!(m.client.get().is_none());
        let _ = m.client();
        assert!(m.client.get().is_some());
    }

    #[test]
    fn links_parse() {
        assert_eq!(
            parse_link("https://home-mini.tail1234.ts.net:8799/#kwnt_token=kl1.abc_DEF-1", None),
            Some(("https://home-mini.tail1234.ts.net:8799".into(), "kl1.abc_DEF-1".into()))
        );
        assert_eq!(parse_link("  http://192.168.1.20:8799/#kwnt_token=kl1.x  ", None), Some(("http://192.168.1.20:8799".into(), "kl1.x".into())));
        assert_eq!(parse_link("https://kwant.example/some/path?x=1#kwnt_token=kl1.y", None), Some(("https://kwant.example".into(), "kl1.y".into())));
        assert_eq!(parse_link("kl1.bare", Some("https://box.example:8799/whatever")), Some(("https://box.example:8799".into(), "kl1.bare".into())));
        assert_eq!(parse_link("kl1.bare", None), None);
        assert_eq!(parse_link("kl1.bare", Some("ftp://box")), None);
        assert_eq!(parse_link("https://box.example/#other=1", None), None);
        assert_eq!(parse_link("https://box.example/#kwnt_token=", None), None);
        assert_eq!(parse_link("ftp://box.example/#kwnt_token=kl1.z", None), None);
        assert_eq!(parse_link("hello there", None), None);
        assert_eq!(parse_link("", None), None);
        // The whole line `kwnt signin-link` prints (auth.rs one_time_notice), pasted as is.
        assert_eq!(
            parse_link(
                "🔒 To sign in from another device, open this link. It works once, for 10 minutes (keep it private): https://home-mini.tail1234.ts.net:8799/#kwnt_token=kl1.abc_DEF-1",
                None
            ),
            Some(("https://home-mini.tail1234.ts.net:8799".into(), "kl1.abc_DEF-1".into()))
        );
        assert_eq!(parse_link("link: HTTPS://Box.example:8799/#kwnt_token=kl1.q", None), Some(("https://box.example:8799".into(), "kl1.q".into())));
        // Both lines `kwnt serve` prints at start-up (serve.rs), pasted as they are: the listening
        // address comes first and carries no code, so the sign-in link is the one with the code.
        assert_eq!(
            parse_link(
                "⚡ kwant: your team of super-intelligent bots, listening at http://0.0.0.0:8799\n🔒 To sign in from another device, open this link. It works once, for 10 minutes (keep it private): http://192.168.1.20:8799/#kwnt_token=kl1.abc",
                None
            ),
            Some(("http://192.168.1.20:8799".into(), "kl1.abc".into()))
        );
        // The dialog's one-line field drops the line break (Chrome), so the two lines arrive joined.
        assert_eq!(
            parse_link(
                "⚡ kwant: your team of super-intelligent bots, listening at http://0.0.0.0:8799🔒 To sign in from another device, open this link. It works once, for 10 minutes (keep it private): http://192.168.1.20:8799/#kwnt_token=kl1.abc",
                None
            ),
            Some(("http://192.168.1.20:8799".into(), "kl1.abc".into()))
        );
        assert_eq!(
            parse_link(
                "⚡ kwant: your team of super-intelligent bots, listening at https://box.example (and http://0.0.0.0:8799 on this machine)\n🔒 To sign in from another device, open this link. It works once, for 10 minutes (keep it private): https://box.example/#kwnt_token=kl1.d",
                None
            ),
            Some(("https://box.example".into(), "kl1.d".into()))
        );
        assert_eq!(parse_link("listening at http://0.0.0.0:8799 and https://box.example/#other=1", None), None);
        assert_eq!(parse_link("see ftp://x/#kwnt_token=kl1.a", None), None);
    }

    #[test]
    fn server_names() {
        assert_eq!(server_name("https://home-mini.tail1234.ts.net:8799"), "home-mini");
        assert_eq!(server_name("http://192.168.1.20:8799"), "192.168.1.20");
        assert_eq!(server_name("http://127.0.0.1:4100"), "127.0.0.1");
        assert_eq!(server_name("http://localhost:4100"), "localhost");
        assert_eq!(server_name("http://[::1]:4100"), "::1");
        assert_eq!(server_name("https://kwant.example"), "kwant");
    }

    #[test]
    fn secrets_stay_out_of_debug() {
        let s = StoredServer {
            id: "srv_1".into(),
            url: "https://x".into(),
            name: "x".into(),
            secret: Secret("ks1.very-secret".into()),
            added_at: String::new(),
            last_ok_at: None,
            signed_in: true,
        };
        assert!(!format!("{s:?}").contains("very-secret"));
        let v = server_view(&s, &Check::default());
        assert!(!v.to_string().contains("very-secret"));
    }

    #[test]
    fn session_cookie_is_read() {
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "other=1; Path=/".parse().unwrap());
        h.append(reqwest::header::SET_COOKIE, "kwnt_token=ks1.abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=31536000".parse().unwrap());
        assert_eq!(session_from(&h).as_deref(), Some("ks1.abc"));
        let mut empty = reqwest::header::HeaderMap::new();
        empty.append(reqwest::header::SET_COOKIE, "kwnt_token=; Max-Age=0".parse().unwrap());
        assert_eq!(session_from(&empty), None);
    }
}
