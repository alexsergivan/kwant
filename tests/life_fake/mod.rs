//! A fake Composio API for kwant Life's tests (G1e): the v3.1 Tool Router session, execute, link
//! and connected-accounts calls Life makes, answering as Composio's public docs describe. Every
//! request is recorded with its `x-api-key`, so a test can assert zero hits or which key went out.
#![allow(dead_code)]

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// One request the fake got.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    /// The path, with the query sorted.
    pub path: String,
    pub key: String,
    pub body: Value,
}

#[derive(Default)]
pub struct Fake {
    pub seen: Vec<Seen>,
    /// Session ids Composio no longer knows (execute answers 404).
    pub stale: HashSet<String>,
    /// (user, toolkit) with an ACTIVE connected account.
    pub connected: BTreeSet<(String, String)>,
    /// session id → user
    pub sessions: HashMap<String, String>,
    /// What a session execute answers as `data` (G1f): keyed `SLUG:<id>` for one Gmail message,
    /// Notion page or further page of a list (G1g), else `SLUG`. A slug with no answer gets `{"slug": SLUG}` (G1e's tests).
    pub answers: HashMap<String, Value>,
    /// What a direct execute (a send, G1m) answers for a slug: its HTTP status and body. A slug
    /// with none gets 200 `{"data": {"id": "sent-1"}, "successful": true}`.
    pub direct: HashMap<String, (u16, Value)>,
    /// A direct execute waits here before it answers (`notify_one` lets it go), so a test can act
    /// while the send call is in flight. `arrived` is told when it starts waiting.
    pub gate: Option<Gate>,
    /// A direct execute never answers in time (the worker's timeout ends it).
    pub hang: bool,
    /// The id of a (user, toolkit) account when it isn't `ca_<toolkit>` (G1i: Life's and the
    /// bots' accounts for one app are two accounts).
    pub ids: HashMap<(String, String), String>,
    /// What `GET connected_accounts/{id}` says owns an id the connected set doesn't name, as
    /// (user, toolkit): an account that now belongs to someone else (G1i's owner check).
    pub owners: HashMap<String, (String, String)>,
    /// Further ACTIVE accounts as (user, toolkit, id), listed after the ones in `connected`: a
    /// second account for one app, or the one a sign-in link opened, once that is finished.
    pub more: Vec<(String, String, String)>,
    /// A sign-in link's answer names no account (as Composio Connect's don't).
    pub link_without_account: bool,
    /// Composio fails every account DELETE (a 500).
    pub fail_delete: bool,
    /// The connected-accounts calls answer only after this long.
    pub slow_accounts: Option<std::time::Duration>,
    /// After this many more account lists, one answers 500 (once).
    pub fail_list_after: Option<usize>,
    next: usize,
}

/// A send call held in flight.
#[derive(Clone, Default)]
pub struct Gate {
    pub arrived: Arc<tokio::sync::Notify>,
    pub release: Arc<tokio::sync::Notify>,
}

pub type Shared = Arc<Mutex<Fake>>;

pub fn hits(f: &Shared) -> Vec<Seen> {
    f.lock().unwrap().seen.clone()
}

fn key_of(h: &HeaderMap) -> String {
    h.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn query_path(path: &str, q: &HashMap<String, String>) -> String {
    let mut pairs: Vec<_> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
    pairs.sort();
    if pairs.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", pairs.join("&"))
    }
}

/// `ak_bad…` keys are refused like Composio refuses an unknown key.
fn refused(key: &str) -> Option<(StatusCode, Json<Value>)> {
    (key.is_empty() || key.starts_with("ak_bad"))
        .then(|| (StatusCode::UNAUTHORIZED, Json(json!({"error": {"message": "Invalid API key", "slug": "APIKey_InvalidAPIKey"}}))))
}

fn record(f: &Shared, method: &str, path: String, h: &HeaderMap, body: Value) {
    f.lock().unwrap().seen.push(Seen { method: method.into(), path, key: key_of(h), body });
}

async fn create_session(State(f): State<Shared>, h: HeaderMap, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    record(&f, "POST", "/api/v3.1/tool_router/session".into(), &h, body.clone());
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    let mut fake = f.lock().unwrap();
    fake.next += 1;
    let id = format!("sess_{}", fake.next);
    fake.sessions.insert(id.clone(), body["user_id"].as_str().unwrap_or_default().to_string());
    (
        StatusCode::CREATED,
        Json(json!({
            "session_id": id,
            "mcp": {"type": "http", "url": format!("https://backend.composio.dev/tool_router/{id}/mcp")},
            "tool_router_tools": ["COMPOSIO_SEARCH_TOOLS", "COMPOSIO_MULTI_EXECUTE_TOOL"],
        })),
    )
}

async fn get_session(State(f): State<Shared>, h: HeaderMap, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    record(&f, "GET", format!("/api/v3.1/tool_router/session/{id}"), &h, Value::Null);
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    match f.lock().unwrap().sessions.get(&id) {
        Some(user) => (StatusCode::OK, Json(json!({"session_id": id, "config": {"user_id": user}}))),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": {"message": "session not found"}}))),
    }
}

async fn execute(State(f): State<Shared>, h: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    record(&f, "POST", format!("/api/v3.1/tool_router/session/{id}/execute"), &h, body.clone());
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    let fake = f.lock().unwrap();
    if fake.stale.contains(&id) {
        return (StatusCode::NOT_FOUND, Json(json!({"error": {"message": "session not found"}})));
    }
    let slug = body["tool_slug"].as_str().unwrap_or_default();
    let answer = ["message_id", "page_id", "block_id", "page_token"]
        .iter()
        .find_map(|id| body["arguments"][*id].as_str())
        .and_then(|m| fake.answers.get(&format!("{slug}:{m}")))
        .or_else(|| fake.answers.get(slug))
        .cloned();
    match answer {
        Some(data) => (StatusCode::OK, Json(json!({"data": data, "error": null, "successful": true, "log_id": "log_1"}))),
        None => (StatusCode::OK, Json(json!({"data": {"slug": body["tool_slug"]}, "error": null, "log_id": "log_1"}))),
    }
}

async fn link(State(f): State<Shared>, h: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    record(&f, "POST", format!("/api/v3.1/tool_router/session/{id}/link"), &h, body.clone());
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    let mut answer = json!({"link_token": "lk_1", "redirect_url": "https://connect.composio.dev/link/lk_1"});
    if !f.lock().unwrap().link_without_account {
        answer["connected_account_id"] = json!("ca_new");
    }
    (StatusCode::CREATED, Json(answer))
}

async fn execute_direct(State(f): State<Shared>, h: HeaderMap, Path(slug): Path<String>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    record(&f, "POST", format!("/api/v3.1/tools/execute/{slug}"), &h, body);
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    // Never hold the lock across an await
    let (gate, hang, answer) = {
        let fake = f.lock().unwrap();
        (fake.gate.clone(), fake.hang, fake.direct.get(&slug).cloned())
    };
    if let Some(gate) = gate {
        gate.arrived.notify_one();
        gate.release.notified().await;
    }
    if hang {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }
    match answer {
        Some((status, body)) => (StatusCode::from_u16(status).unwrap(), Json(body)),
        None => (StatusCode::OK, Json(json!({"data": {"id": "sent-1"}, "error": null, "successful": true}))),
    }
}

/// Waits as long as `slow_accounts` says; never with the lock held.
async fn slow(f: &Shared) {
    let wait = f.lock().unwrap().slow_accounts;
    if let Some(wait) = wait {
        tokio::time::sleep(wait).await;
    }
}

/// Whether this account list is the one `fail_list_after` fails.
fn list_fails(f: &Shared) -> bool {
    let mut fake = f.lock().unwrap();
    match fake.fail_list_after {
        Some(0) => {
            fake.fail_list_after = None;
            true
        }
        Some(n) => {
            fake.fail_list_after = Some(n - 1);
            false
        }
        None => false,
    }
}

async fn accounts(State(f): State<Shared>, h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> (StatusCode, Json<Value>) {
    record(&f, "GET", query_path("/api/v3.1/connected_accounts", &q), &h, Value::Null);
    slow(&f).await;
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    if list_fails(&f) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": "Internal server error"}})));
    }
    let fake = f.lock().unwrap();
    let items: Vec<Value> = fake
        .connected
        .iter()
        .map(|(user, tk)| (user, tk, account_id(&fake, user, tk)))
        .chain(fake.more.iter().map(|(user, tk, id)| (user, tk, id.clone())))
        .filter(|(user, tk, _)| q.get("user_ids").is_some_and(|u| u == *user) && q.get("toolkit_slugs").is_none_or(|t| t == *tk))
        .map(|(user, tk, id)| json!({"id": id, "status": "ACTIVE", "user_id": user, "toolkit": {"slug": tk}, "is_disabled": false}))
        .collect();
    (StatusCode::OK, Json(json!({"items": items, "next_cursor": null})))
}

fn account_id(fake: &Fake, user: &str, tk: &str) -> String {
    fake.ids.get(&(user.to_string(), tk.to_string())).cloned().unwrap_or_else(|| format!("ca_{tk}"))
}

/// One connected account by id, as Composio's `GET /api/v3.1/connected_accounts/{id}` answers
/// it; 404 when no account has that id.
async fn account(State(f): State<Shared>, h: HeaderMap, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    record(&f, "GET", format!("/api/v3.1/connected_accounts/{id}"), &h, Value::Null);
    slow(&f).await;
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    let fake = f.lock().unwrap();
    let owner = fake
        .owners
        .get(&id)
        .cloned()
        .or_else(|| fake.connected.iter().find(|(u, tk)| account_id(&fake, u, tk) == id).cloned())
        .or_else(|| fake.more.iter().find(|(_, _, a)| *a == id).map(|(u, tk, _)| (u.clone(), tk.clone())));
    match owner {
        Some((user, tk)) => (
            StatusCode::OK,
            Json(json!({"id": id, "status": "ACTIVE", "user_id": user, "toolkit": {"slug": tk}, "is_disabled": false})),
        ),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": {"message": "Connected account not found"}}))),
    }
}

async fn delete_account(State(f): State<Shared>, h: HeaderMap, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    record(&f, "DELETE", format!("/api/v3.1/connected_accounts/{id}"), &h, Value::Null);
    slow(&f).await;
    if let Some(r) = refused(&key_of(&h)) {
        return r;
    }
    if f.lock().unwrap().fail_delete {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": "Internal server error"}})));
    }
    (StatusCode::OK, Json(json!({"success": true})))
}

/// Starts the fake; its base URL and its record.
pub async fn start() -> (String, Shared) {
    let fake: Shared = Arc::default();
    let app = Router::new()
        .route("/api/v3.1/tool_router/session", post(create_session))
        .route("/api/v3.1/tool_router/session/:id", get(get_session))
        .route("/api/v3.1/tool_router/session/:id/execute", post(execute))
        .route("/api/v3.1/tool_router/session/:id/link", post(link))
        .route("/api/v3.1/tools/execute/:slug", post(execute_direct))
        .route("/api/v3.1/connected_accounts", get(accounts))
        .route("/api/v3.1/connected_accounts/:id", delete(delete_account).get(account))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (url, fake)
}
